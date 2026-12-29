//! The text that a server shows for a name or for an expression, as markdown.

use std::sync::LazyLock;

use regex::{Captures, Regex};
use semilla_syntax::rs::{Edition, SyntaxKind};
use serde::Deserialize;

use super::text::in_name;

/// The line between two parts of the text.
const RULE: &str = "\n\n---\n\n";

/// A link of the text, with its words and its address.
static LINK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[((?:\\.|[^\[\]\\])*)\]\(([^)]*)\)").expect("a correct pattern"));

/// The answer to a question of the kind `hover`.
#[derive(Debug, Deserialize)]
#[serde(from = "Answer")]
pub(super) struct Hover {
    /// One markdown text for each form of the answer.
    text: String,
}

/// The answer in the form of the protocol.
#[derive(Debug, Deserialize)]
struct Answer {
    contents: Contents,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum Contents {
    Part(Part),
    Parts(Vec<Part>),
}

/// A part of the older form of the protocol.
#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum Part {
    Code { language: String, value: String },
    Markdown { value: String },
    Text(String),
}

/// What the text says about an expression.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Shown<'a> {
    pub(super) kind: &'a str,
    pub(super) coerced: Option<&'a str>,
    pub(super) item: Option<&'a str>,
}

impl From<Answer> for Hover {
    fn from(answer: Answer) -> Hover {
        let parts = match answer.contents {
            Contents::Part(part) => vec![part],
            Contents::Parts(parts) => parts,
        };
        let texts: Vec<String> = parts.into_iter().map(String::from).collect();
        // The address of a file of this computer says nothing to a reader of the page.
        let link = |link: &Captures<'_>| {
            let is_page = link[2].starts_with("http") || !link[2].contains("://");
            if is_page { &link[0] } else { &link[1] }.to_string()
        };
        Hover {
            text: LINK.replace_all(&texts.join(RULE), link).into_owned(),
        }
    }
}

impl From<Part> for String {
    fn from(part: Part) -> String {
        match part {
            Part::Code { language, value } => format!("```{language}\n{value}\n```"),
            Part::Markdown { value: text } | Part::Text(text) => text,
        }
    }
}

impl Hover {
    #[cfg(test)]
    pub(super) fn new(text: &str) -> Hover {
        Hover { text: text.to_string() }
    }

    pub(super) fn text(&self) -> &str {
        &self.text
    }

    /// True when the server says nothing about the name.
    pub(super) fn is_empty(&self) -> bool {
        self.text.trim().is_empty()
    }

    /// The first block of code, and the text after it.
    pub(super) fn parts(&self) -> Option<(&str, &str)> {
        let (_, block) = self.text.split_once("```")?.1.split_once('\n')?;
        let (code, rest) = block.split_once("\n```")?;
        Some((code.trim(), rest.trim()))
    }

    /// The contents of the Rust code blocks.
    fn code(&self) -> impl Iterator<Item = &str> {
        let blocks = self.text.split("```rust\n").skip(1);
        blocks.filter_map(|block| block.split_once("\n```").map(|(code, _)| code))
    }

    /// The signature of a name: the last of the first two code blocks, with no comment. The first
    /// block is the path of the item when the text has two blocks. The signature of a member has
    /// no line of its trait or `impl`.
    pub(super) fn signature(&self) -> String {
        let block = self.code().take(2).last().unwrap_or_default();
        let text = without_comments(block);
        member(&text).unwrap_or(&text).trim().to_string()
    }

    /// The parts after the first one.
    pub(super) fn notes(&self) -> impl Iterator<Item = &str> {
        self.text.split(RULE).skip(1).map(str::trim)
    }

    /// The documentation of a name: the first part after the code that is not a value of the
    /// compiler (a type parameter, a size, an offset).
    pub(super) fn documentation(&self) -> Option<&str> {
        let text = self.notes().find(|part| !is_value(part))?;
        (!text.is_empty()).then_some(text)
    }

    /// The types of an expression. A block of code has the type. A block of text has a line with
    /// a label and the type, and a second line for the type after a coercion. The traits of the
    /// type are in the block of text or after the block of code. The text of a trait is between
    /// two backticks, and a type has no backtick.
    pub(super) fn expression(&self) -> Option<Shown<'_>> {
        let text = &self.text;
        let (language, rest) = text.strip_prefix("```")?.split_once('\n')?;
        let (block, _) = rest.split_once("\n```")?;
        let mut lines = block.lines();
        let labels = language == "text";
        let kind = if labels { lines.next().and_then(labelled)?.1 } else { block.trim() };
        let coerced = lines.next().filter(|_| labels).and_then(labelled);
        let item = text.split_once("`Iterator<Item = ").and_then(|(_, item)| item.split_once(">`"));
        Some(Shown {
            kind,
            coerced: coerced.filter(|(label, _)| *label == "Coerced to").map(|(_, kind)| kind),
            item: item.map(|(item, _)| item),
        })
    }
}

/// The label and the type of a line, for example `Coerced to:  &str`.
fn labelled(line: &str) -> Option<(&str, &str)> {
    line.split_once(':').map(|(label, kind)| (label.trim(), kind.trim()))
}

/// True for a part with values of the compiler: `` `T` = `u8` ``, `size = 8`, and so on.
fn is_value(part: &str) -> bool {
    let parameter = part.strip_prefix('`').and_then(|rest| rest.split_once('`'));
    parameter.is_some_and(|(name, rest)| !name.is_empty() && rest.starts_with(" = "))
        || ["size = ", "align = ", "offset = "].iter().any(|label| part.starts_with(label))
}

/// The text with no comment, and with no white space before a comment.
fn without_comments(text: &str) -> String {
    text.split_inclusive('\n').fold(String::new(), |code, line| match line.split_once("//") {
        Some((before, comment)) => {
            let end = if comment.ends_with('\n') { "\n" } else { "" };
            format!("{}{end}", (code + before).trim_end())
        }
        None => code + line,
    })
}

/// The text after the line of the trait or the `impl` that has a member, or `None`. The line of a
/// member starts with a keyword. The keyword `where` starts the conditions of the trait itself.
fn member(text: &str) -> Option<&str> {
    let (owner, rest) = text.split_once('\n')?;
    let has_owner = owner.split(|letter| !in_name(letter)).any(|word| word == "impl" || word == "trait");
    let first = rest.trim_start().split(|letter| !in_name(letter)).next()?;
    let keyword = SyntaxKind::from_keyword(first, Edition::Edition2021)?;
    (has_owner && keyword != SyntaxKind::WHERE_KW).then_some(rest)
}
