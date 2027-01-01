//! The index of the MIR bodies: the source item of each body, and the names of the bodies.

use std::collections::{BTreeMap, BTreeSet};

use semilla_syntax::Workspace;

use crate::{BodyComparison, BodyStatus};

/// Finds the MIR bodies of each item.
pub struct BodyIndex {
    /// The MIR name → the item path.
    items: BTreeMap<String, String>,
    /// The MIR name and the place → the item path. Two definitions of one name under `cfg`
    /// (twins) have one MIR name at two places, and each has its own item (batch 7b, part 4).
    places: BTreeMap<(String, Option<(String, usize)>), String>,
    /// The MIR name → its status. With twins: a status that is not equal wins.
    statuses: BTreeMap<String, BodyStatus>,
    pub available: bool,
}

impl BodyIndex {
    pub fn new(bodies: &[BodyComparison], after: &Workspace, before: &Workspace) -> BodyIndex {
        // [R89.3-1] The line starts of each file, one time for each file of each tree: the place
        // of each body is a search in the table, not a scan of the text before it.
        let mut lines = [LineTables::default(), LineTables::default()];
        let mut index = BodyIndex {
            items: BTreeMap::new(),
            places: BTreeMap::new(),
            statuses: BTreeMap::new(),
            available: !bodies.is_empty(),
        };
        for body in bodies {
            let twin_differs = index
                .statuses
                .get(&body.name)
                .is_some_and(|status| !matches!(status, BodyStatus::Equal { .. }));
            if !(twin_differs && matches!(body.status, BodyStatus::Equal { .. })) {
                index.statuses.insert(body.name.clone(), body.status.clone());
            }
            // A body that exists only before has its span in the "before" tree.
            // The span is a place in the tree of the body. In the other tree, only the name
            // can find the item (batch 6b, part 2): a line of a body from a macro in the new
            // tree can be a line of a different function in the old tree.
            let other = |workspace: &Workspace| find_item_by(&body.name, None, workspace);
            let [lines_after, lines_before] = &mut lines;
            let item = if body.status == BodyStatus::BeforeOnly {
                find_item(body, before, lines_before).or_else(|| other(after))
            } else {
                find_item(body, after, lines_after).or_else(|| other(before))
            };
            if let Some(item) = item {
                index.items.insert(body.name.clone(), item.clone());
                index.places.insert((body.name.clone(), body.span.clone()), item);
            }
        }
        index
    }

    /// The names to show for an affected item (batch 5x, part E). A nested function is its own
    /// body: it has no source item, so its MIR body belongs to the function around it. The
    /// result has the name of each nested function with a changed body, and the item itself
    /// only if a body of its own (the function, a closure) changed.
    #[must_use]
    pub fn shown_bodies(&self, item: &str) -> Vec<String> {
        let mut own = false;
        let mut nested = std::collections::BTreeSet::new();
        for (name, _) in self.items.iter().filter(|(_, of)| of.as_str() == item) {
            if self.statuses.get(name).is_none_or(|status| matches!(status, BodyStatus::Equal { .. })) {
                continue;
            }
            let base = name.split("::{").next().unwrap_or(name);
            match base.strip_prefix(item).filter(|rest| rest.starts_with("::")) {
                Some(_) => {
                    nested.insert(base.to_string());
                }
                None => own = true,
            }
        }
        if nested.is_empty() {
            return vec![item.to_string()];
        }
        own.then(|| item.to_string()).into_iter().chain(nested).collect()
    }

    /// The item path of a MIR name.
    #[must_use]
    pub fn item_of_name(&self, name: &str) -> Option<String> {
        self.items.get(name).cloned()
    }

    #[must_use]
    pub fn item_of(&self, body: &BodyComparison) -> Option<String> {
        self.places
            .get(&(body.name.clone(), body.span.clone()))
            .or_else(|| self.items.get(&body.name))
            .cloned()
    }
}

/// Finds the syntax item of a MIR body: by the byte range first (design 40.2), then by the
/// line of the span, then by the name.
fn find_item(body: &BodyComparison, workspace: &Workspace, lines: &mut LineTables) -> Option<String> {
    if let (Some((file, _)), Some(range)) = (&body.span, body.range)
        && !crate::is_test_harness_main(&body.name)
        && let Some(item) = find_item_in(file, range, workspace, lines)
    {
        return Some(item);
    }
    find_item_by(&body.name, body.span.as_ref(), workspace)
}

/// Finds the smallest function item of a file that contains a byte range of the file as
/// written (design 40.2). `None` if the workspace does not have the file, or no function
/// contains the range.
pub fn find_item_by_range(file: &str, range: (usize, usize), workspace: &Workspace) -> Option<String> {
    find_item_in(file, range, workspace, &mut LineTables::default())
}

/// The byte offset of the start of each line of the files of one workspace, made at the first
/// use of each file (R89.3-1).
#[derive(Default)]
pub(crate) struct LineTables(std::collections::HashMap<String, Vec<usize>>);

impl LineTables {
    /// The line (from 1) and the column (in characters) of a byte offset of a text: the result
    /// of a count of the line ends before the offset. `None` if the offset is not a character
    /// boundary of the text.
    pub(crate) fn place(&mut self, file: &str, text: &str, offset: usize) -> Option<(usize, usize)> {
        text.get(..offset)?;
        let starts = self
            .0
            .entry(file.to_string())
            .or_insert_with(|| std::iter::once(0).chain(text.match_indices('\n').map(|(at, _)| at + 1)).collect());
        // The count of the line starts at or before the offset is the line.
        let line = starts.partition_point(|start| *start <= offset);
        let start = starts[line - 1];
        Some((line, text[start..offset].chars().count()))
    }
}

/// [`find_item_by_range`] with the line tables of the workspace.
fn find_item_in(file: &str, range: (usize, usize), workspace: &Workspace, lines: &mut LineTables) -> Option<String> {
    let text = workspace.rust_files.get(file)?;
    let (start, end) = (lines.place(file, text, range.0)?, lines.place(file, text, range.1)?);
    let inside = |item: &&semilla_syntax::Item| {
        item.kind == semilla_syntax::ItemKind::Fn
            && item.file == file
            && (item.line_start, item.col_start) <= start
            && end <= (item.line_end, item.col_end)
    };
    let found: Vec<&semilla_syntax::Item> = match workspace.body_items() {
        Some(index) => index
            .by_file
            .get(file)
            .into_iter()
            .flatten()
            .filter_map(|body| workspace.items.get(&body.path))
            .filter(inside)
            .collect(),
        None => workspace.items.values().filter(inside).collect(),
    };
    // The smallest item: the last start, then the first end, then the first path.
    found
        .into_iter()
        .max_by(|a, b| {
            (a.line_start, a.col_start)
                .cmp(&(b.line_start, b.col_start))
                .then((b.line_end, b.col_end).cmp(&(a.line_end, a.col_end)))
                .then(b.path.cmp(&a.path))
        })
        .map(|item| item.path.clone())
}

/// Finds the syntax item of a MIR body name and span.
pub fn find_item_by(name: &str, span: Option<&(String, usize)>, workspace: &Workspace) -> Option<String> {
    // The `main` function of the test harness has no source item.
    if crate::is_test_harness_main(name) {
        return None;
    }
    // Design 37.20: a large step asks this question two million times, and most questions are
    // equal. The workspace keeps each answer, and its index gives the items of the file of the
    // span. The answer is the answer of the full search: the smallest item at the line, and of
    // two equal items the first path.
    if let Some(index) = workspace.body_items() {
        let known = |found: &semilla_syntax::load::FoundItems| {
            found
                .get(name)
                .and_then(|spans| spans.iter().find(|(at, _)| at.as_ref() == span).map(|(_, item)| item.clone()))
        };
        if let Some(item) = known(&index.found.lock().unwrap_or_else(std::sync::PoisonError::into_inner)) {
            return item;
        }
        let item = find_indexed(name, span, workspace, &index.by_file);
        index
            .found
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .entry(name.to_string())
            .or_default()
            .push((span.cloned(), item.clone()));
        return item;
    }
    find_scan(name, span, workspace)
}

/// [`find_item_by`] with a read of each item of the workspace. This is the rule; the index must
/// give the same answer.
pub(crate) fn find_scan(name: &str, span: Option<&(String, usize)>, workspace: &Workspace) -> Option<String> {
    // The file of the span itself wins over a file that only ends with it (R61.14-2).
    let exact = span.is_some_and(|(file, _)| {
        workspace.items.values().any(|item| {
            item.file == *file
                && matches!(
                    item.kind,
                    semilla_syntax::ItemKind::Fn | semilla_syntax::ItemKind::Const | semilla_syntax::ItemKind::Static
                )
        })
    });
    let same_file = |file: &str, item_file: &str| {
        if exact {
            item_file == file
        } else {
            file.ends_with(item_file) || item_file.ends_with(file)
        }
    };
    if let Some((file, line)) = span {
        let found = workspace
            .items
            .values()
            .filter(|item| {
                item.kind == semilla_syntax::ItemKind::Fn && same_file(file, &item.file) && item.line_start <= *line && *line <= item.line_end
            })
            .min_by_key(|item| item.line_end - item.line_start);
        if let Some(item) = found {
            return Some(item.path.clone());
        }
    }
    let name = name.split("::{").next().unwrap_or(name);
    if workspace.items.contains_key(name) {
        return Some(name.to_string());
    }
    // A constant or a static of a target that is not the library (batch 5n, A4). The MIR name
    // starts with the crate name of the target (`hex::DATA` for `benches/hex.rs`), and the item
    // path starts with the package and the target (`hex::hex::DATA`). The span and the last
    // name of the body find the item.
    let (file, line) = span?;
    let short = name.rsplit("::").next()?;
    let found = workspace.items.values().filter(|item| {
        matches!(item.kind, semilla_syntax::ItemKind::Const | semilla_syntax::ItemKind::Static)
            && same_file(file, &item.file)
            && item.line_start <= *line
            && *line <= item.line_end
            && item.path.rsplit("::").next() == Some(short)
    });
    found.min_by_key(|item| item.line_end - item.line_start).map(|item| item.path.clone())
}

/// [`find_item_by`] with the index of the workspace ([`Workspace::body_items`]).
pub(crate) fn find_indexed(
    name: &str,
    span: Option<&(String, usize)>,
    workspace: &Workspace,
    index: &BTreeMap<String, Vec<semilla_syntax::BodyItem>>,
) -> Option<String> {
    use semilla_syntax::{BodyItem, ItemKind};
    // The items at the line of the span, in each file that the file of the span can be.
    // The file of the span itself wins: `lexer-core/tests/lib.rs` also ends with the file
    // `tests/lib.rs` of a different package (R61.14-2).
    fn at_line<'a>(index: &'a BTreeMap<String, Vec<BodyItem>>, file: &'a str, line: usize) -> impl Iterator<Item = &'a BodyItem> {
        let exact = index.contains_key(file);
        let files = index.iter().filter(move |(item_file, _)| {
            if exact {
                item_file.as_str() == file
            } else {
                file.ends_with(item_file.as_str()) || item_file.ends_with(file)
            }
        });
        files
            .flat_map(|(_, items)| items)
            .filter(move |item| item.line_start <= line && line <= item.line_end)
    }
    if let Some((file, line)) = span
        && let Some(item) = at_line(index, file, *line)
            .filter(|item| item.kind == ItemKind::Fn)
            .min_by_key(|item| (item.line_end - item.line_start, &item.path))
    {
        return Some(item.path.clone());
    }
    let name = name.split("::{").next().unwrap_or(name);
    if workspace.items.contains_key(name) {
        return Some(name.to_string());
    }
    let (file, line) = span?;
    let short = name.rsplit("::").next()?;
    let found = at_line(index, file, *line)
        .filter(|item| matches!(item.kind, ItemKind::Const | ItemKind::Static) && item.path.rsplit("::").next() == Some(short));
    found
        .min_by_key(|item| (item.line_end - item.line_start, &item.path))
        .map(|item| item.path.clone())
}

/// True if the text can declare an item with the name: the word is after a keyword of an item
/// (`fn NAME`, `struct NAME`, …).
fn declares(text: &str, word: &str) -> bool {
    let name = |c: char| c.is_alphanumeric() || c == '_';
    text.match_indices(word).any(|(at, _)| {
        let before = text[..at].trim_end();
        let whole = before.len() < at && !text[at + word.len()..].chars().next().is_some_and(name);
        let keyword = before.rsplit(|c: char| !name(c)).next().unwrap_or("");
        whole
            && matches!(
                keyword,
                "fn" | "struct" | "enum" | "union" | "const" | "static" | "type" | "mod" | "trait"
            )
    })
}

/// A path with no twin number: `a::b#0::c` gives `a::b::c`. The name of a compiled body has no
/// twin number.
pub(crate) fn no_twin_numbers(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    let mut rest = path;
    while let Some(at) = rest.find('#') {
        let digits = rest[at + 1..].chars().take_while(char::is_ascii_digit).count();
        let after = &rest[at + 1 + digits..];
        out.push_str(&rest[..at]);
        if digits == 0 || !(after.is_empty() || after.starts_with("::") || after.starts_with('.')) {
            out.push_str(&rest[at..at + 1 + digits]);
        }
        rest = after;
    }
    out.push_str(rest);
    out
}

/// The rename map for the compare of the bodies (design 37.4). A path of a twin has a number
/// (`bs58::encode#0::max_encoded_len`: a module and a function have the name `encode`). The name
/// of the compiled body has no number, so the key did not match. A key with a number gets the
/// name with no number if no other item of its tree can have this name. Else the key stays as
/// it is, it matches no body, and the compare result stays `code different`.
pub fn body_renames(renames: &BTreeMap<String, String>, before: &Workspace, after: &Workspace) -> BTreeMap<String, String> {
    body_renames_read(renames, before, after, [None, None])
}

/// [`body_renames`] with the files that a checked unit of each tree reads (design 38.10). An
/// item in a file that no checked unit reads gives no compiled body: it does not take the
/// name of a twin (`sys#1::f` in `sys/windows.rs` does not take `sys::f` from `sys#0::f`).
/// `None`: the files are not known, so each item can give a body.
pub fn body_renames_read(
    renames: &BTreeMap<String, String>,
    before: &Workspace,
    after: &Workspace,
    read: [Option<&BTreeSet<String>>; 2],
) -> BTreeMap<String, String> {
    // The name of a compiled body has the crate name of its target, not the target form of
    // the item path (design 56.1). [R110.6-2] A method of an inherent `impl` block in a module
    // that is not the module of its self type has the name of the block in the compiled code.
    let (old_paths, new_paths) = (crate::identity::OwnPaths::new(before), crate::identity::OwnPaths::new(after));
    let compiled_names = |map: BTreeMap<String, String>| -> BTreeMap<String, String> {
        map.into_iter()
            .map(|(old, new)| {
                (
                    semilla_syntax::load::compiled_path(&old_paths.compiled(&old)),
                    semilla_syntax::load::compiled_path(&new_paths.compiled(&new)),
                )
            })
            .collect()
    };
    if !renames.iter().any(|(old, new)| old.contains('#') || new.contains('#')) {
        return compiled_names(renames.clone());
    }
    // True if only the item `path` of the tree can give a body with the name `plain`.
    let unique = |workspace: &Workspace, path: &str, plain: &str| -> bool {
        let read = if std::ptr::eq(workspace, before) { read[0] } else { read[1] };
        workspace
            .items
            .iter()
            .filter(|(other, _)| other.as_str() != path && !is_child(other, path) && !is_child(path, other))
            .filter(|(_, item)| read.is_none_or(|files| files.contains(&item.file)))
            // A module or a type gives no body of its own path (R128-15): its items have their
            // own entries.
            .filter(|(_, item)| !item.kind.is_type_space())
            .all(|(other, item)| {
                if !other.contains('#') {
                    // An item with no number: a different path, and its name is its path.
                    return other != plain && !is_child(other, plain);
                }
                let name = no_twin_numbers(other);
                if name == plain || is_child(&name, plain) {
                    return false;
                }
                // A twin with the name of a parent (the function `encode` for the module `encode`):
                // an item in its body has a name below it, and the loader does not list such an
                // item. The text of the twin must not declare the next name.
                match plain.strip_prefix(name.as_str()).and_then(|rest| rest.strip_prefix("::")) {
                    Some(rest) => {
                        let next = rest.split("::").next().unwrap_or(rest);
                        !declares(&item.source, next)
                    }
                    None => true,
                }
            })
    };
    let mut out: BTreeMap<String, String> = BTreeMap::new();
    let mut taken: BTreeMap<String, usize> = BTreeMap::new();
    let plain: Vec<(String, String)> = renames.iter().map(|(old, new)| (no_twin_numbers(old), no_twin_numbers(new))).collect();
    // A rename of an item in a file that no checked unit reads gives no body (design 38.10).
    let compiled = |old: &str| read[0].is_none_or(|files| before.items.get(old).is_none_or(|item| files.contains(&item.file)));
    for ((old, _), (key, _)) in plain.iter().zip(renames) {
        if compiled(key) {
            *taken.entry(old.clone()).or_default() += 1;
        }
    }
    for ((old, new), (plain_old, plain_new)) in renames.iter().zip(&plain) {
        let numbered = old.contains('#') || new.contains('#');
        if numbered && compiled(old) && taken.get(plain_old) == Some(&1) && unique(before, old, plain_old) && unique(after, new, plain_new) {
            out.insert(plain_old.clone(), plain_new.clone());
        } else {
            out.insert(old.clone(), new.clone());
        }
    }
    compiled_names(out)
}

/// True if `path` is a child of `parent`: a method or a variant (`parent::x`) or a field
/// (`parent.x`).
#[must_use]
pub fn is_child(path: &str, parent: &str) -> bool {
    path.strip_prefix(parent)
        .is_some_and(|rest| rest.starts_with("::") || rest.starts_with('.'))
}

#[cfg(test)]
mod tests89 {
    use super::LineTables;

    /// The place of an offset by a scan of the text before it (the rule before R89.3-1).
    fn scan(text: &str, offset: usize) -> Option<(usize, usize)> {
        let before = text.get(..offset)?;
        Some((before.matches('\n').count() + 1, before.rsplit('\n').next().unwrap_or("").chars().count()))
    }

    /// [R89.3-1] The line table gives the place of the scan for each offset of a text, also at
    /// the start of a line, at the end, and after a character of more than one byte.
    // rule+ R89.3-1
    #[test]
    fn the_line_table_gives_the_place_of_the_scan() {
        let text = "fn a() {}\n\n  // é ü\nfn b() -> u8 {\n    1\n}\n";
        let mut tables = LineTables::default();
        for offset in 0..=text.len() {
            assert_eq!(tables.place("src/lib.rs", text, offset), scan(text, offset), "offset {offset}");
        }
    }

    /// [R89.3-1] The negative case: an offset in a character or after the end has no place,
    /// and the table of one file does not serve a different file.
    // rule- R89.3-1
    #[test]
    fn an_offset_that_is_not_a_boundary_has_no_place() {
        let text = "// é\nfn a() {}\n";
        let mut tables = LineTables::default();
        assert_eq!(tables.place("src/lib.rs", text, 4), None);
        assert_eq!(tables.place("src/lib.rs", text, text.len() + 1), None);
        let other = "\n\n\nfn b() {}\n";
        assert_eq!(tables.place("src/other.rs", other, 5), scan(other, 5));
        assert_eq!(tables.place("src/lib.rs", text, 7), scan(text, 7));
    }
}
