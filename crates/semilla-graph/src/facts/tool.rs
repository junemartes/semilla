//! What the collector needs to know about one language server.

use serde_json::Value;

use super::hover::Hover;
use super::program::Program;
use super::text::{Columns, in_name};

/// The files of the project that are open in a server.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Opens {
    /// Each file: the server knows no other ones.
    All,
    /// None: the server reads the files itself, and it is faster with no open file.
    None,
    /// The files that get a question. The server keeps the state of the compiler for this count of
    /// files, so no more of them are open at the same time.
    Few(usize),
}

impl Opens {
    /// The count of the files that can get a question at the same time.
    pub(super) const fn count(self) -> usize {
        match self {
            Opens::All | Opens::None => usize::MAX,
            Opens::Few(count) => count,
        }
    }
}

/// A language server.
pub(super) trait Tool {
    /// The name of the program in a message.
    const NAME: &'static str;

    /// What a column in a message of the server counts.
    const COLUMNS: Columns = Columns::Bytes;

    const OPENS: Opens = Opens::All;

    /// The name in the protocol of the language of a file that opens because of a question. A library
    /// file opens when the server is fast only with an open file.
    const LIBRARY: Option<&'static str> = None;

    /// The method that gives the symbol of a name, with the place of its declaration and the place of
    /// its definition. It is for a language where an item can have the two in different files. The
    /// server knows the definition only when it is in the file of the question or in a file that this
    /// one includes.
    const SYMBOLS: Option<&'static str> = None;

    /// The message that tells that the project is loaded: its method, and the field `type` of its
    /// parameters. It is for a server that gives wrong answers before that.
    const READY: Option<[&'static str; 2]> = None;

    /// The method that gives the text of a library file which is not a file of the computer, such as
    /// a file in the archive of the library. Its answer is the text.
    const CONTENTS: Option<&'static str> = None;

    /// True for a server that finds a type by its name alone when it does not know which one the code
    /// means. The type can be a different one. The server then has no text about the name.
    const GUESSES: bool = false;

    /// True for a symbol of [`Tool::SYMBOLS`] that is the same one in each file that has the
    /// identity `id`. `path` is the file of the declaration.
    fn is_shared(_id: &str, _path: &str) -> bool {
        true
    }

    /// The symbol text of an item with the identity `id`: `size().`. It is `None` for a variable of a
    /// function. The collector needs it when the syntax tree does not show the declaration.
    fn symbol_text(_id: &str, _name: &str) -> Option<String> {
        None
    }

    /// The path in the facts of a library file, from its address in [`Tool::CONTENTS`].
    fn library_path(_address: &str) -> Option<String> {
        None
    }

    /// The settings by the name of their section, for a server that asks for them.
    fn configuration() -> Value {
        Value::Null
    }

    /// The signature of the item or of the variable `name`, from the text about it.
    fn signature(hover: &Hover, name: &str) -> String;

    /// True when the text of a variable can name a type that has a definition: the text after the
    /// colon has a word with a large letter and a small letter after it. A type parameter such as
    /// `T` has no definition of its own.
    fn names_a_type(text: &str) -> bool {
        text.split_once(':').is_some_and(|(_, kind)| Self::has_type_name(kind))
    }

    /// True for a type with such a word.
    fn has_type_name(kind: &str) -> bool {
        kind.split(|letter| !in_name(letter)).any(|word| {
            let large = word.find(|letter: char| letter.is_ascii_uppercase());
            large.is_some_and(|large| word[large..].contains(|letter: char| letter.is_ascii_lowercase()))
        })
    }

    /// True when the text about an import shows that the server knows it. The question is about an
    /// import that leads to no file.
    fn knows_import(_text: &str) -> bool {
        false
    }

    /// The documentation in the text about a name.
    fn documentation(hover: &Hover) -> Option<&str>;
}

impl Tool for Program {
    const NAME: &'static str = "rust-analyzer";

    fn signature(hover: &Hover, _: &str) -> String {
        hover.signature()
    }

    fn documentation(hover: &Hover) -> Option<&str> {
        hover.documentation()
    }
}
