//! An interactive review can go to each declaration, so the index includes the files that replay
//! skips.

use semilla_core::methodflow::ProjectFlow;
use semilla_syntax::lang::Lang;

use super::Source;
use crate::Files;
use crate::elems::Els;

impl Files {
    /// Complete the interactive index with the untouched files that replay can skip. A file with
    /// edits already has its paired declarations. A minified script has none here: no reader
    /// follows its code.
    pub fn index_project(&self, new: &Self, project: &mut ProjectFlow) {
        let equal = self.texts.iter().filter(|(path, old)| new.texts.get(*path) == Some(*old));
        let sources = equal
            .filter(|(path, _)| !self.non_utf8.contains(*path))
            .filter_map(|(path, text)| Some((path, text, Lang::of_path(path)?)))
            .filter(|(_, text, lang)| !lang.is_minified(&text.file()));
        project.items.extend(sources.flat_map(|(path, text, lang)| {
            let src = Source::parse(text, lang);
            Els::of(&src).unchanged_items(path, &src)
        }));
    }
}
