//! The kind of a name token for `rename`, from the syntax alone.
//!
//! The tool has no name resolution. It knows only where a token stands:
//! - the name of a definition (`fn x`, `mod x`, `let x`) has the kind of the definition;
//! - a path segment before `::` (not `::<`) names a module or a type;
//! - a token after `.` names a field or a method: `rename fn x` renames it only when the
//!   scope defines `fn x` in an impl or a trait;
//! - a token before `!` names a macro;
//! - a segment of a `use` tree at its end can name each kind;
//! - each other token names a value or a type.
//!
//! `rename KIND x => y` renames each token `x` whose place can name that kind. A plain
//! `rename x => y` renames each token `x`; when the scope has the name both as a value
//! (`fn`, `const`, `static`, `let`) and as a module or a type path, the statement has a note
//! that names the two places and the form with a kind.

use semilla_syntax::rs::{SyntaxKind, TextSize};

use crate::source::Source;

/// Where a name token stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum NameUse {
    /// The name of a definition of this kind (`fn`, `mod`, `let`, `field`, …).
    Def(&'static str),
    /// A path segment before `::`.
    PathHead,
    /// A token after `.`.
    Member,
    /// A token before `!`.
    Macro,
    /// The last segment of a `use` tree.
    Import,
    /// Each other place.
    Plain,
}

impl NameUse {
    /// The kinds of a value: a plain `rename` of a name that is also a path gets a note.
    const VALUES: [&'static str; 5] = ["fn", "method", "const", "static", "let"];
    /// The kinds that a path segment before `::` can name.
    const PATHS: [&'static str; 6] = ["mod", "struct", "enum", "union", "trait", "type"];

    /// True if a token in this place can name a definition of `kind`. `method` is true when
    /// the scope defines a `fn` of the name in an impl or a trait.
    pub(crate) fn fits(&self, kind: &str, method: bool) -> bool {
        match self {
            NameUse::Def("method") => kind == "fn",
            NameUse::Def(def) => *def == kind,
            NameUse::PathHead => NameUse::PATHS.contains(&kind),
            NameUse::Member => kind == "fn" && method,
            NameUse::Macro => kind == "macro",
            NameUse::Import => true,
            NameUse::Plain => kind != "mod" && kind != "macro",
        }
    }

    /// The class of this place for the check of a plain rename: a value, a path, or none.
    pub(crate) fn class(&self) -> Option<&'static str> {
        match self {
            NameUse::Def(def) if NameUse::VALUES.contains(def) => Some("a value"),
            NameUse::Def(def) if NameUse::PATHS.contains(def) => Some("a module or a type"),
            NameUse::PathHead => Some("a module or a type"),
            _ => None,
        }
    }
}

impl Source {
    /// The place of name token `i`.
    pub(crate) fn name_use(&self, i: usize) -> NameUse {
        let toks = &self.tokens.toks;
        let text = |k: usize| toks.get(k).map_or("", |tok| tok.text.as_str());
        let token = self.root.token_at_offset(TextSize::new(Source::size(toks[i].start))).right_biased();
        let parent = token.as_ref().and_then(semilla_syntax::rs::SyntaxToken::parent);
        let grand = parent.as_ref().and_then(semilla_syntax::rs::SyntaxNode::parent);
        if parent.as_ref().is_some_and(|node| node.kind() == SyntaxKind::NAME) {
            return NameUse::Def(grand.map_or("other", |node| NameUse::def_kind(&node)));
        }
        let in_use = grand
            .iter()
            .flat_map(semilla_syntax::rs::SyntaxNode::ancestors)
            .any(|node| node.kind() == SyntaxKind::USE_TREE);
        if text(i + 1) == ":" && text(i + 2) == ":" && text(i + 3) != "<" {
            NameUse::PathHead
        } else if i > 0 && text(i - 1) == "." && !self.tokens.cuts(i - 1) {
            NameUse::Member
        } else if text(i + 1) == "!" {
            NameUse::Macro
        } else if in_use {
            NameUse::Import
        } else {
            NameUse::Plain
        }
    }
}

impl NameUse {
    fn def_kind(node: &semilla_syntax::rs::SyntaxNode) -> &'static str {
        let in_impl = node.parent().is_some_and(|list| list.kind() == SyntaxKind::ASSOC_ITEM_LIST);
        match node.kind() {
            SyntaxKind::FN if in_impl => "method",
            SyntaxKind::FN => "fn",
            SyntaxKind::STRUCT => "struct",
            SyntaxKind::ENUM => "enum",
            SyntaxKind::UNION => "union",
            SyntaxKind::TRAIT => "trait",
            SyntaxKind::MODULE => "mod",
            SyntaxKind::CONST => "const",
            SyntaxKind::STATIC => "static",
            SyntaxKind::TYPE_ALIAS => "type",
            SyntaxKind::MACRO_RULES | SyntaxKind::MACRO_DEF => "macro",
            SyntaxKind::IDENT_PAT => "let",
            _ => "other",
        }
    }
}

/// Which item a name means when the old tree has an item of the name that a `rename` renames,
/// and a statement adds a new item of the name: `in old fn new`, `in new fn new`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pick {
    Any,
    Old,
    New,
}

impl crate::intent::ScopeName {
    /// A scope and a `doc` (the statement `word`) name an item of the old tree by its old
    /// name; its new side is the item of the name that a `rename` gives it. The word `old`
    /// says this when a statement adds a new item of the old name. The word `new` names the
    /// added item: an error, because its text comes from the new tree, so no statement in it
    /// changes it.
    pub(crate) fn picked(&self, word: &str) -> Result<(), String> {
        let (kind, shown) = (&self.kind, self.name.trim());
        match self.pick {
            Pick::New => Err(format!(
                "`{word} new {kind} {shown}` names the item that a statement adds: its text comes from the new tree, so no statement in it changes it; `{word} {kind} {shown}` names the old item"
            )),
            Pick::Old | Pick::Any => Ok(()),
        }
    }
}
