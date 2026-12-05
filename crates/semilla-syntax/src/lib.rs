//! The syntax view of semilla.
//!
//! - [`load`]: loads a Cargo workspace into the entity tree.
//! - [`metadata`]: the typed output of `cargo metadata`.
//! - [`rs`]: the lossless parse of Rust code with `ra_ap_syntax`.
//! - [`tree`]: the node tree inside an item.
//! - [`tt`]: the token trees and the compare text.
//! - [`diff`]: the syntax diff of two workspaces.
//! - [`doc`]: the code part of a doc text (doc tests).
//! - [`flow`]: flow views of functions.
//! - [`graph`]: the workspace graph.

pub mod comments;
mod compiled;
pub mod cover;
pub mod diff;
pub mod doc;
pub mod flow;
pub mod graph;
pub mod load;
pub mod marked;
pub mod metadata;
mod num;
pub mod rs;
pub mod sites;
pub mod stored;
#[cfg(any(test, feature = "cargo-load"))]
mod testdocs;
pub mod tree;
pub mod tt;

pub use compiled::own_name;
pub use diff::{BodyMaps, Edit, EditKind, NodePair, Refactor, Renames, SiteCount, StatementMap};
pub use load::{BodyItem, BodyItems, CodeFile, CrateInfo, Item, ItemKind, MacroModule, Target, Workspace};
pub use tree::Node;

use semilla_core::{Anchor, Segment};

/// Splits an item path at `::`, but not inside `<…>`: `a::<T as fmt::Display>::fmt` gives
/// `a`, `<T as fmt::Display>`, `fmt`.
#[must_use]
pub fn split_path(path: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let (mut depth, mut start) = (0i32, 0);
    let bytes = path.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'<' => depth += 1,
            b'>' => depth -= 1,
            b':' if depth == 0 && bytes.get(index + 1) == Some(&b':') => {
                parts.push(&path[start..index]);
                index += 2;
                start = index;
                continue;
            }
            _ => {}
        }
        index += 1;
    }
    parts.push(&path[start..]);
    parts
}

/// The role name of an anchor segment.
#[must_use]
pub fn segment_role(segment: &Segment) -> String {
    segment.to_string()
}

/// What an anchor points to.
pub enum Resolved<'a> {
    Item(&'a Item),
    Node(&'a Item, &'a Node),
}

/// Finds the item or the node of an anchor.
pub fn resolve<'a>(workspace: &'a Workspace, anchor: &Anchor) -> Option<Resolved<'a>> {
    let item = workspace.items.get(&anchor.item)?;
    if anchor.path.is_empty() {
        return Some(Resolved::Item(item));
    }
    // A signature part: `item/sig/param[a]`.
    let (mut node, path) = match &anchor.path[0] {
        Segment::Role(role) if role == "sig" => (item.sig.as_ref()?, &anchor.path[1..]),
        _ => (item.body.as_ref()?, &anchor.path[..]),
    };
    for segment in path {
        node = node.child(&segment_role(segment))?;
    }
    Some(Resolved::Node(item, node))
}

/// Finds the node of an anchor.
pub fn resolve_node<'a>(workspace: &'a Workspace, anchor: &Anchor) -> Option<&'a Node> {
    match resolve(workspace, anchor)? {
        Resolved::Node(_, node) => Some(node),
        Resolved::Item(item) => item.body.as_ref(),
    }
}

/// Returns the anchor of the lowest node at a file position.
///
/// `column` is optional. Without a column, the anchor is the lowest statement on the line.
pub fn anchor_at(workspace: &Workspace, file: &str, line: usize, column: Option<usize>) -> Option<Anchor> {
    anchor_in(workspace.items.values(), file, line, column)
}

/// A query of the item index: the file, the line, and the column.
type AnchorQuery = (String, usize, Option<usize>);

/// [R86.1-5] An index of the items of a workspace by their file, for many calls of
/// [`anchor_at`]: a look-up reads only the items of its file, and a second look-up of one place
/// gives the anchor of the first one. The items of a file keep the order of the workspace, so
/// the result is the result of [`anchor_at`].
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

    /// [`anchor_at`] with the index.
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

/// [`anchor_at`] over a list of items.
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

    // rule+ R86.1-5
    #[test]
    fn the_item_index_gives_the_anchor_of_anchor_at() {
        let (_dir, ws) = workspace(&[
            ("Cargo.toml", MANIFEST),
            (
                "src/lib.rs",
                "pub fn f() {}\nmod m {\n    pub fn g(a: u32) -> u32 {\n        let b = a;\n        b\n    }\n}\n",
            ),
        ]);
        let index = ItemIndex::new(&ws);
        for line in 0..10 {
            for column in [None, Some(0), Some(8), Some(12)] {
                assert_eq!(
                    index.anchor_at("src/lib.rs", line, column),
                    anchor_at(&ws, "src/lib.rs", line, column),
                    "{line} {column:?}"
                );
                assert_eq!(
                    index.anchor_at("src/lib.rs", line, column),
                    anchor_at(&ws, "src/lib.rs", line, column),
                    "the second look-up"
                );
            }
        }
    }

    // rule- R86.1-5
    #[test]
    fn the_item_index_has_no_anchor_in_another_file() {
        let (_dir, ws) = workspace(&[("Cargo.toml", MANIFEST), ("src/lib.rs", "pub fn f() {}\n")]);
        let index = ItemIndex::new(&ws);
        assert!(index.anchor_at("src/lib.rs", 1, None).is_some());
        assert_eq!(index.anchor_at("src/other.rs", 1, None), None);
        assert_eq!(anchor_at(&ws, "src/other.rs", 1, None), None);
    }

    #[test]
    fn resolve_and_anchor_at() {
        let src = "pub fn total(v: &[u32], max: u32) -> u32 {\n    let mut s = 0;\n    for x in v {\n        if *x < max {\n            s += x;\n        }\n    }\n    s\n}\n";
        let (_dir, ws) = workspace(&[("Cargo.toml", MANIFEST), ("src/lib.rs", src)]);
        let anchor: Anchor = "demo::total/S1/body/S0/cond".parse().unwrap();
        let node = resolve_node(&ws, &anchor).unwrap();
        assert_eq!(node.text, "* x < max");

        let at_line = anchor_at(&ws, "src/lib.rs", 5, None).unwrap();
        assert_eq!(at_line.to_string(), "demo::total/S1/body/S0/then/S0");
        let at_column = anchor_at(&ws, "src/lib.rs", 4, Some(19)).unwrap();
        assert_eq!(at_column.to_string(), "demo::total/S1/body/S0/cond/rhs");
        let header = anchor_at(&ws, "src/lib.rs", 4, None).unwrap();
        assert_eq!(header.to_string(), "demo::total/S1/body/S0", "a header line gives the statement");
        let tail = anchor_at(&ws, "src/lib.rs", 8, None).unwrap();
        assert_eq!(tail.to_string(), "demo::total/tail");
    }

    #[test]
    fn anchor_on_a_module_line() {
        let src = "pub fn f() {}\n\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn t() {}\n}\n";
        let (_dir, ws) = workspace(&[("Cargo.toml", MANIFEST), ("src/lib.rs", src)]);
        assert_eq!(anchor_at(&ws, "src/lib.rs", 4, None).unwrap().to_string(), "demo::tests");
        assert_eq!(anchor_at(&ws, "src/lib.rs", 6, None).unwrap().to_string(), "demo::tests::t");
    }

    #[test]
    fn split_path_keeps_trait_impls_together() {
        assert_eq!(
            split_path("a::date::<T as fmt::Display>::fmt"),
            ["a", "date", "<T as fmt::Display>", "fmt"]
        );
        assert_eq!(split_path("a"), ["a"]);
    }

    #[test]
    fn renames_reach_inside_groups() {
        let mut renames = Renames::default();
        renames.idents.push((None, "len".into(), "count".into()));
        assert_eq!(
            renames.apply("x", "input [len ..] . get (len) + lens + len_2"),
            "input [count ..] . get (count) + lens + len_2"
        );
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
