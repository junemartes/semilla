//! The text of a file of a tree, and its code.
//!
//! The check reads a JavaScript, TypeScript, or Python file with the marks of its layout (see
//! [`semilla_syntax::lang::marks`]). The marks need a parse, and most files of a tree are equal
//! in the two trees: no statement reads them. So a text gets its marks when the check reads its
//! code for the first time. The comparison of two files needs no marks: files with equal bytes
//! have equal marks.

use std::borrow::Cow;
use std::ops::Deref;
use std::sync::{Arc, OnceLock};

use semilla_syntax::lang::{Lang, Layout, marks};

/// The bytes of a mark.
const MARK: usize = marks::END.len_utf8();

/// The text of a file, or a text that an intent file makes. It reads as its code: the text with
/// the marks of its layout.
#[derive(Clone, Debug, Default)]
pub(crate) struct TreeText {
    /// The text of the file with no marks, or a made text with its marks.
    text: String,
    /// The language that gives the marks to a file: none for a file with no marks and for a
    /// made text.
    layout: Option<Lang>,
    /// The code of a file, which each clone of the text shares.
    code: Arc<OnceLock<Code>>,
}

/// The text of a file with the marks of its layout.
#[derive(Clone, Debug)]
struct Code {
    text: String,
    /// The byte of each mark: in this text, and in the file.
    marks: Vec<(usize, usize)>,
}

impl TreeText {
    /// The text of the file at `path`.
    pub(crate) fn of_file(path: &str, text: String) -> TreeText {
        TreeText {
            text,
            layout: Lang::of_path(path).filter(|lang| lang.layout() != Layout::Free),
            code: Arc::default(),
        }
    }

    fn code(&self) -> Option<&Code> {
        self.layout.map(|lang| {
            self.code.get_or_init(|| {
                let text = marks::mark(lang, &self.text);
                let places = text.match_indices(marks::is_mark).enumerate();
                let marks = places.map(|(k, (at, _))| (at, at - k * MARK)).collect();
                Code { text, marks }
            })
        })
    }

    /// The byte of each mark of a file: in its code, and in the file.
    pub(crate) fn marks(&self) -> &[(usize, usize)] {
        self.code().map_or(&[], |code| code.marks.as_slice())
    }

    /// The text as it was given: a file of a loaded tree has no marks here.
    pub(crate) fn source(&self) -> &str {
        &self.text
    }

    /// The text with no marks.
    pub(crate) fn file(&self) -> Cow<'_, str> {
        if self.layout.is_some() {
            Cow::Borrowed(&self.text)
        } else {
            marks::strip(&self.text)
        }
    }

    /// The text of a file that the check reads as data: it gets no marks.
    pub(crate) fn data(&self) -> TreeText {
        self.file().into_owned().into()
    }
}

impl From<String> for TreeText {
    /// A made text, with the marks that it has.
    fn from(text: String) -> TreeText {
        TreeText {
            text,
            layout: None,
            code: Arc::default(),
        }
    }
}

impl Deref for TreeText {
    type Target = str;

    fn deref(&self) -> &str {
        self.code().map_or(&self.text, |code| &code.text)
    }
}

impl PartialEq for TreeText {
    fn eq(&self, other: &TreeText) -> bool {
        if self.layout == other.layout {
            self.text == other.text
        } else {
            **self == **other
        }
    }
}

#[cfg(test)]
mod tests {
    use super::TreeText;

    /// A comparison of two files reads no code, and all clones of a text share the code of the
    /// first read.
    #[test]
    fn a_file_gets_its_marks_on_the_first_read_of_its_code() {
        let file = || TreeText::of_file("a.py", "if x:\n    y()\n".to_string());
        let (old, new) = (file(), file());
        let clone = old.clone();
        assert_eq!(old, new);
        assert_eq!(old.file(), "if x:\n    y()\n");
        assert_eq!(old.source(), old.file());
        assert!(old.code.get().is_none() && new.code.get().is_none());
        assert_eq!(clone.marks().len(), 3);
        assert!(old.code.get().is_some() && new.code.get().is_none());
        // A made text has its marks already, and it equals the code of the file.
        assert_eq!(TreeText::from(old.to_string()), new);
        assert_eq!(old.data().marks(), []);
    }
}
