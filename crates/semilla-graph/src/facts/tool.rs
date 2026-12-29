//! What the collector needs to know about one language server.

use serde_json::Value;

use super::hover::Hover;
use super::program::Program;
use super::text::{Columns, in_name};

/// A language server.
pub(super) trait Tool {
    /// The name of the program in a message.
    const NAME: &'static str;

    /// What a column in a message of the server counts.
    const COLUMNS: Columns = Columns::Bytes;

    /// The name in the protocol of the language of a library file, for a server that is fast only
    /// with an open file.
    const LIBRARY: Option<&'static str> = None;

    /// The message that tells that the project is loaded: its method, and the field `type` of its
    /// parameters. It is for a server that gives wrong answers before that.
    const READY: Option<[&'static str; 2]> = None;

    /// The method that gives the text of a library file which is not a file of the computer, such as
    /// a file in the archive of the library. Its answer is the text.
    const CONTENTS: Option<&'static str> = None;

    /// True for a server that finds a type by its name alone when it does not know which one the code
    /// means. The type can be a different one. The server then has no text about the name.
    const GUESSES: bool = false;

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
