//! Rust: its tree is the tree of `ra_ap_syntax`, and its layout has no meaning.

use super::scan::{Quote, Scan};
use super::spec::{Cases, Comments, Docs, Falls, Flow, Frame, Language, Method, Reading, Scopes, Sign, Syntax, Words};
use super::{Lang, Parsed};
use crate::rs::{Edition, SyntaxKind, ast};

pub(super) struct Rust;

impl Language for Rust {
    const NAME: &'static str = "Rust";
    const EXTENSIONS: &'static [&'static str] = &["rs"];
    type Syntax = Rust;

    fn grammar() -> Option<tree_sitter::Language> {
        None
    }
}

/// The first tokens of the head of a function, a closure, or a loop.
const HEADS: &[&str] = &["fn", "for", "while", "loop", "|", "||"];
/// The tokens whose meaning comes from the function or the loop around them.
const CONTROL: &[&str] = &["return", "break", "continue", "?"];
/// The tokens of code that a reviewer must not miss in a large item.
const NOTABLE: &[&str] = &["unsafe", "return", "?", "panic", "unwrap", "expect", "cfg", "cfg_attr"];
/// The macros of the standard prelude with the result type `!`.
const STOPS: &[&str] = &["panic!", "unreachable!", "todo!", "unimplemented!"];

impl Syntax for Rust {
    const COMMENTS: Comments = Comments {
        line: "//",
        block: true,
        stars: false,
        docs: Docs::Lines,
        above: &["#["],
    };
    const WORDS: Words = Words {
        locals: &["let"],
        function: Some("fn"),
        heads: HEADS,
        control: CONTROL,
        notable: NOTABLE,
        dollar: false,
    };
    const FLOW: Flow = Flow {
        scopes: Scopes::Block { hoisted: &[] },
        brackets: false,
        cases: Cases {
            falls: Falls::Never,
            breaks: false,
            total: Some("match"),
        },
        never: &["!"],
        stops: STOPS,
    };

    const READING: Reading = Reading::Signs;
    const TYPE_AFTER_NAME: bool = true;

    /// A method of an iterator trait, or the own version of a type.
    fn runs_for_each_item(method: Method<'_>) -> bool {
        let owner = method.owner;
        owner.ends_with("Iterator") && !owner.starts_with("Into") && !owner.starts_with("From")
    }

    fn unchecked(sign: Sign<'_>) -> Option<&'static str> {
        matches!(sign, Sign::Token { text: "unsafe", .. }).then_some("unsafe")
    }

    fn condition(kind: SyntaxKind, first: &[&str]) -> Option<&'static str> {
        let is_cfg = matches!(first, ["#", "[", "cfg" | "cfg_attr", ..] | ["#", "!", "[", "cfg" | "cfg_attr", ..]);
        (kind == SyntaxKind::ATTR && is_cfg).then_some("cfg")
    }

    fn parse(_: Lang, text: &str) -> Parsed {
        let parse = ast::SourceFile::parse(text, Edition::Edition2021);
        let errors = parse.errors().iter().map(|e| (usize::from(e.range().start()), e.to_string())).collect();
        Parsed {
            root: parse.syntax_node(),
            errors,
        }
    }

    /// The parser of Rust reads a part as it is.
    fn frame(_: Lang, _: &str) -> Frame {
        ("", "")
    }

    fn string(scan: &Scan<'_>) -> Option<usize> {
        scan.rust_literal()
    }
}

impl Scan<'_> {
    /// The end of the Rust string or character that starts here, if one does. A `'` with no
    /// `'` after one character starts a lifetime.
    fn rust_literal(&self) -> Option<usize> {
        let rest = self.rest();
        let prefix = rest.find(|c| !matches!(c, 'b' | 'c' | 'r')).filter(|len| *len <= 2)?;
        let hashes = rest[prefix..].len() - rest[prefix..].trim_start_matches('#').len();
        let open = prefix + hashes;
        let raw = rest[..prefix].contains('r');
        if raw && rest[open..].starts_with('"') {
            let close = format!("\"{}", "#".repeat(hashes));
            let end = rest[open + 1..].find(&close).map(|at| open + 1 + at + close.len());
            return Some(self.at + end.unwrap_or(rest.len()));
        }
        if hashes == 0 && rest[open..].starts_with('"') {
            return Some(self.quoted(self.at + open, &Quote::lines("\"")));
        }
        let mut chars = rest[open..].strip_prefix('\'').filter(|_| hashes == 0)?.chars();
        let first = chars.next()?;
        (first == '\\' || chars.next() == Some('\'')).then(|| self.quoted(self.at + open, &Quote::line("'")))
    }
}
