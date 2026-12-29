//! The stored answers of a slow program.
//!
//! The tree before a step is most often the tree after the last step, so its answer is there. An
//! answer that cannot be read or written only costs time.

use std::path::PathBuf;

use anyhow::Result;
use serde::{Deserialize, Serialize};

use super::{Checker, Findings, Tree};

/// One answer, with all that it depends on (see [`Checker::key`]).
#[derive(Serialize, Deserialize)]
pub(super) struct Stored {
    key: String,
    findings: Findings,
}

impl Stored {
    fn folder<C: Checker>(tree: &Tree) -> PathBuf {
        tree.work.join("answers").join(C::NAME)
    }

    /// The answer for a tree. `write` makes the copy of the tree for a program that must run.
    pub(super) fn answer<C: Checker>(checker: &C, tree: &Tree, write: impl Fn(&Tree) -> Result<()>) -> Result<Findings> {
        let file = Stored::folder::<C>(tree).join(&tree.hash);
        let key = checker.key(tree);
        let stored = std::fs::read(&file).ok().and_then(|text| serde_json::from_slice::<Stored>(&text).ok());
        if let Some(stored) = stored.filter(|stored| key.as_ref() == Some(&stored.key)) {
            return Ok(stored.findings);
        }
        write(tree)?;
        let findings = checker.check(tree)?;
        let Some(key) = key else { return Ok(findings) };
        let stored = Stored { key, findings };
        if let (Some(folder), Ok(text)) = (file.parent(), serde_json::to_vec(&stored)) {
            let _ = std::fs::create_dir_all(folder).and_then(|()| std::fs::write(&file, text));
        }
        Ok(stored.findings)
    }

    /// Removes the answers for other trees than `trees`.
    pub(super) fn clean<C: Checker>(trees: [&Tree; 2]) {
        let entries = std::fs::read_dir(Stored::folder::<C>(trees[0])).into_iter().flatten().flatten();
        let is_old = |entry: &std::fs::DirEntry| trees.iter().all(|tree| entry.file_name() != tree.hash.as_str());
        entries.filter(is_old).for_each(|entry| {
            let _ = std::fs::remove_file(entry.path());
        });
    }
}
