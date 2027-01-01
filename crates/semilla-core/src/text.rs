//! The escape of text that comes from the agent or from the repository (batch 5k, A2).
//!
//! An intent, a group title, a reason, a claim argument, a path, an identifier, the literal
//! text in a fact, and each diff line are data. A terminal, a Markdown viewer, or a browser
//! must not read them as commands or as layout. Each output uses the functions of this module:
//! a hidden character shows as an escape (`\n`, `\r`, `\t`, `\u{1b}`).

use std::fmt::Write as _;
/// True for a character that a terminal or a viewer does not show as a mark: the C0 and C1
/// control characters, DEL, the bidirectional controls, the zero-width characters, the line
/// and paragraph separators, and the byte order mark.
#[must_use]
pub fn is_hidden(c: char) -> bool {
    matches!(c,
        '\u{0}'..='\u{1f}' | '\u{7f}'..='\u{9f}'
        | '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'
        | '\u{200b}'..='\u{200d}' | '\u{2060}'
        | '\u{2028}' | '\u{2029}' | '\u{feff}')
}

fn push_escape(out: &mut String, c: char) {
    match c {
        '\n' => out.push_str("\\n"),
        '\r' => out.push_str("\\r"),
        '\t' => out.push_str("\\t"),
        c => {
            let _ = write!(out, "\\u{{{:x}}}", c as u32);
        }
    }
}

/// Text for one line: each hidden character is an escape, also a line break. The result
/// never starts a new output line.
#[must_use]
pub fn inline(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if is_hidden(c) { push_escape(&mut out, c) } else { out.push(c) }
    }
    out
}

/// Adds one line to a text of the terminal. The line can hold text of the agent or of the
/// repository: each hidden character is an escape, so no part of it starts a new line.
pub fn put_line(out: &mut String, line: &str) {
    out.push_str(&inline(line));
    out.push('\n');
}

/// Text for a block (a diff, a source text, the output of a tool): the line breaks stay, and
/// each other hidden character is an escape.
#[must_use]
pub fn block(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if c != '\n' && is_hidden(c) {
            push_escape(&mut out, c);
        } else {
            out.push(c);
        }
    }
    out
}

/// A block inside a line of a report: each line after the first one starts with `indent`, so
/// no line of the block is at the start of an output line.
#[must_use]
pub fn block_indent(text: &str, indent: &str) -> String {
    block(text).replace('\n', &format!("\n{indent}"))
}

/// The line of each reviewer output that tells what the quote marks are (batch 5k, A3).
pub const AGENT_TEXT_NOTE: &str = "Text in quote marks is the text of the agent. Semilla does not check it.";

/// The line mark of a fact text (design 54.7). A fact text is one line in the record. A text
/// of code that goes in a block (a block text) starts and ends with this mark, and each line
/// end in it is this mark: `⏎if a {⏎    b();⏎}⏎`. The spaces after a mark are the indent of
/// the line. The mark is not a token of Rust.
pub const LINE_MARK: char = '⏎';

/// The parts of a fact text: `(false, text)` is text of the fact line, and `(true, text)` is
/// a block text without its quote marks and its two border marks. A block text is between
/// a quote mark with a line mark after it and a line mark with a quote mark after it. A line
/// of Rust code does not start with a quote mark, so a quote mark in the code is not a border.
fn parts(text: &str) -> Vec<(bool, &str)> {
    let (open, close) = (format!("`{LINE_MARK}"), format!("{LINE_MARK}`"));
    let (mut out, mut rest) = (Vec::new(), text);
    while let Some(start) = rest.find(&open) {
        let inner = &rest[start + open.len()..];
        let Some(end) = inner.find(&close) else { break };
        out.push((false, &rest[..start]));
        out.push((true, &inner[..end]));
        rest = &inner[end + close.len()..];
    }
    out.push((false, rest));
    out
}

/// A text with one space in place of each line mark. A mark at the start or at the end of the
/// text gives nothing.
fn one_row(text: &str) -> String {
    let mut out = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c != LINE_MARK {
            out.push(c);
            continue;
        }
        while chars.peek() == Some(&' ') {
            chars.next();
        }
        if chars.peek().is_some() && !out.is_empty() && !out.ends_with(' ') {
            out.push(' ');
        }
    }
    out
}

/// A fact text with no line mark, for an output that has one line only. Each character of
/// the code stays.
#[must_use]
pub fn flat_text(text: &str) -> String {
    parts(text)
        .into_iter()
        .map(|(block, part)| if block { format!("`{}`", one_row(part)) } else { one_row(part) })
        .collect()
}

/// The words of the agent, in quote marks (batch 5k, A3). A quote mark and a backslash in the
/// text get a backslash, so the text cannot close the quote.
#[must_use]
pub fn quoted(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' | '\\' => {
                out.push('\\');
                out.push(c);
            }
            c if is_hidden(c) => push_escape(&mut out, c),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The escape form of a name with characters outside ASCII: `сharge` gives `\u{441}harge`.
/// `None` for a name of ASCII characters only.
#[must_use]
pub fn ascii_form(name: &str) -> Option<String> {
    if name.is_ascii() {
        return None;
    }
    Some(
        name.chars()
            .map(|c| if c.is_ascii() { c.to_string() } else { format!("\\u{{{:x}}}", c as u32) })
            .collect(),
    )
}

/// The text of a value for a line, with no unique word of the driver (R66.10-1). The driver gives
/// a value that it cannot compute a unique word (`unknown_WHAT#…`), so that the value is never
/// equal to another value; the line shows only the cause: `not known: the limit of the digest
/// (unknown_digest#4.2.17)` gives `not known: the limit of the digest`.
#[must_use]
pub fn without_unique(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find(" (unknown_") {
        out.push_str(&rest[..at]);
        let tail = &rest[at + 2..];
        match tail.find(')') {
            Some(end) => rest = &tail[end + 1..],
            None => {
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

/// The causes of the parts of a text that the driver cannot compute or print (R66.10-1,
/// R66.11-1): each part `not known: CAUSE (unknown_WHAT#…)` gives `CAUSE`, in the order of the
/// text, each cause one time. A text with no such part gives an empty list.
#[must_use]
pub fn unknown_causes(text: &str) -> Vec<String> {
    let mut causes: Vec<String> = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find(" (unknown_") {
        let before = &rest[..at];
        if let Some(start) = before.rfind("not known: ") {
            let cause = before[start + "not known: ".len()..].to_string();
            if !causes.contains(&cause) {
                causes.push(cause);
            }
        }
        rest = &rest[at + 2..];
    }
    causes
}

#[cfg(test)]
mod tests {
    use super::*;

    // R66.11-1 and R66.11-4: the cause of each part that the driver cannot compute or print. A
    // text with no such part has no cause; a word "not known" with no unique word is no part.
    // rule+ R66.11-4
    // rule- R66.11-4
    #[test]
    fn each_part_that_the_driver_cannot_compute_gives_its_cause() {
        assert_eq!(
            unknown_causes("definition not known: the limit of the depth (unknown_digest#4.2.17)"),
            vec!["the limit of the depth"]
        );
        assert_eq!(
            unknown_causes(
                "impl A {\n not known: the printer of the compiler cannot print an `else` that is not a block (unknown_print#1.0.5) }\nnot known: x (unknown_print#1.1.6) not known: x (unknown_print#1.2.7)"
            ),
            vec!["the printer of the compiler cannot print an `else` that is not a block", "x"]
        );
        assert_eq!(unknown_causes("definition #7bc0ee4d6f74515f"), [] as [std::string::String; 0]);
        assert_eq!(unknown_causes("the value is not known: a text (b)"), [] as [std::string::String; 0]);
    }

    #[test]
    fn a_value_line_has_no_unique_word_of_the_driver() {
        assert_eq!(
            without_unique("definition not known: the limit of the digest (unknown_digest#4.2.17)"),
            "definition not known: the limit of the digest"
        );
        assert_eq!(without_unique("definition #7bc0ee4d6f74515f"), "definition #7bc0ee4d6f74515f");
        assert_eq!(without_unique("a (b) c"), "a (b) c");
    }

    #[test]
    fn hidden_characters_show_as_escapes() {
        let text = "a\nresult: accepted\u{1b}[8m\r\t\u{7f}\u{85}\u{202e}\u{200b}\u{2028}\u{2029}\u{feff}\u{61c}\u{2066}é·";
        let line = inline(text);
        assert_eq!(
            line,
            "a\\nresult: accepted\\u{1b}[8m\\r\\t\\u{7f}\\u{85}\\u{202e}\\u{200b}\\u{2028}\\u{2029}\\u{feff}\\u{61c}\\u{2066}é·"
        );
        assert!(!line.chars().any(is_hidden));
        // A block keeps its lines.
        assert_eq!(block("a\n\u{1b}b\r\n"), "a\n\\u{1b}b\\r\n");
        assert_eq!(block_indent("error\nresult: accepted", "    "), "error\n    result: accepted");
        // The text cannot close its quote.
        assert_eq!(quoted("a\" · 0 to read\n\\"), "\"a\\\" · 0 to read\\n\\\\\"");
        assert_eq!(ascii_form("сharge").as_deref(), Some("\\u{441}harge"));
        assert_eq!(ascii_form("charge"), None);
    }
}
