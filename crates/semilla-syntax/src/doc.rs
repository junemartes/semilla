//! [R123-13] The doc tests of a doc edit, from the doc test record of rustdoc (R123-12).
//!
//! A doc comment with a code block can be a test: `cargo test --doc` compiles and runs it. So a
//! doc change that changes a doc test is a change of code, not of text. Semilla does not read a
//! doc text to find a code block: the record of rustdoc lists each doc test of a tree with its
//! file, its line, its attributes, its code, and its name.
//!
//! A doc test of the record belongs to the item of a doc edit when the file of the doc test is
//! the file of the item, the innermost item that holds the line of the doc test is the item,
//! and the last name of the item path of rustdoc is a name of the item path. A doc test of the
//! inner doc text of a module (`//!`) is in its file, in no item of the file, and its item path
//! of rustdoc ends with the name of the module (empty for a crate root). Rustdoc gives the line
//! of a doc text that `#[doc = include_str!(…)]` reads as the line of the attribute plus the
//! line in the included text: such a doc test is in no doc edit of an item, and the file edit
//! of the included text has it.
//!
//! The doc tests of the item in the two trees are a compare of two lists: an equal code with
//! equal attributes is the same doc test. With no record of a tree, the doc tests wait.

use semilla_core::doctests::{DocTest, DocTestState};

use crate::load::{Item, Workspace};

/// What changes in the doc tests of a doc edit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum What {
    Added,
    Changed,
    Removed,
}

impl What {
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            What::Added => "added",
            What::Changed => "changed",
            What::Removed => "removed",
        }
    }
}

/// [R123-13] The doc tests of a doc edit that is not a change of the text only.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DocTests {
    /// The doc tests change, by the record of rustdoc: the attributes of each changed doc test
    /// of the new tree (of the old tree for `removed`).
    ///
    /// [R123-22] `unjoined`: the item path of rustdoc of each changed doc test that no item
    /// joins (the doc tests at the place of the doc text decide).
    Change {
        what: What,
        attributes: Vec<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        unjoined: Vec<String>,
    },
    /// A tree has no doc test record: the cause. The edit can change a doc test.
    Waits(String),
}

/// The holder of a doc text in one tree: an item, or the inner doc text of a module file.
struct Holder<'a> {
    workspace: &'a Workspace,
    file: &'a str,
    path: &'a str,
    /// The item, or `None` for the inner doc text of a module file.
    item: Option<&'a Item>,
}

impl<'a> Holder<'a> {
    /// The holder at the path of one side of a doc edit: the inner doc text of the module file
    /// for an edit of inner docs, else the item at the path.
    fn of(workspace: &'a Workspace, path: &'a str, inner: bool) -> Option<Holder<'a>> {
        let holder = |file: &'a str, item: Option<&'a Item>| Holder { workspace, file, path, item };
        if inner {
            workspace.inner_attrs.get(path).map(|(file, _)| holder(file, None))
        } else {
            workspace.items.get(path).map(|item| holder(&item.file, Some(item)))
        }
    }

    /// True if the doc test is a doc test of the holder. [R123-20] Rustdoc names the doc test of
    /// a re-export (`pub use`) by the name that the re-export gives, and the path of a `use` item
    /// has no such name: the line alone places it.
    fn holds(&self, test: &DocTest) -> bool {
        let innermost = self.workspace.item_at(&test.file, test.line);
        let name = test.last_name();
        test.file == self.file
            && match self.item {
                Some(item) => {
                    innermost.is_some_and(|found| found.path == item.path)
                        && (item.kind == crate::load::ItemKind::Use
                            || self.path.split(|c: char| !(c.is_alphanumeric() || c == '_')).any(|word| word == name))
                }
                None => innermost.is_none() && self.path.rsplit_once("::").map_or("", |(_, last)| last) == name,
            }
    }

    /// [R123-22] True if the doc test is at the place of the doc text of the holder and joins
    /// no item: in the file of the holder, in the holder by its line (an item of the source), or
    /// with an item path of rustdoc that names no item of the tree (the code of a macro call).
    fn at_place(&self, test: &DocTest) -> bool {
        let innermost = self.workspace.item_at(&test.file, test.line);
        let in_place = match self.item {
            Some(item) => innermost.is_some_and(|found| found.path == item.path),
            None => innermost.is_none(),
        };
        test.file == self.file && in_place && !self.holds(test)
    }

    /// True if the item path of rustdoc of a doc test of a macro call names no item of the tree.
    fn names_no_item(&self, test: &DocTest) -> bool {
        !self.workspace.items.keys().any(|path| made_by_call(path, test))
    }

    /// The doc tests of the holder, or the cause when the tree has no record.
    fn tests(&self) -> Result<Vec<Read>, String> {
        let state = self.workspace.doc_tests.get();
        let unjoined = |test: &DocTest| match state.as_deref() {
            Some(DocTestState::Made(_)) => self.names_no_item(test),
            _ => self.at_place(test),
        };
        read(state.as_deref(), |test| self.holds(test), unjoined, self.path)
    }
}

/// [R123-19] True if the doc test is a doc test of the item `path` in the code of a macro call:
/// the item path of rustdoc in the crate of the item is the path of the item (the crate root for
/// an empty item path). The item is in the expanded code, so the line of rustdoc (the line of
/// the call) gives no item of the source.
fn made_by_call(path: &str, test: &DocTest) -> bool {
    let krate = path.split("::").next().unwrap_or_default();
    match test.item_path() {
        "" => path == krate,
        item => path.strip_prefix(krate).and_then(|rest| rest.strip_prefix("::")) == Some(item),
    }
}

/// [R123-19] The one reader of the doc test record for a changed doc text: the doc tests of the
/// item `path`, or the cause when the tree has no record. A doc test of the record of the tree
/// is the item's when `holds` places it in the source; a doc test of the code of one macro call
/// (`DocTestState::Made`) is the item's by its item path of rustdoc.
///
/// [R123-22] A guarantee needs a proof: when no doc test joins the item, the doc tests at the
/// place of the doc text that join no item (`unjoined`) are the list of the item, with the mark
/// that no item joins them. Equal lists keep the guarantee; different lists are a doc test change.
fn read(
    state: Option<&DocTestState>,
    holds: impl Fn(&DocTest) -> bool,
    unjoined: impl Fn(&DocTest) -> bool,
    path: &str,
) -> Result<Vec<Read>, String> {
    let tests = match state {
        Some(DocTestState::Index(tests) | DocTestState::Made(tests)) => tests,
        Some(other) => return Err(other.cause().unwrap_or_default()),
        None => return Err("the code has no doc test record of rustdoc (a check with no build of the tree)".to_string()),
    };
    let joins = |test: &DocTest| match state {
        Some(DocTestState::Made(_)) => made_by_call(path, test),
        _ => holds(test),
    };
    let joined: Vec<Read> = tests
        .iter()
        .filter(|test| joins(test))
        .map(|test| Read {
            test: test.clone(),
            joined: true,
        })
        .collect();
    Ok(if joined.is_empty() {
        tests
            .iter()
            .filter(|test| unjoined(test))
            .map(|test| Read {
                test: test.clone(),
                joined: false,
            })
            .collect()
    } else {
        joined
    })
}

/// One doc test of a reader, and false when no item joins it (R123-22).
struct Read {
    test: DocTest,
    joined: bool,
}

/// [R123-21] One side of a macro call whose code holds a doc text: the doc test record of the
/// tree, the file and the line of the call, and the path of the item of the doc text.
pub struct CallSide<'a> {
    pub state: &'a DocTestState,
    pub file: &'a str,
    pub line: usize,
    pub item: &'a str,
}

impl CallSide<'_> {
    /// The doc tests of the item at the call, or the cause when the tree has no list.
    fn tests(&self) -> Result<Vec<Read>, String> {
        read(Some(&self.state.of_call(self.file, self.line)), |_| false, |_| false, self.item)
    }

    /// True if the record has a doc test of the item at the call or below it.
    #[must_use]
    pub fn has_tests(&self) -> bool {
        self.tests().is_ok_and(|tests| !tests.is_empty())
    }
}

impl DocTests {
    /// [R123-13] The doc tests of a doc edit between the holders at the paths of its two sides,
    /// or `None` for a change of the text only: the two trees have the same doc tests in the
    /// doc text.
    #[must_use]
    pub fn of(before: &Workspace, old: &str, after: &Workspace, new: &str, inner: bool) -> Option<DocTests> {
        let tests = |workspace, path| Holder::of(workspace, path, inner).map_or_else(|| Ok(Vec::new()), |holder| holder.tests());
        Self::compare(tests(before, old), tests(after, new))
    }

    /// [R123-21] The doc tests of the doc text of a macro call (`#[doc = include_str!(…)]`)
    /// between its two sides (`None`: no call on that side), or `None` when the two sides have
    /// the same doc tests.
    #[must_use]
    pub fn of_call(sides: [Option<&CallSide>; 2]) -> Option<DocTests> {
        let [old, new] = sides.map(|side| side.map_or_else(|| Ok(Vec::new()), CallSide::tests));
        Self::compare(old, new)
    }

    /// The compare of the doc tests of the two sides: an equal code with equal attributes is
    /// the same doc test. `None`: the same doc tests.
    fn compare(old: Result<Vec<Read>, String>, new: Result<Vec<Read>, String>) -> Option<DocTests> {
        let (old, new) = match (old, new) {
            (Ok(old), Ok(new)) => (old, new),
            (Err(cause), _) | (_, Err(cause)) => return Some(DocTests::Waits(cause)),
        };
        // The key has no line: a doc test that only moves is the same doc test.
        let key = |read: &Read| (read.test.code.clone(), read.test.attributes.clone());
        let only = |from: &[Read], other: &[Read]| -> Vec<(Vec<String>, Option<String>)> {
            let mut rest: Vec<_> = other.iter().map(key).collect();
            from.iter()
                .filter(|read| rest.iter().position(|seen| *seen == key(read)).map(|at| rest.remove(at)).is_none())
                .map(|read| (read.test.attributes.clone(), (!read.joined).then(|| read.test.item_path().to_string())))
                .collect()
        };
        let (gone, came) = (only(&old, &new), only(&new, &old));
        let (what, changed) = match (gone.is_empty(), came.is_empty()) {
            (true, true) => return None,
            (true, false) => (What::Added, came),
            (false, true) => (What::Removed, gone),
            (false, false) => (What::Changed, came),
        };
        let unique = |words: Vec<String>| {
            words.into_iter().fold(Vec::new(), |mut out: Vec<String>, word| {
                if !out.contains(&word) {
                    out.push(word);
                }
                out
            })
        };
        let attributes = unique(changed.iter().flat_map(|(words, _)| words.iter().cloned()).collect());
        let unjoined = unique(changed.into_iter().filter_map(|(_, name)| name).collect());
        Some(DocTests::Change { what, attributes, unjoined })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A crate with the text `lib` in `src/lib.rs`, with the doc test record of rustdoc.
    fn tree(lib: &str) -> (tempfile::TempDir, Workspace) {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("src")).unwrap();
        std::fs::write(
            dir.path().join("Cargo.toml"),
            "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        )
        .unwrap();
        std::fs::write(dir.path().join("src/lib.rs"), lib).unwrap();
        let workspace = Workspace::load_for_tests(dir.path()).unwrap();
        (dir, workspace)
    }

    #[test]
    fn the_doc_tests_of_an_item_come_from_the_record_of_rustdoc() {
        let plain = "/// The fee.\npub fn fee() {}\n";
        let block = "/// The fee.\n///\n/// ```\n/// demo::fee();\n/// ```\npub fn fee() {}\n";
        let (_a, old) = tree(plain);
        let (_b, new) = tree(block);
        let change = |old: &Workspace, new: &Workspace| DocTests::of(old, "demo::fee", new, "demo::fee", false);
        assert_eq!(
            change(&old, &new),
            Some(DocTests::Change {
                what: What::Added,
                attributes: Vec::new(),
                unjoined: Vec::new()
            })
        );
        assert_eq!(
            change(&new, &old),
            Some(DocTests::Change {
                what: What::Removed,
                attributes: Vec::new(),
                unjoined: Vec::new()
            })
        );
        // The attribute of rustdoc names the changed doc test.
        let (_c, ignored) = tree(&block.replace("/// ```\n/// demo", "/// ```ignore\n/// demo"));
        assert_eq!(
            change(&new, &ignored),
            Some(DocTests::Change {
                what: What::Changed,
                attributes: vec!["ignore".into()],
                unjoined: Vec::new()
            })
        );
        // Negative: a `text` block and a list line with four spaces are no doc test, and a change
        // of the text around a doc test is a change of the text only.
        let (_d, text) = tree(&block.replace("/// ```\n/// demo", "/// ```text\n/// demo"));
        assert_eq!(change(&old, &text), None);
        let (_e, list) = tree("/// The fee.\n///\n/// - one\n///     two\npub fn fee() {}\n");
        assert_eq!(change(&old, &list), None);
        let (_f, longer) = tree(&block.replace("/// The fee.", "/// The fee of a tank."));
        assert_eq!(change(&new, &longer), None);
        // With no record of a tree, the doc tests wait: no guess.
        new.doc_tests.set(Some(std::sync::Arc::new(DocTestState::Waits)));
        assert!(matches!(change(&old, &new), Some(DocTests::Waits(cause)) if cause.contains("wait for the doc test record")));
    }

    /// The edits of the syntax diff of two crates, with the doc tests of each edit.
    fn edits(old: &str, new: &str) -> Vec<(crate::diff::EditKind, Option<DocTests>)> {
        let (_a, before) = tree(old);
        let (_b, after) = tree(new);
        crate::diff::diff_maps(&before, &after, &crate::Renames::default())
            .0
            .into_iter()
            .map(|edit| (edit.kind, edit.doc_tests))
            .collect()
    }

    #[test]
    fn a_doc_text_of_an_attribute_and_of_a_re_export_reads_the_record() {
        let changed = Some(DocTests::Change {
            what: What::Changed,
            attributes: Vec::new(),
            unjoined: Vec::new(),
        });
        let cfg_attr = |code: &str| format!("#[cfg_attr(all(), doc = \"```\\n{code}\\n```\")]\npub fn fee() {{}}\n");
        let found = edits(&cfg_attr("demo::fee();"), &cfg_attr("let _ = 1;"));
        assert!(
            found
                .iter()
                .any(|(kind, tests)| *kind == crate::diff::EditKind::Attrs && *tests == changed),
            "{found:?}"
        );
        let reexport = |code: &str| format!("mod inner {{\n    pub fn fee() {{}}\n}}\n\n/// ```\n/// {code}\n/// ```\npub use inner::fee;\n");
        let found = edits(&reexport("demo::fee();"), &reexport("let _ = 1;"));
        assert!(
            found
                .iter()
                .any(|(kind, tests)| *kind == crate::diff::EditKind::Docs && *tests == changed),
            "{found:?}"
        );
        // Negative: an attribute edit with the same doc tests has no doc test change.
        let other =
            |name: &str| format!("#[cfg_attr(all(), doc = \"```\\ndemo::fee();\\n```\")]\n#[must_use = \"{name}\"]\npub fn fee() -> u8 {{ 0 }}\n");
        let found = edits(&other("a"), &other("b"));
        assert!(found.iter().all(|(_, tests)| tests.is_none()), "{found:?}");
    }
}
