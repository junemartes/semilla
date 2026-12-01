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
    Change { what: What, attributes: Vec<String> },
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

    /// True if the doc test is a doc test of the holder.
    fn holds(&self, test: &DocTest) -> bool {
        let innermost = self.workspace.item_at(&test.file, test.line);
        let name = test.last_name();
        test.file == self.file
            && match self.item {
                Some(item) => {
                    innermost.is_some_and(|found| found.path == item.path)
                        && self.path.split(|c: char| !(c.is_alphanumeric() || c == '_')).any(|word| word == name)
                }
                None => innermost.is_none() && self.path.rsplit_once("::").map_or("", |(_, last)| last) == name,
            }
    }

    /// The doc tests of the holder, or the cause when the tree has no record.
    fn tests(&self) -> Result<Vec<DocTest>, String> {
        match self.workspace.doc_tests.get().as_deref() {
            Some(DocTestState::Index(tests)) => Ok(tests.iter().filter(|test| self.holds(test)).cloned().collect()),
            Some(other) => Err(other.cause().unwrap_or_default()),
            None => Err("the code has no doc test record of rustdoc (a check with no build of the tree)".to_string()),
        }
    }
}

impl DocTests {
    /// [R123-13] The doc tests of a doc edit between the holders at the paths of its two sides,
    /// or `None` for a change of the text only: the two trees have the same doc tests in the
    /// doc text.
    #[must_use]
    pub fn of(before: &Workspace, old: &str, after: &Workspace, new: &str, inner: bool) -> Option<DocTests> {
        let tests = |workspace, path| Holder::of(workspace, path, inner).map_or_else(|| Ok(Vec::new()), |holder| holder.tests());
        let (old, new) = match (tests(before, old), tests(after, new)) {
            (Ok(old), Ok(new)) => (old, new),
            (Err(cause), _) | (_, Err(cause)) => return Some(DocTests::Waits(cause)),
        };
        let key = |test: &DocTest| (test.code.clone(), test.attributes.clone());
        let only = |from: &[DocTest], other: &[DocTest]| -> Vec<Vec<String>> {
            let mut rest: Vec<_> = other.iter().map(key).collect();
            from.iter()
                .filter(|test| rest.iter().position(|seen| *seen == key(test)).map(|at| rest.remove(at)).is_none())
                .map(|test| test.attributes.clone())
                .collect()
        };
        let (gone, came) = (only(&old, &new), only(&new, &old));
        let (what, changed) = match (gone.is_empty(), came.is_empty()) {
            (true, true) => return None,
            (true, false) => (What::Added, came),
            (false, true) => (What::Removed, gone),
            (false, false) => (What::Changed, came),
        };
        let mut attributes: Vec<String> = Vec::new();
        changed.into_iter().flatten().for_each(|word| {
            if !attributes.contains(&word) {
                attributes.push(word);
            }
        });
        Some(DocTests::Change { what, attributes })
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
                attributes: Vec::new()
            })
        );
        assert_eq!(
            change(&new, &old),
            Some(DocTests::Change {
                what: What::Removed,
                attributes: Vec::new()
            })
        );
        // The attribute of rustdoc names the changed doc test.
        let (_c, ignored) = tree(&block.replace("/// ```\n/// demo", "/// ```ignore\n/// demo"));
        assert_eq!(
            change(&new, &ignored),
            Some(DocTests::Change {
                what: What::Changed,
                attributes: vec!["ignore".into()]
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
}
