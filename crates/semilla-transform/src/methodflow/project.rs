//! An interactive review can go to each declaration, so the index includes the files that replay
//! skips.

use semilla_core::methodflow::ProjectFlow;

use super::Source;
use crate::Files;
use crate::check::FileDiff;
use crate::elems::Els;

impl Files {
    /// Complete the interactive index with the untouched files that replay can skip. A file with
    /// edits already has its paired declarations.
    pub fn index_project(&self, new: &Self, project: &mut ProjectFlow) {
        let equal = self.texts.iter().filter(|(path, old)| new.texts.get(*path) == Some(*old));
        let rust = equal.filter(|(path, _)| FileDiff::is_rust(path) && !self.non_utf8.contains(*path));
        project.items.extend(rust.flat_map(|(path, text)| {
            let src = Source::parse(text);
            Els::of(&src).unchanged_items(path, &src)
        }));
    }
}
