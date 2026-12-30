//! The languages of the source files, and one lossless tree for each of them.
//!
//! Rust code has the tree of `ra_ap_syntax`. A file of each other language is parsed with its
//! tree-sitter grammar, and the parse is lowered into a tree of the same type with the same node
//! kinds: a `def` and a `function` are a `FN`, a `switch` is a `MATCH_EXPR`, a class is a `TRAIT`
//! with an `ASSOC_ITEM_LIST`. So each reader of a tree reads each language. The lowered tree is
//! lossless: its text is the text that it was made from.
//!
//! Layout can have a meaning in a language, and it has none in the tree. So a text of such a
//! language is first marked (see [`marks`]): a mark stands for each statement end and each block
//! edge that only the layout gives.
//!
//! # A new language
//!
//! 1. Implement `Language` and `Syntax` (`lang/spec.rs`) for a type of the language in a module
//!    of its own, and `Grammar` for the lowering of the nodes of its grammar.
//! 2. Add its variant to [`Lang`] and [`Lang::ALL`], and its line to `language!`.
//!
//! No other code compares languages: it asks [`Lang`] for the fact that it needs.

/// The value of an expression that uses a language as a type: `$L` is the [`spec::Language`] of
/// the value `$lang`. This is the one place that goes from the value to the type.
macro_rules! language {
    ($lang:expr, $L:ident => $body:expr) => {
        match $lang {
            $crate::lang::Lang::Rust => {
                type $L = $crate::lang::rust::Rust;
                $body
            }
            $crate::lang::Lang::Tsx => {
                type $L = $crate::lang::script::Tsx;
                $body
            }
            $crate::lang::Lang::TypeScript => {
                type $L = $crate::lang::script::TypeScript;
                $body
            }
            $crate::lang::Lang::JavaScript => {
                type $L = $crate::lang::script::JavaScript;
                $body
            }
            $crate::lang::Lang::Python => {
                type $L = $crate::lang::python::Python;
                $body
            }
            $crate::lang::Lang::Go => {
                type $L = $crate::lang::go::Go;
                $body
            }
            $crate::lang::Lang::Java => {
                type $L = $crate::lang::java::Java;
                $body
            }
            $crate::lang::Lang::Cpp => {
                type $L = $crate::lang::c::Cpp;
                $body
            }
            $crate::lang::Lang::C => {
                type $L = $crate::lang::c::C;
                $body
            }
        }
    };
}

mod braces;
mod c;
mod ends;
mod go;
mod java;
mod lower;
pub mod marks;
pub mod part;
mod python;
mod rust;
pub mod scan;
mod script;
mod spec;

use std::any::TypeId;

pub use self::spec::{Cases, Comments, Docs, Falls, Flow, Layout, Method, Reading, Scopes, Sign, Words};
use self::spec::{Language, Syntax, Template};
use crate::rs::{SyntaxElement, SyntaxKind, SyntaxNode};

/// The language of a source file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Lang {
    #[default]
    Rust,
    /// TypeScript with JSX: its grammar reads `<T>x` as an element, not as a cast.
    Tsx,
    TypeScript,
    JavaScript,
    Python,
    Go,
    Java,
    Cpp,
    C,
}

/// The parse of a text: its tree and the byte offset and the message of each error.
#[derive(Clone, Debug)]
pub struct Parsed {
    pub root: SyntaxNode,
    pub errors: Vec<(usize, String)>,
}

/// A `try` statement with its handlers. In Rust, the kind is the operator `?`.
pub const TRY_STMT: SyntaxKind = SyntaxKind::TRY_EXPR;
/// A `throw` or a `raise`.
pub const THROW: SyntaxKind = SyntaxKind::YEET_EXPR;
/// A string with embedded expressions: a template literal, an f-string.
pub const TEMPLATE: SyntaxKind = SyntaxKind::FORMAT_ARGS_EXPR;
/// A JSX element.
pub const ELEMENT: SyntaxKind = SyntaxKind::MACRO_EXPR;
/// The text between the tags of a JSX element: a token.
pub const JSX_TEXT: SyntaxKind = SyntaxKind::FRONTMATTER;
/// An expression that has no kind of its own (a comprehension, a slice).
pub const OTHER_EXPR: SyntaxKind = SyntaxKind::OFFSET_OF_EXPR;
/// A type that has no kind of its own (a union, a conditional type).
pub const OTHER_TYPE: SyntaxKind = SyntaxKind::PATTERN_TYPE;

impl Lang {
    /// Each language. In a family, a language is before the ones whose code it also reads.
    pub const ALL: &'static [Lang] = &[
        Lang::Rust,
        Lang::Tsx,
        Lang::TypeScript,
        Lang::JavaScript,
        Lang::Python,
        Lang::Go,
        Lang::Java,
        Lang::Cpp,
        Lang::C,
    ];

    /// The language of a file by the extension of its path; `None` for a file with no syntax
    /// tree.
    #[must_use]
    pub fn of_path(path: &str) -> Option<Lang> {
        let mut all = Lang::ALL.iter().copied();
        let Some(end) = std::path::Path::new(path).extension() else {
            return all.find(|lang| language!(*lang, L => L::has_folder_of(path)));
        };
        let end = end.to_str()?.to_ascii_lowercase();
        all.find(|lang| lang.extensions().contains(&end.as_str()))
    }

    /// The extensions of the files of the language.
    #[must_use]
    pub fn extensions(self) -> &'static [&'static str] {
        language!(self, L => L::EXTENSIONS)
    }

    /// The name of the language in a message.
    #[must_use]
    pub fn name(self) -> &'static str {
        language!(self, L => L::NAME)
    }

    /// True for a language whose tree is made from the tree of a grammar. The tree of Rust comes
    /// from its own parser, and its nodes have only the meaning of Rust.
    #[must_use]
    pub fn is_lowered(self) -> bool {
        self.grammar().is_some()
    }

    /// True when one pattern can fit the code of both languages: they have one syntax.
    #[must_use]
    pub fn is_family(self, other: Lang) -> bool {
        let syntax = |lang: Lang| language!(lang, L => TypeId::of::<<L as Language>::Syntax>());
        syntax(self) == syntax(other)
    }

    #[must_use]
    pub fn layout(self) -> Layout {
        language!(self, L => <L as Language>::Syntax::LAYOUT)
    }

    #[must_use]
    pub fn comments(self) -> Comments {
        language!(self, L => <L as Language>::Syntax::COMMENTS)
    }

    #[must_use]
    pub fn words(self) -> Words {
        language!(self, L => <L as Language>::Syntax::WORDS)
    }

    #[must_use]
    pub fn flow(self) -> Flow {
        language!(self, L => <L as Language>::Syntax::FLOW)
    }

    /// What the text view of the review page shows for the code.
    #[must_use]
    pub fn reading(self) -> Reading {
        language!(self, L => <L as Language>::Syntax::READING)
    }

    /// True for a text that starts with a comment of the language.
    #[must_use]
    pub fn is_comment(self, text: &str) -> bool {
        let comments = self.comments();
        text.starts_with(comments.line) || (comments.block && text.starts_with("/*"))
    }

    /// True for a line directly above an item that belongs to the item: a comment, or a line such as an
    /// attribute.
    #[must_use]
    pub fn is_above_item(self, line: &str) -> bool {
        let line = line.trim_start();
        let Comments { stars, above, .. } = self.comments();
        self.is_comment(line) || (stars && line.starts_with('*')) || above.iter().any(|sign| line.starts_with(sign))
    }

    /// True for a text that starts with a doc comment of the language: `///` (not `////`), `//!`,
    /// `/** … */` and `/*! … */` in Rust and C, and `/** … */` in JavaScript and Java. A Python doc
    /// is a string, and a Go doc has no form of its own: its place in the tree tells it.
    #[must_use]
    pub fn is_doc(self, text: &str) -> bool {
        let block = text.starts_with("/**") && !text.starts_with("/***") && !text.starts_with("/**/");
        let line = text.starts_with("///") && !text.starts_with("////");
        let any = line || block || text.starts_with("//!") || text.starts_with("/*!");
        match self.comments().docs {
            Docs::Lines => any,
            Docs::Doxygen => any && text.as_bytes().get(3) != Some(&b'<'),
            Docs::Block => block,
            Docs::Text | Docs::Plain => false,
        }
    }

    /// The path of the module that an import in `file` names. A module of the repository is a path
    /// from its root, with an empty first part.
    #[must_use]
    pub fn module(self, file: &str, name: &str) -> Vec<String> {
        language!(self, L => <L as Language>::Syntax::module(file, name))
    }

    /// The part of the text of a string in an import that is the name of a package. `None`: the
    /// import of this language has its names beside the string.
    #[must_use]
    pub fn import_name(self, text: &str) -> Option<std::ops::Range<usize>> {
        language!(self, L => <L as Language>::Syntax::import_name(text))
    }

    /// The names of the type of a function that stands outside its type, outermost first: `n` and
    /// `A` for `void n::A::f() {}` of C++, and `A` for `func (a *A) f()` of Go. Empty for each other
    /// function.
    #[must_use]
    pub fn owner(self, function: &crate::rs::SyntaxNode) -> Vec<String> {
        language!(self, L => <L as Language>::Syntax::owner(function))
    }

    /// True for a kind of list that takes no `,` after its last element, as the arguments of a call
    /// in Java and in C.
    #[must_use]
    pub fn is_strict_list(self, kind: crate::rs::SyntaxKind) -> bool {
        language!(self, L => <L as Language>::Syntax::STRICT_LISTS).contains(&kind)
    }

    /// True when two functions of one type can have one name and different parameters.
    #[must_use]
    pub fn has_overloads(self) -> bool {
        language!(self, L => <L as Language>::Syntax::OVERLOADS)
    }

    /// True when a variable has its type after its name, and its definition reads the same with no type.
    #[must_use]
    pub fn has_type_after_name(self) -> bool {
        language!(self, L => <L as Language>::Syntax::TYPE_AFTER_NAME)
    }

    /// True for a method that runs the function in its arguments one time for each item.
    #[must_use]
    pub fn runs_for_each_item(self, method: Method<'_>) -> bool {
        language!(self, L => <L as Language>::Syntax::runs_for_each_item(method))
    }

    /// The name of the sign when it turns a check of the language off, such as `unsafe`.
    #[must_use]
    pub fn unchecked(self, sign: Sign<'_>) -> Option<&'static str> {
        language!(self, L => <L as Language>::Syntax::unchecked(sign))
    }

    /// The name of the condition when an element of this kind with these first tokens selects code for some
    /// builds.
    #[must_use]
    pub fn condition(self, kind: SyntaxKind, first: &[&str]) -> Option<&'static str> {
        language!(self, L => <L as Language>::Syntax::condition(kind, first))
    }

    /// The parts of the path from which a relative module starts: `up` directories above the
    /// directory of `file`, after an empty first part.
    fn directory(file: &str, up: usize) -> impl Iterator<Item = String> {
        let parts: Vec<String> = file.split('/').map(str::to_string).collect();
        let len = parts.len().saturating_sub(1 + up);
        std::iter::once(String::new()).chain(parts.into_iter().take(len))
    }

    /// True for the text of a file that a tool wrote for a machine, as a bundle of JavaScript.
    #[must_use]
    pub fn is_minified(self, text: &str) -> bool {
        language!(self, L => <L as Language>::Syntax::is_minified(text))
    }

    /// The tree of a marked text (see [`marks::mark`]); a text whose layout has no meaning has no
    /// marks.
    #[must_use]
    pub fn parse(self, text: &str) -> Parsed {
        language!(self, L => <L as Language>::Syntax::parse(self, text))
    }

    /// The name of the kind of a part of a tree, for a reader. A kind that has a different use in
    /// this language has the name of that use.
    #[must_use]
    pub fn kind_name(self, part: &SyntaxElement) -> String {
        let interface = || {
            let mut tokens = part
                .as_node()
                .into_iter()
                .flat_map(SyntaxNode::children_with_tokens)
                .filter_map(SyntaxElement::into_token);
            tokens.any(|token| token.text() == "interface")
        };
        let kind = part.kind();
        let used = [
            (TRY_STMT, "TRY"),
            (THROW, "THROW"),
            (TEMPLATE, "TEMPLATE"),
            (ELEMENT, "ELEMENT"),
            (JSX_TEXT, "JSX_TEXT"),
            (OTHER_EXPR, "OTHER_EXPR"),
            (OTHER_TYPE, "OTHER_TYPE"),
        ];
        match used.iter().find(|(other, _)| self.is_lowered() && *other == kind) {
            Some((_, name)) => (*name).to_string(),
            None if self.is_lowered() && kind == SyntaxKind::TRAIT => if interface() { "INTERFACE" } else { "CLASS" }.to_string(),
            None => format!("{kind:?}"),
        }
    }

    fn grammar(self) -> Option<tree_sitter::Language> {
        language!(self, L => L::grammar())
    }

    fn has_regex(self) -> bool {
        language!(self, L => <L as Language>::Syntax::REGEX)
    }

    /// The end of the string that starts at the place of a scan, if one does.
    fn string(self, scan: &scan::Scan<'_>) -> Option<usize> {
        language!(self, L => <L as Language>::Syntax::string(scan))
    }

    /// The values that a string literal can hold, if any.
    fn template(self, literal: &str) -> Option<Template> {
        language!(self, L => <L as Language>::Syntax::TEMPLATE.filter(|_| <L as Language>::Syntax::is_template(literal)))
    }

    /// The tree of the grammar for a text with no marks.
    pub(crate) fn tree(self, text: &str) -> tree_sitter::Tree {
        let mut parser = tree_sitter::Parser::new();
        let grammar = self.grammar().expect("only a lowered language has a tree of a grammar");
        // The versions of the grammars and of the library are pinned together.
        parser.set_language(&grammar).expect("the pinned grammar fits the pinned library");
        parser.parse(text, None).expect("a parse with a language and no time limit gives a tree")
    }
}

#[cfg(test)]
mod tests;
