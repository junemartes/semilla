//! The syntax view of semilla.
//!
//! - [`load`]: loads a Cargo workspace into the entity tree.
//! - [`metadata`]: the typed output of `cargo metadata`.
//! - [`rs`]: the lossless parse of Rust code with `ra_ap_syntax`.
//! - [`tree`]: the node tree inside an item.
//! - [`tt`]: the token trees and the compare text.
//! - [`diff`]: the rename map.
//! - [`datafiles`]: what Semilla knows about a file that is not source code.
//! - [`graph`]: the workspace graph.

mod compiled;
pub mod datafiles;
pub mod diff;
pub mod graph;
pub mod lang;
pub mod load;
pub mod marked;
pub mod metadata;
mod num;
pub mod rs;
pub mod stored;
pub mod tree;
pub mod tt;

pub use compiled::own_name;
pub use diff::Renames;
pub use load::{BodyItem, BodyItems, CodeFile, CrateInfo, Item, ItemKind, Target, Workspace};
pub use tree::Node;

use semilla_core::{Anchor, Segment};

/// A query of the item index: the file, the line, and the column.
type AnchorQuery = (String, usize, Option<usize>);

/// [R86.1-5] An index of the items of a workspace by their file, for many look-ups of the
/// anchor at a place: a look-up reads only the items of its file, and a second look-up of one
/// place gives the anchor of the first one. The items of a file keep the order of the
/// workspace.
pub struct ItemIndex<'a> {
    by_file: std::collections::HashMap<&'a str, Vec<&'a Item>>,
    memo: std::cell::RefCell<std::collections::HashMap<AnchorQuery, Option<Anchor>>>,
}

impl<'a> ItemIndex<'a> {
    pub fn new(workspace: &'a Workspace) -> ItemIndex<'a> {
        let mut by_file: std::collections::HashMap<&'a str, Vec<&'a Item>> = std::collections::HashMap::new();
        for item in workspace.items.values() {
            by_file.entry(item.file.as_str()).or_default().push(item);
        }
        ItemIndex {
            by_file,
            memo: std::cell::RefCell::default(),
        }
    }

    /// The anchor of the lowest node at a place of a file.
    ///
    /// `column` is optional. Without a column, the anchor is the lowest statement on the line.
    pub fn anchor_at(&self, file: &str, line: usize, column: Option<usize>) -> Option<Anchor> {
        let key = (file.to_string(), line, column);
        if let Some(known) = self.memo.borrow().get(&key) {
            return known.clone();
        }
        let items = self.by_file.get(file).map_or_default(Vec::as_slice);
        let found = anchor_in(items.iter().copied(), file, line, column);
        self.memo.borrow_mut().insert(key, found.clone());
        found
    }
}

/// The anchor of the lowest node at a place of a file, from a list of items.
fn anchor_in<'i>(items: impl Iterator<Item = &'i Item> + Clone, file: &str, line: usize, column: Option<usize>) -> Option<Anchor> {
    let at_line = |item: &&Item| item.file == file && item.line_start <= line && line <= item.line_end;
    // A function or a type first; a module or an impl only when no smaller item has the line.
    let item = items
        .clone()
        .filter(|item| at_line(item) && item.kind != ItemKind::Mod && item.kind != ItemKind::Impl)
        .min_by_key(|item| item.line_end - item.line_start)
        .or_else(|| items.filter(at_line).min_by_key(|item| item.line_end - item.line_start))?;
    let mut anchor = Anchor::item(&item.path);
    let Some(body) = &item.body else {
        return Some(anchor);
    };
    if !(body.start.0 <= line && line <= body.end.0) {
        return Some(anchor);
    }
    let roles = if let Some(column) = column {
        column_path(body, (line, column))
    } else {
        let covers = |n: &Node| n.start.0 <= line && line <= n.end.0;
        match body.children.iter().find(|s| s.stmt && covers(s)) {
            Some(statement) => {
                let mut roles = vec![statement.role.clone()];
                roles.extend(line_path(statement, line));
                roles
            }
            None => Vec::new(),
        }
    };
    for role in roles {
        anchor = anchor.child(role_segment(&role));
    }
    Some(anchor)
}

fn role_segment(role: &str) -> Segment {
    match role {
        "tail" => Segment::Tail,
        role => match role.strip_prefix('S').and_then(|n| n.parse().ok()) {
            Some(index) => Segment::Stmt(index),
            None => Segment::Role(role.to_string()),
        },
    }
}

/// With a column: the roles down to the lowest node that contains the position.
fn column_path(node: &Node, pos: tree::Pos) -> Vec<String> {
    match node.children.iter().find(|child| child.contains_pos(pos)) {
        Some(child) => {
            let mut roles = vec![child.role.clone()];
            roles.extend(column_path(child, pos));
            roles
        }
        None => Vec::new(),
    }
}

/// Without a column: the roles down to the lowest statement that covers the line. The path goes
/// only into blocks whose statements cover the line, so a statement header stays the statement.
fn line_path(node: &Node, line: usize) -> Vec<String> {
    let covers = |n: &Node| n.start.0 <= line && line <= n.end.0;
    for child in &node.children {
        if child.kind == "block" {
            if let Some(statement) = child.children.iter().find(|s| s.stmt && covers(s)) {
                let mut roles = vec![child.role.clone(), statement.role.clone()];
                roles.extend(line_path(statement, line));
                return roles;
            }
        } else if covers(child) && child.has_block() {
            let deeper = line_path(child, line);
            if !deeper.is_empty() {
                let mut roles = vec![child.role.clone()];
                roles.extend(deeper);
                return roles;
            }
        }
    }
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    pub(crate) fn workspace(files: &[(&str, &str)]) -> (tempfile::TempDir, Workspace) {
        let dir = tempfile::tempdir().unwrap();
        write_files(dir.path(), files);
        let ws = Workspace::load_for_tests(dir.path()).unwrap();
        // Design 52.1: each source text of the tests has the parts of each node.
        for item in ws.items.values() {
            assert_eq!(item.body.as_ref().and_then(|body| body.parts_fault(&mut 0)), None, "{}", item.path);
        }
        (dir, ws)
    }

    pub(crate) fn write_files(root: &Path, files: &[(&str, &str)]) {
        for (path, text) in files {
            let full = root.join(path);
            std::fs::create_dir_all(full.parent().unwrap()).unwrap();
            std::fs::write(full, text).unwrap();
        }
    }

    // The edition of the test code (`async fn`); a package with no edition is 2015 code (design 39.1).

    const MANIFEST: &str = "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n";

    // rule- R86.1-5
    #[test]
    fn the_item_index_has_no_anchor_in_another_file() {
        let (_dir, ws) = workspace(&[("Cargo.toml", MANIFEST), ("src/lib.rs", "pub fn f() {}\n")]);
        let index = ItemIndex::new(&ws);
        assert!(index.anchor_at("src/lib.rs", 1, None).is_some());
        assert_eq!(index.anchor_at("src/other.rs", 1, None), None);
    }

    #[test]
    fn the_anchor_at_a_place_is_the_lowest_node() {
        let src = "pub fn total(v: &[u32], max: u32) -> u32 {\n    let mut s = 0;\n    for x in v {\n        if *x < max {\n            s += x;\n        }\n    }\n    s\n}\n";
        let (_dir, ws) = workspace(&[("Cargo.toml", MANIFEST), ("src/lib.rs", src)]);
        let index = ItemIndex::new(&ws);
        let at_line = index.anchor_at("src/lib.rs", 5, None).unwrap();
        assert_eq!(at_line.to_string(), "demo::total/S1/body/S0/then/S0");
        let at_column = index.anchor_at("src/lib.rs", 4, Some(19)).unwrap();
        assert_eq!(at_column.to_string(), "demo::total/S1/body/S0/cond/rhs");
        let header = index.anchor_at("src/lib.rs", 4, None).unwrap();
        assert_eq!(header.to_string(), "demo::total/S1/body/S0", "a header line gives the statement");
        let tail = index.anchor_at("src/lib.rs", 8, None).unwrap();
        assert_eq!(tail.to_string(), "demo::total/tail");
    }

    #[test]
    fn anchor_on_a_module_line() {
        let src = "pub fn f() {}\n\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn t() {}\n}\n";
        let (_dir, ws) = workspace(&[("Cargo.toml", MANIFEST), ("src/lib.rs", src)]);
        let index = ItemIndex::new(&ws);
        assert_eq!(index.anchor_at("src/lib.rs", 4, None).unwrap().to_string(), "demo::tests");
        assert_eq!(index.anchor_at("src/lib.rs", 6, None).unwrap().to_string(), "demo::tests::t");
    }

    #[test]
    fn a_module_and_a_function_with_one_name_are_no_twins() {
        let src = "pub mod gauge {\n    pub fn probe() {}\n}\n\npub fn gauge() {}\n\npub struct Level {\n    pub at: u8,\n}\n\n#[allow(non_snake_case)]\npub fn Level() {}\n\n#[cfg(unix)]\nmod sys {}\n#[cfg(not(unix))]\nmod sys {}\npub const sys: u8 = 0;\n";
        let (_dir, ws) = workspace(&[("Cargo.toml", MANIFEST), ("src/lib.rs", src)]);
        let paths: Vec<&str> = ws.items.keys().map(String::as_str).collect();
        // The module, the struct, and their children keep the paths of the compiler; the value
        // with the name of a type gets the number after the numbers of the types.
        for expected in [
            "demo::gauge",
            "demo::gauge::probe",
            "demo::gauge#1",
            "demo::Level",
            "demo::Level.at",
            "demo::Level#1",
            "demo::sys#0",
            "demo::sys#1",
            "demo::sys#2",
        ] {
            assert!(paths.contains(&expected), "missing {expected}: {paths:?}");
        }
        assert_eq!(ws.items["demo::gauge"].kind, ItemKind::Mod);
        assert_eq!(ws.items["demo::gauge#1"].kind, ItemKind::Fn);
        assert!(
            !paths.contains(&"demo::gauge#0::probe") && !paths.contains(&"demo::Level#0.at"),
            "{paths:?}"
        );
    }
}
