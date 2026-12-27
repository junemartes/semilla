//! The languages of the source files, and one lossless tree for each of them.
//!
//! Rust code has the tree of `ra_ap_syntax`. A JavaScript, TypeScript, or Python file is
//! parsed with its tree-sitter grammar, and the parse is lowered into a tree of the same type
//! with the same node kinds: a `def` and a `function` are a `FN`, a `switch` is a `MATCH_EXPR`,
//! a class is a `TRAIT` with an `ASSOC_ITEM_LIST`. So each reader of a tree reads each
//! language. The lowered tree is lossless: its text is the text that it was made from.
//!
//! Layout has a meaning in these languages, and it has none in the tree. So a text of these
//! languages is first marked (see [`marks`]): a mark stands for each statement end and each
//! block edge that only the layout gives.

mod ends;
mod js;
mod jsexpr;
mod jsx;
mod lower;
pub mod marks;
pub mod part;
mod pyexpr;
mod python;
pub mod scan;

use crate::rs::{Edition, SyntaxElement, SyntaxKind, SyntaxNode, ast};

/// The language of a source file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Lang {
    #[default]
    Rust,
    JavaScript,
    TypeScript,
    /// TypeScript with JSX: its grammar reads `<T>x` as an element, not as a cast.
    Tsx,
    Python,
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
    /// The language of a file by the extension of its path; `None` for a file with no syntax
    /// tree.
    #[must_use]
    pub fn of_path(path: &str) -> Option<Lang> {
        let ext = std::path::Path::new(path).extension()?.to_str()?.to_ascii_lowercase();
        match ext.as_str() {
            "rs" => Some(Lang::Rust),
            "js" | "mjs" | "cjs" | "jsx" => Some(Lang::JavaScript),
            "ts" | "mts" | "cts" => Some(Lang::TypeScript),
            "tsx" => Some(Lang::Tsx),
            "py" | "pyi" => Some(Lang::Python),
            _ => None,
        }
    }

    /// The name of the language in a message.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Lang::Rust => "Rust",
            Lang::JavaScript => "JavaScript",
            Lang::TypeScript | Lang::Tsx => "TypeScript",
            Lang::Python => "Python",
        }
    }

    /// True for JavaScript and TypeScript: one family of syntax.
    #[must_use]
    pub fn is_js(self) -> bool {
        matches!(self, Lang::JavaScript | Lang::TypeScript | Lang::Tsx)
    }

    /// True when one pattern can fit the code of both languages.
    #[must_use]
    pub fn is_family(self, other: Lang) -> bool {
        self == other || (self.is_js() && other.is_js())
    }

    /// The start of a comment to the line end.
    #[must_use]
    pub fn line_comment(self) -> &'static str {
        if self == Lang::Python { "#" } else { "//" }
    }

    /// True for a text that starts with a comment of the language.
    #[must_use]
    pub fn is_comment(self, text: &str) -> bool {
        text.starts_with(self.line_comment()) || (self != Lang::Python && text.starts_with("/*"))
    }

    /// True for a text that starts with a doc comment of the language: `///` (not `////`), `//!`,
    /// `/** … */` and `/*! … */` in Rust, and `/** … */` in JavaScript and TypeScript. A Python
    /// doc is a string.
    #[must_use]
    pub fn is_doc(self, text: &str) -> bool {
        let block = text.starts_with("/**") && !text.starts_with("/***") && !text.starts_with("/**/");
        let line = text.starts_with("///") && !text.starts_with("////");
        match self {
            Lang::Rust => line || block || text.starts_with("//!") || text.starts_with("/*!"),
            Lang::JavaScript | Lang::TypeScript | Lang::Tsx => block,
            Lang::Python => false,
        }
    }

    /// The tree of a marked text (see [`marks::mark`]); a Rust text has no marks.
    #[must_use]
    pub fn parse(self, text: &str) -> Parsed {
        match self {
            Lang::Rust => {
                let parse = ast::SourceFile::parse(text, Edition::Edition2021);
                let errors = parse.errors().iter().map(|e| (usize::from(e.range().start()), e.to_string())).collect();
                Parsed {
                    root: parse.syntax_node(),
                    errors,
                }
            }
            Lang::Python => lower::Lower::python_module(text),
            _ => lower::Lower::script(self, text),
        }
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
        match used.iter().find(|(other, _)| self != Lang::Rust && *other == kind) {
            Some((_, name)) => (*name).to_string(),
            None if self != Lang::Rust && kind == SyntaxKind::TRAIT => if interface() { "INTERFACE" } else { "CLASS" }.to_string(),
            None => format!("{kind:?}"),
        }
    }

    fn grammar(self) -> tree_sitter::Language {
        match self {
            Lang::Python => tree_sitter_python::LANGUAGE.into(),
            Lang::TypeScript => tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
            Lang::Tsx => tree_sitter_typescript::LANGUAGE_TSX.into(),
            Lang::JavaScript | Lang::Rust => tree_sitter_javascript::LANGUAGE.into(),
        }
    }

    /// The tree of the grammar for a text with no marks.
    pub(crate) fn tree(self, text: &str) -> tree_sitter::Tree {
        let mut parser = tree_sitter::Parser::new();
        // The versions of the grammars and of the library are pinned together.
        parser.set_language(&self.grammar()).expect("the pinned grammar fits the pinned library");
        parser.parse(text, None).expect("a parse with a language and no time limit gives a tree")
    }
}

#[cfg(test)]
mod tests;
