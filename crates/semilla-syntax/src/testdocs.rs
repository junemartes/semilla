//! [R123-12] The doc test record of rustdoc for a tree that a test loads: the loader of the tests
//! runs `cargo doc` with the doc test list of rustdoc, as the build check of a step does, so a
//! test of a doc edit reads the doc tests of rustdoc and no hand-made list.

use std::path::Path;

use semilla_core::doctests::{DocTestState, Record};

use crate::load::Workspace;

impl Workspace {
    /// Sets the doc test record of the tree at `root`: the list of rustdoc when an item of the
    /// tree has a doc text, else an empty list.
    /// A run of rustdoc that fails gives a gap with the cause.
    pub(crate) fn set_test_doc_tests(&self, root: &Path) {
        let doc = |line: &String| crate::diff::is_doc_line(line) || line.contains("doc");
        let docs = self.items.values().flat_map(|item| item.docs.iter().chain(&item.attrs)).any(doc)
            || self.inner_attrs.values().flat_map(|(_, attrs)| attrs).any(doc);
        if !docs {
            // A tree with no doc text has no doc test.
            self.doc_tests.set(Some(std::sync::Arc::new(DocTestState::Index(Vec::new()))));
            return;
        }
        // The run leaves no file in the tree: a later load of the tree reads the same files.
        let lock = root.join("Cargo.lock");
        let had_lock = lock.exists();
        let target = root.join("target");
        let had_target = target.exists();
        let output = std::process::Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
            .args([
                "doc",
                "--workspace",
                "--no-deps",
                "--lib",
                "--quiet",
                "--offline",
                "--message-format=json",
                "--config",
            ])
            .arg(r#"build.rustdocflags=["-Zunstable-options","--output-format=doctest"]"#)
            .arg("--target-dir")
            .arg(&target)
            .current_dir(root)
            .output();
        if !had_lock {
            let _ = std::fs::remove_file(&lock);
        }
        if !had_target {
            let _ = std::fs::remove_dir_all(&target);
        }
        let state = match output {
            Ok(output) if output.status.success() => String::from_utf8_lossy(&output.stdout)
                .lines()
                .filter(|line| line.starts_with("{\"format_version\""))
                .map(Record::parse)
                .collect::<Option<Vec<Record>>>()
                .map_or_else(
                    || DocTestState::Gap("no record".into()),
                    |records| DocTestState::of_units(records.iter().map(Some)),
                ),
            Ok(output) => {
                let text = String::from_utf8_lossy(&output.stderr).into_owned();
                DocTestState::Gap(
                    text.lines()
                        .find(|line| line.starts_with("error"))
                        .unwrap_or("cargo doc failed")
                        .to_string(),
                )
            }
            Err(error) => DocTestState::Gap(error.to_string()),
        };
        self.doc_tests.set(Some(std::sync::Arc::new(state)));
    }
}
