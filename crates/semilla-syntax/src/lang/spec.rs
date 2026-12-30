//! The interface of a language: each fact about it that the rest of Semilla asks for.
//!
//! A language is a type that implements [`Language`]. The languages of one family (JavaScript and
//! TypeScript) share one type that implements [`Syntax`]. A part of Semilla that needs a fact
//! about a language asks this interface for it, and it never compares the name of the language.
//! So a new language is a new implementation, with no change of the engine.

use std::ops::Range;

use tree_sitter::Node;

use super::lower::Lower;
use super::scan::Scan;
use super::{Lang, Parsed, marks};
use crate::rs::{SyntaxKind, SyntaxNode};

/// One language: its name, its files, and its grammar.
pub(super) trait Language {
    /// The name in a message.
    const NAME: &'static str;
    /// The extensions of its files, in small letters.
    const EXTENSIONS: &'static [&'static str];
    /// The rules that the languages of its family share.
    type Syntax: Syntax;

    /// The grammar whose tree the language lowers. Rust has none: its tree is the tree of
    /// `ra_ap_syntax`.
    fn grammar() -> Option<tree_sitter::Language>;

    /// True for a file with no extension whose folder tells the language.
    fn has_folder_of(_path: &str) -> bool {
        false
    }
}

/// The rules of a family of languages.
pub(super) trait Syntax: 'static {
    const LAYOUT: Layout = Layout::Free;
    const COMMENTS: Comments;
    const WORDS: Words;
    const FLOW: Flow;
    const READING: Reading = Reading::Code;
    /// The values that a string can hold.
    const TEMPLATE: Option<Template> = None;
    /// True for a language with regular expressions between two `/`.
    const REGEX: bool = false;

    /// The tree of a marked text.
    fn parse(lang: Lang, marked: &str) -> Parsed;

    /// The place of each mark that the layout of a file gives (see [`marks::mark`]).
    fn marks(_: Lang, _: &str) -> Vec<(usize, char)> {
        Vec::new()
    }

    /// The place of each mark of a part of a file (see [`marks::mark_part`]).
    fn part_marks(_: Lang, _: &str) -> Vec<(usize, char)> {
        Vec::new()
    }

    /// True when the last statement of a part has a mark at its end in a file.
    fn is_ended(_: Lang, _part: &str) -> bool {
        false
    }

    /// The text around a marked part that makes it a whole file (see [`super::part`]).
    fn frame(lang: Lang, code: &str) -> Frame;

    /// The end of the string or the character that starts at the place of a scan.
    fn string(scan: &Scan<'_>) -> Option<usize>;

    /// True for a string literal that can hold values.
    fn is_template(_: &str) -> bool {
        false
    }

    /// The path of the module that an import in `file` names. A module of the repository is a path
    /// from its root, with an empty first part.
    fn module(_file: &str, name: &str) -> Vec<String> {
        vec![name.to_string()]
    }

    /// The part of the text of a string in an import that is the name of a package, for a language
    /// whose import writes no other name.
    fn import_name(_text: &str) -> Option<Range<usize>> {
        None
    }

    /// The names of the type of a function that stands outside its type, outermost first.
    fn owner(_function: &SyntaxNode) -> Vec<String> {
        Vec::new()
    }

    /// The kinds of list that take no `,` after their last element.
    const STRICT_LISTS: &'static [SyntaxKind] = &[];

    /// True when two functions of one type can have one name and different parameters.
    const OVERLOADS: bool = false;

    /// True when a variable can have its type after its name and a colon, and the code with no type
    /// still reads as the same definition.
    const TYPE_AFTER_NAME: bool = false;

    /// True for a method that runs the function in its arguments one time for each item.
    fn runs_for_each_item(_: Method<'_>) -> bool {
        false
    }

    /// The name of the sign when it turns a check of the language off, such as `unsafe`.
    fn unchecked(_: Sign<'_>) -> Option<&'static str> {
        None
    }

    /// The name of the condition when an element of this kind with these first tokens selects code for some
    /// builds, such as `#[cfg(test)]`.
    fn condition(_: SyntaxKind, _: &[&str]) -> Option<&'static str> {
        None
    }

    /// True for the text of a file that a tool wrote for a machine and not for a reader. The index
    /// names such a file and has none of its functions.
    fn is_minified(_: &str) -> bool {
        false
    }

    /// The text of a marked text for a result with no file: the marks give its layout.
    fn render(marked: &str) -> String {
        marks::strip(marked).into_owned()
    }
}

/// A method of a type, as the language server names it.
#[derive(Clone, Copy, Debug)]
pub struct Method<'a> {
    /// The name of the type.
    pub owner: &'a str,
    pub name: &'a str,
    /// True for a type of a library.
    pub in_library: bool,
}

/// A token or a comment, for the question if it turns a check off.
#[derive(Clone, Copy, Debug)]
pub enum Sign<'a> {
    Token {
        text: &'a str,
        /// True when the token is a type.
        is_type: bool,
    },
    Comment(&'a str),
}

impl Sign<'_> {
    /// The word of the list that starts the text of a comment. A blank in the text has no meaning.
    pub(super) fn directive(self, words: &[&'static str]) -> Option<&'static str> {
        let Sign::Comment(text) = self else {
            return None;
        };
        let plain = |text: &str| text.split_whitespace().collect::<String>();
        let text = plain(text.trim_start_matches(['/', '*', '#', ' ', '\t']));
        words.iter().copied().find(|word| text.starts_with(&plain(word)))
    }
}

/// The lowering of the tree of a grammar.
pub(super) trait Grammar: Sized {
    /// The kind of a node whose parts need no form of their own.
    fn kind(kind: &str) -> Option<SyntaxKind>;

    /// Writes a named node that [`Grammar::kind`] does not know.
    fn node(low: &mut Lower<'_, Self>, node: Node<'_>);

    /// True for a token that the grammar misses and the code does not need: it is no error.
    fn allows(_: Node<'_>) -> bool {
        false
    }
}

/// The text before a part of a file and the text after it.
pub(super) type Frame = (&'static str, &'static str);

/// What the line breaks and the indents of a language mean.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    /// Nothing: each statement end and each block edge is a token.
    Free,
    /// A line break can end a statement.
    Ends,
    /// A line break ends a statement, and an indent makes a block.
    Blocks,
}

/// What the text view of the review page shows for the code of a language.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reading {
    /// Words and signs in place of a part of the syntax.
    Signs,
    /// The code as it is.
    Code,
}

/// The comments of a language.
#[derive(Clone, Copy, Debug)]
pub struct Comments {
    /// The start of a comment to the line end.
    pub line: &'static str,
    /// True for a language with the comments `/* … */`.
    pub block: bool,
    /// True when each line of a block comment is a line of its text, with a `*` before it.
    pub stars: bool,
    pub docs: Docs,
    /// The first signs of the other lines directly above an item that belong to it, such as an
    /// attribute.
    pub above: &'static [&'static str],
}

/// Where the documentation of an item is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Docs {
    /// In the comments of Rust: a run of `///` lines, `//!`, or `/** … */`.
    Lines,
    /// In a comment `/** … */`.
    Block,
    /// In the comments of Doxygen: the ones of Rust. With a `<` after its mark, a comment is about
    /// the code before it, so it is no doc of the next item.
    Doxygen,
    /// In the string at the start of the body.
    Text,
    /// In the plain comments directly above the item: no comment is a doc by its form.
    Plain,
}

/// The values that a string holds: `${a}` or `{a}`.
#[derive(Clone, Copy)]
pub(super) struct Template {
    /// The text before a value; a `}` ends it.
    pub(super) open: &'static str,
    /// True when `{{` is the text `{`, and a `:` starts the format of the value.
    pub(super) formats: bool,
}

/// The words of a language that have a meaning for a review.
#[derive(Clone, Copy, Debug)]
pub struct Words {
    /// The words before the name of a new local; the first one is the usual one. Empty when an
    /// assignment makes the local.
    pub locals: &'static [&'static str],
    /// The word that starts each function. None when a function can start with its name.
    pub function: Option<&'static str>,
    /// The first tokens of the head of a function, a closure, or a loop.
    pub heads: &'static [&'static str],
    /// The tokens whose meaning comes from the function or the loop around them.
    pub control: &'static [&'static str],
    /// The tokens of code that a reviewer must not miss in a large item.
    pub notable: &'static [&'static str],
    /// True when `$` is a letter of a name.
    pub dollar: bool,
}

/// How the statements of a language run.
#[derive(Clone, Copy, Debug)]
pub struct Flow {
    pub scopes: Scopes,
    /// True when a `(` and a `)` that are no part of the condition stand around it.
    pub brackets: bool,
    pub cases: Cases,
    /// The types of the result of a function that does not return.
    pub never: &'static [&'static str],
    /// The names of the language whose call does not return. A macro has its `!`.
    pub stops: &'static [&'static str],
}

/// How the cases of a `match` or of a `switch` run.
#[derive(Clone, Copy, Debug)]
pub struct Cases {
    pub falls: Falls,
    /// True when `break` leaves the switch, and not the loop around it.
    pub breaks: bool,
    /// The word of a switch that always runs one of its cases. Any other switch can run none.
    pub total: Option<&'static str>,
}

/// When the end of a case runs on into the next case.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Falls {
    Never,
    /// When its last statement is this word.
    Word(&'static str),
    /// When its head ends with a `:` and no statement leaves it.
    Always,
}

/// Where a local has a meaning.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scopes {
    /// In its whole function.
    Function,
    /// In its block. A declaration with one of the words `hoisted` holds in the whole function.
    Block { hoisted: &'static [&'static str] },
}
