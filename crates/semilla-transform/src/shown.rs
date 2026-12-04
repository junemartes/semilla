//! The text of the two trees and of the intent file in an output.
//!
//! No text that comes from the two trees or from the intent file (a path, a name, a piece of
//! code, a sentence of a step) starts a new line of an output or hides text. In a one-line
//! place, each control character prints as its escape in the form of a string of the intent
//! file (`\n`, `\t`, `\u{1b}`). A block of code that prints as lines keeps its line breaks and
//! its tabs; each other control character prints as its escape there too. A character that
//! changes the direction of the text counts as a control character: it can hide text.

use std::fmt::Write as _;

/// The escapes of a text for an output.
pub(crate) trait Shown {
    /// The text for a one-line place: each control character as its escape.
    fn line(&self) -> String;

    /// The text for a block of lines: each control character other than a line break and a
    /// tab as its escape.
    fn block(&self) -> String;

    /// The text as a string of the intent file, with its quotes, that a writer can paste back:
    /// a `\\` and a `"` take a `\\` before them, and each control character is its escape.
    fn quoted(&self) -> String;
}

impl Shown for str {
    fn line(&self) -> String {
        self.escaped(|_| true)
    }

    fn block(&self) -> String {
        self.escaped(|c| !matches!(c, '\n' | '\t'))
    }

    fn quoted(&self) -> String {
        let inner = self.replace('\\', "\\\\").replace('"', "\\\"");
        format!("\"{}\"", inner.line())
    }
}

/// The escape of one text with a filter of the control characters to escape.
trait Escaped {
    fn escaped(&self, escape: impl Fn(char) -> bool) -> String;
}

impl Escaped for str {
    fn escaped(&self, escape: impl Fn(char) -> bool) -> String {
        if !self.chars().any(|c| Hidden(c).is() && escape(c)) {
            return self.to_string();
        }
        self.chars().fold(String::with_capacity(self.len()), |mut out, c| {
            match c {
                _ if !(Hidden(c).is() && escape(c)) => out.push(c),
                '\n' => out.push_str("\\n"),
                '\t' => out.push_str("\\t"),
                '\r' => out.push_str("\\r"),
                '\0' => out.push_str("\\0"),
                _ => {
                    let _ = write!(out, "\\u{{{:x}}}", u32::from(c));
                }
            }
            out
        })
    }
}

/// A character that starts a line, moves the cursor, starts a terminal sequence, or changes the
/// direction of the text.
struct Hidden(char);

impl Hidden {
    fn is(&self) -> bool {
        self.0.is_control() || matches!(self.0, '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
    }
}
