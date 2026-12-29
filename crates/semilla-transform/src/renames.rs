//! The kind of a name token for `rename`, from the syntax alone.
//!
//! The tool has no name resolution. It knows only where a token stands:
//! - the name of a definition (`fn x`, `mod x`, `let x`) has the kind of the definition;
//! - a path segment before `::` (not `::<`) names a module or a type;
//! - a token after `.` that a `(` or a `::` follows names a method: `rename fn x` renames it
//!   only when the scope defines `fn x` in an impl or a trait; a token after `.` with no call
//!   names a field; a name after the `...` of a spread or of a variadic type is no member;
//! - the name before `:` of a field of a struct expression or a struct pattern names a field;
//!   a shorthand field (`S { x }`) names a field and a value;
//! - a token before `!` names a macro;
//! - a segment of a `use` tree at its end can name each kind;
//! - a name in the module path of an import (`from a.b import c`) names a module;
//! - each other token names a value or a type, except a use of a local binding (below).
//!
//! A local binding is the name of a `let` pattern, a parameter of a function or a closure, a
//! pattern of a match arm, an `if let` or `while let`, or a `for` loop. Its scope is the rest of
//! the block after its `let`, the body of its function or closure, the arm, the branch or the
//! loop body. In its scope, a path of one segment in an expression, a shorthand field
//! (`S { x }`), or a plain token of a macro input with the name of the binding names the
//! binding (the value namespace of Rust), never an item: a scope stops at an item (a nested
//! `fn`, `const`, `impl`, `mod`) because an item does not see the locals around it.
//!
//! `rename KIND x => y` renames each token `x` whose place can name that kind. A plain
//! `rename x => y` renames each token `x`; when the scope has the name both as a value
//! (`fn`, `const`, `static`, `let`) and as a module or a type path, the statement has a note
//! that names the two places and the form with a kind.

use semilla_syntax::lang::{Lang, Scopes};
use semilla_syntax::rs::{SyntaxKind, SyntaxNode, SyntaxToken, TextSize};

use crate::source::Source;

/// Where a name token stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum NameUse {
    /// The name of a definition of this kind (`fn`, `mod`, `let`, `field`, …).
    Def(&'static str),
    /// A path segment before `::`.
    PathHead,
    /// A name in the path of the module that an import takes its names from (`a` and `b` in
    /// `from a.b import c`).
    Module,
    /// A token after `.` that a call follows: a method.
    Member,
    /// A token after `.` with no call, or the name before `:` of a field of a struct
    /// expression or a struct pattern.
    Field,
    /// A shorthand field of a struct expression (`S { x }`): it names a field and the value
    /// `x`; `local` when a local binding names the value.
    Shorthand { local: bool },
    /// A label or a lifetime: it names no item.
    Label,
    /// A token before `!`.
    Macro,
    /// The last segment of a `use` tree.
    Import,
    /// A name after `.` in a language where a method is a value too: a field, or a method.
    Attribute,
    /// A use of a local binding in its scope: it names no item.
    Local,
    /// Each other place.
    Plain,
}

impl NameUse {
    /// The kinds of a value: a plain `rename` of a name that is also a path gets a note.
    const VALUES: [&'static str; 7] = ["fn", "method", "const", "static", "var", "let", "shorthand"];
    /// The kinds that a `use` tree never names: a field, and a local binding.
    const BOUND: [&'static str; 2] = ["field", "local"];
    /// The kinds that a path segment before `::` can name.
    const PATHS: [&'static str; 8] = ["mod", "struct", "enum", "union", "trait", "type", "class", "interface"];

    /// True if a token in this place can name a definition of `kind`. `method` is true when
    /// the scope defines a `fn` of the name in an impl or a trait.
    pub(crate) fn fits(&self, kind: &str, method: bool) -> bool {
        // A namespace has the node of a module, and a variable of a file the node of a `static`.
        let (space, kind) = match kind {
            "namespace" => (true, "mod"),
            "var" => (false, "static"),
            kind => (false, kind),
        };
        match self {
            NameUse::Plain if space => true,
            NameUse::Attribute => (kind == "fn" && method) || (matches!(kind, "field" | "variant") && !method),
            NameUse::Def("method") => kind == "fn",
            NameUse::Def("shorthand") | NameUse::Shorthand { local: true } => kind == "field" || kind == "local",
            NameUse::Def("let") | NameUse::Local => kind == "local",
            NameUse::Def("property") => kind == "const" || kind == "field",
            NameUse::Def(def) => *def == kind,
            NameUse::PathHead => NameUse::PATHS.contains(&kind),
            NameUse::Module => kind == "mod",
            NameUse::Member => kind == "fn" && method,
            NameUse::Field => kind == "field",
            NameUse::Shorthand { local: false } => kind == "field" || NameUse::Plain.fits(kind, method),
            NameUse::Macro => kind == "macro",
            NameUse::Import => !NameUse::BOUND.contains(&kind),
            NameUse::Label => false,
            NameUse::Plain => !["mod", "macro", "field", "local"].contains(&kind),
        }
    }

    /// The text that `rename KIND from => to` writes at a token in this place: a shorthand field
    /// names a field and a value, so a rename of one of them writes the field in full
    /// (`S { to: from }` for a field, `S { from: to }` for the value).
    pub(crate) fn renamed(&self, kind: Option<&str>, from: &str, to: &str) -> String {
        match (self, kind) {
            (NameUse::Shorthand { .. } | NameUse::Def("shorthand"), Some("field")) => format!("{to}: {from}"),
            (NameUse::Shorthand { .. } | NameUse::Def("shorthand"), Some(_)) => format!("{from}: {to}"),
            _ => to.to_string(),
        }
    }

    /// The class of this place for the check of a plain rename: a value, a path, or none.
    pub(crate) fn class(&self) -> Option<&'static str> {
        match self {
            NameUse::Def(def) if NameUse::VALUES.contains(def) => Some("a value"),
            NameUse::Def(def) if NameUse::PATHS.contains(def) => Some("a module or a type"),
            NameUse::PathHead | NameUse::Module => Some("a module or a type"),
            _ => None,
        }
    }
}

impl Source {
    /// The range of the named item whose declaration contains this name token.
    pub(crate) fn named_item_at(&self, i: usize) -> Option<(usize, usize)> {
        let at = TextSize::new(Source::size(self.tokens.toks[i].start));
        let name = self.root.token_at_offset(at).right_biased()?.parent()?;
        if name.kind() != SyntaxKind::NAME {
            return None;
        }
        crate::scope::ItemScope::of(self, name.parent()?).map(|item| item.range(self))
    }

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
        if toks[i].text.starts_with('\'') {
            return NameUse::Label;
        }
        let field = grand.as_ref().and_then(NameUse::record_field);
        let in_use = grand
            .iter()
            .flat_map(semilla_syntax::rs::SyntaxNode::ancestors)
            .any(|node| node.kind() == SyntaxKind::USE_TREE);
        // The names of an import are in its `USE_TREE`s, and the path of their module is not.
        let of_module = grand
            .iter()
            .flat_map(semilla_syntax::rs::SyntaxNode::ancestors)
            .find(|node| !matches!(node.kind(), SyntaxKind::PATH | SyntaxKind::PATH_SEGMENT))
            .is_some_and(|node| node.kind() == SyntaxKind::USE);
        if text(i + 1) == ":" && text(i + 2) == ":" && text(i + 3) != "<" {
            NameUse::PathHead
        } else if of_module {
            NameUse::Module
        } else if self.lang.is_lowered() && i > 0 && text(i - 1) == "." && !self.tokens.cuts(i - 1) {
            NameUse::Attribute
        } else if i > 0 && text(i - 1) == "." && !self.tokens.cuts(i - 1) {
            if text(i + 1) == "(" || text(i + 1) == ":" {
                NameUse::Member
            } else {
                NameUse::Field
            }
        } else if field == Some(true) {
            NameUse::Field
        } else if text(i + 1) == "!" {
            NameUse::Macro
        } else if in_use {
            NameUse::Import
        } else if field == Some(false) {
            NameUse::Shorthand {
                local: token.as_ref().is_some_and(|token| NameUse::local(token, self.lang)),
            }
        } else if token.as_ref().is_some_and(|token| NameUse::local(token, self.lang)) {
            NameUse::Local
        } else {
            NameUse::Plain
        }
    }
}

impl NameUse {
    /// True if `token` stands where a local binding can be named, and a binding of its text
    /// has it in its scope.
    fn local(token: &SyntaxToken, lang: Lang) -> bool {
        let Some(parent) = token.parent() else { return false };
        let grand = parent.parent();
        let place = match parent.kind() {
            SyntaxKind::TOKEN_TREE => true,
            SyntaxKind::NAME_REF => grand.is_some_and(|node| match node.kind() {
                SyntaxKind::RECORD_EXPR_FIELD => !node.children_with_tokens().any(|child| child.kind() == SyntaxKind::COLON),
                SyntaxKind::PATH_SEGMENT => node.parent().is_some_and(|path| {
                    path.children().all(|child| child.kind() != SyntaxKind::PATH)
                        && path.parent().is_some_and(|outer| outer.kind() == SyntaxKind::PATH_EXPR)
                }),
                _ => false,
            }),
            _ => false,
        };
        if lang.is_lowered() {
            return place && NameUse::bound_around(token, lang);
        }
        place && token.parent_ancestors().map_while(|node| NameUse::binds(&node, token)).any(|bound| bound)
    }

    /// True if a function around `token` has a binding of its text whose scope holds the token.
    /// A function of JavaScript and of Python sees the bindings of the functions around it, and
    /// a binding holds in its whole scope, also before its statement.
    fn bound_around(token: &SyntaxToken, lang: Lang) -> bool {
        let function = |node: &SyntaxNode| matches!(node.kind(), SyntaxKind::FN | SyntaxKind::CLOSURE_EXPR);
        let Some(outer) = token.parent_ancestors().filter(function).last() else {
            return false;
        };
        let at = token.text_range().start();
        let named = |node: &SyntaxNode| node.kind() == SyntaxKind::IDENT_PAT && node.children().any(|child| child.text() == token.text());
        let scope = |pat: &SyntaxNode| pat.ancestors().skip(1).find(|node| NameUse::is_scope(node, pat, lang));
        outer
            .descendants()
            .filter(named)
            .filter_map(|pat| scope(&pat))
            .any(|scope| scope.text_range().contains(at))
    }

    /// True if `node`, an ancestor of a binding, is its scope: the function; for `let` and
    /// `const` of JavaScript, also the block, the loop, or the arm; and for the loop variable of
    /// a Python comprehension, the comprehension.
    fn is_scope(node: &SyntaxNode, pat: &SyntaxNode, lang: Lang) -> bool {
        let kind = node.kind();
        if matches!(kind, SyntaxKind::FN | SyntaxKind::CLOSURE_EXPR) {
            return true;
        }
        if let Scopes::Block { hoisted } = lang.flow().scopes {
            let first = |node: &SyntaxNode| node.first_token().is_some_and(|token| hoisted.contains(&token.text()));
            let hoists = pat
                .ancestors()
                .take_while(|at| at != node)
                .any(|at| at.kind() == SyntaxKind::LET_STMT && first(&at));
            return !hoists && matches!(kind, SyntaxKind::STMT_LIST | SyntaxKind::FOR_EXPR | SyntaxKind::MATCH_ARM);
        }
        let holder = pat.ancestors().find(|at| {
            !matches!(
                at.kind(),
                SyntaxKind::IDENT_PAT | SyntaxKind::TUPLE_PAT | SyntaxKind::SLICE_PAT | SyntaxKind::PAREN_PAT
            )
        });
        holder.as_ref() == Some(node)
            && matches!(
                kind,
                SyntaxKind::ARRAY_EXPR | SyntaxKind::RECORD_EXPR | SyntaxKind::PAREN_EXPR | SyntaxKind::ARG_LIST
            )
    }

    /// For an ancestor `node` of `token`: `Some(true)` when it binds the text of the token in
    /// a scope that holds the token, `Some(false)` when it does not, `None` at an item, whose
    /// body does not see the locals around it.
    fn binds(node: &SyntaxNode, token: &SyntaxToken) -> Option<bool> {
        let at = token.text_range().start();
        let holds = |child: &SyntaxNode| child.text_range().contains(at);
        let names = |pat: &SyntaxNode| NameUse::pattern_binds(pat, token.text());
        let children = || node.children();
        match node.kind() {
            SyntaxKind::FN => Some(
                children().any(|child| child.kind() == SyntaxKind::BLOCK_EXPR && holds(&child))
                    && children().any(|child| child.kind() == SyntaxKind::PARAM_LIST && names(&child)),
            )
            .filter(|bound| *bound),
            SyntaxKind::CONST
            | SyntaxKind::STATIC
            | SyntaxKind::IMPL
            | SyntaxKind::TRAIT
            | SyntaxKind::MODULE
            | SyntaxKind::MACRO_RULES
            | SyntaxKind::SOURCE_FILE => None,
            SyntaxKind::CLOSURE_EXPR => Some(children().any(|child| child.kind() == SyntaxKind::PARAM_LIST && !holds(&child) && names(&child))),
            SyntaxKind::STMT_LIST => Some(children().any(|child| {
                child.kind() == SyntaxKind::LET_STMT && child.text_range().end() <= at && child.first_child().is_some_and(|pat| names(&pat))
            })),
            SyntaxKind::MATCH_ARM | SyntaxKind::FOR_EXPR => {
                Some(NameUse::parts(node).next().is_some_and(|pat| !holds(&pat) && names(&pat)) && NameUse::after_head(node, at))
            }
            SyntaxKind::IF_EXPR | SyntaxKind::WHILE_EXPR => {
                let mut parts = NameUse::parts(node);
                let (cond, then) = (parts.next(), parts.next());
                Some(cond.is_some_and(|cond| {
                    cond.descendants().any(|let_expr| {
                        let_expr.kind() == SyntaxKind::LET_EXPR
                            && let_expr.text_range().end() <= at
                            && let_expr.first_child().is_some_and(|pat| names(&pat))
                    }) && (holds(&cond) || then.is_some_and(|then| holds(&then)))
                }))
            }
            _ => Some(false),
        }
    }

    /// For the node above the `NAME_REF` of a name: `Some(true)` when the name is the name
    /// before `:` of a field of a struct expression or a struct pattern, `Some(false)` when it
    /// is a shorthand field of a struct expression (`S { x }`, also as the path `x` of the
    /// field), `None` else.
    fn record_field(node: &SyntaxNode) -> Option<bool> {
        // A keyword argument of Python has a `=`.
        let colon = |field: &SyntaxNode| {
            field
                .children_with_tokens()
                .any(|child| matches!(child.kind(), SyntaxKind::COLON | SyntaxKind::EQ))
        };
        match node.kind() {
            SyntaxKind::RECORD_EXPR_FIELD | SyntaxKind::RECORD_PAT_FIELD => Some(colon(node)),
            SyntaxKind::PATH_SEGMENT => {
                let path = node
                    .parent()
                    .filter(|path| path.children().all(|child| child.kind() != SyntaxKind::PATH))?;
                let field = path.parent().filter(|expr| expr.kind() == SyntaxKind::PATH_EXPR)?.parent()?;
                (field.kind() == SyntaxKind::RECORD_EXPR_FIELD && !colon(&field)).then_some(false)
            }
            _ => None,
        }
    }

    /// The children of an expression after its attributes and its label.
    fn parts(node: &SyntaxNode) -> impl Iterator<Item = SyntaxNode> {
        node.children()
            .filter(|child| child.kind() != SyntaxKind::ATTR && child.kind() != SyntaxKind::LABEL)
    }

    /// True if the token at `at` is in the body of a match arm or a `for` loop, not in its
    /// iterated expression.
    fn after_head(node: &SyntaxNode, at: TextSize) -> bool {
        node.kind() == SyntaxKind::MATCH_ARM || node.last_child().is_some_and(|body| body.text_range().contains(at))
    }

    /// True if pattern `pat` (or a list of parameters) binds `name`.
    fn pattern_binds(pat: &SyntaxNode, name: &str) -> bool {
        pat.descendants()
            .any(|node| node.kind() == SyntaxKind::IDENT_PAT && node.children().any(|child| child.kind() == SyntaxKind::NAME && child.text() == name))
    }
}

impl NameUse {
    fn def_kind(node: &semilla_syntax::rs::SyntaxNode) -> &'static str {
        let in_impl = node.parent().is_some_and(|list| list.kind() == SyntaxKind::ASSOC_ITEM_LIST);
        let is_property = || node.children_with_tokens().any(|part| part.kind() == SyntaxKind::DOT);
        match node.kind() {
            SyntaxKind::FN if in_impl => "method",
            SyntaxKind::FN => "fn",
            SyntaxKind::STRUCT => "struct",
            SyntaxKind::ENUM => "enum",
            SyntaxKind::UNION => "union",
            SyntaxKind::TRAIT => crate::scope::ItemScope::class_word(node),
            SyntaxKind::MODULE => "mod",
            // `exports.run = function () { … }`: each other place has the name of a property.
            SyntaxKind::CONST if is_property() => "property",
            SyntaxKind::CONST => "const",
            SyntaxKind::STATIC => "static",
            SyntaxKind::TYPE_ALIAS => "type",
            SyntaxKind::MACRO_RULES | SyntaxKind::MACRO_DEF => "macro",
            SyntaxKind::IDENT_PAT if node.parent().is_some_and(|field| field.kind() == SyntaxKind::RECORD_PAT_FIELD) => "shorthand",
            SyntaxKind::IDENT_PAT => "let",
            SyntaxKind::RECORD_FIELD => "field",
            SyntaxKind::VARIANT => "variant",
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
