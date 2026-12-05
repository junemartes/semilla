//! The items of a tree as scopes: their kind, their name, and their token range.
//!
//! The name of an impl is its header without `impl`, without the generic parameters, and
//! without the `where` clause: `Display for Gauge<T>`. Two impl names are equal when their
//! tokens are equal; the spaces do not count.

use semilla_syntax::rs::ast::HasGenericParams as _;
use semilla_syntax::rs::{AstNode, SyntaxNode, ast};

use crate::source::Source;

/// A token range of a source, the byte range where `at start` and `at end` insert, and the
/// byte range where a `comment` statement looks.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Scope {
    pub(crate) lo: usize,
    pub(crate) hi: usize,
    pub(crate) start: usize,
    pub(crate) end: usize,
    pub(crate) outer: (usize, usize),
    /// True if the range is one node (an item or a site), so an item with the same range is
    /// the scope itself and not an item inside it.
    pub(crate) owned: bool,
}

/// One place of a scope: a range of an old file and the same range of the new file, if the
/// new tree has it.
#[derive(Clone, Debug)]
pub(crate) struct Place {
    pub(crate) file: String,
    pub(crate) new_file: String,
    pub(crate) old: Scope,
    pub(crate) new: Option<Scope>,
}

/// An item that can be a scope.
#[derive(Clone, Debug)]
pub(crate) struct ItemScope {
    pub(crate) kind: &'static str,
    pub(crate) name: String,
    pub(crate) node: SyntaxNode,
}

impl Scope {
    /// The scope of a whole file.
    pub(crate) fn file(src: &Source) -> Scope {
        let len = src.tokens.text.len();
        Scope {
            lo: 0,
            hi: src.tokens.toks.len(),
            start: 0,
            end: len,
            outer: (0, len),
            owned: false,
        }
    }

    /// The scope of a token range. The places of `at start` and `at end` are inside its
    /// last brace group if the range ends with one, else at the ends of the range.
    pub(crate) fn of_range(src: &Source, lo: usize, hi: usize) -> Scope {
        let tokens = &src.tokens;
        let open = (lo..hi).find(|o| tokens.toks[*o].text == "{" && tokens.tree_end[*o] == hi);
        let outer = tokens.bytes(lo, hi);
        let (start, end) = open.map_or(outer, |o| (tokens.toks[o].end, tokens.toks[hi - 1].start));
        Scope {
            lo,
            hi,
            start,
            end,
            outer,
            owned: true,
        }
    }

    /// The scope of an item: its comments and its doc comments are inside it.
    pub(crate) fn of_item(src: &Source, item: &ItemScope) -> Scope {
        let (lo, hi) = item.range(src);
        let range = item.node.text_range();
        Scope {
            outer: (range.start().into(), range.end().into()),
            ..Scope::of_range(src, lo, hi)
        }
    }

    /// True if a token range lies in this scope and is not the scope itself.
    pub(crate) fn holds(&self, (lo, hi): (usize, usize)) -> bool {
        lo >= self.lo && hi <= self.hi && !(self.owned && (lo, hi) == (self.lo, self.hi))
    }
}

impl ItemScope {
    /// Each item in the tree of a source, with a kind and a name.
    pub(crate) fn all(src: &Source) -> &[ItemScope] {
        src.items()
    }

    /// The kind and the name of an item node, or `None` for a node that is no named item.
    pub(crate) fn of(src: &Source, node: SyntaxNode) -> Option<ItemScope> {
        let named = |kind: &'static str, name: Option<ast::Name>| name.map(|name| (kind, name.text().to_string()));
        let (kind, name) = match ast::Item::cast(node.clone())? {
            ast::Item::Fn(item) => named("fn", ast::HasName::name(&item)),
            ast::Item::Struct(item) => named("struct", ast::HasName::name(&item)),
            ast::Item::Enum(item) => named("enum", ast::HasName::name(&item)),
            ast::Item::Union(item) => named("union", ast::HasName::name(&item)),
            ast::Item::Trait(item) => named("trait", ast::HasName::name(&item)),
            ast::Item::Module(item) => named("mod", ast::HasName::name(&item)),
            ast::Item::Const(item) => named("const", ast::HasName::name(&item)),
            ast::Item::Static(item) => named("static", ast::HasName::name(&item)),
            ast::Item::TypeAlias(item) => named("type", ast::HasName::name(&item)),
            ast::Item::MacroRules(item) => named("macro", ast::HasName::name(&item)),
            ast::Item::Impl(item) => Some(("impl", ItemScope::header(src, &item))),
            _ => None,
        }?;
        Some(ItemScope { kind, name, node })
    }

    /// Each item of a kind in the tree of a source: the local scopes of a local kind, else
    /// each named item of the kind.
    pub(crate) fn all_of(src: &Source, kind: &str) -> Vec<ItemScope> {
        match crate::intent::LOCAL_KINDS.iter().find(|local| **local == kind) {
            Some(local) => ItemScope::locals(src, local),
            None => ItemScope::all(src).iter().filter(|item| item.kind == kind).cloned().collect(),
        }
    }

    /// Each local scope of a kind of [`crate::intent::LOCAL_KINDS`] in the tree of a source. The
    /// name of a `let` and of an arm is the text of its pattern; the name of a statement (a
    /// `let` or an expression statement) is its whole text.
    pub(crate) fn locals(src: &Source, kind: &'static str) -> Vec<ItemScope> {
        let show = |node: &SyntaxNode| {
            let range = node.text_range();
            let (lo, hi) = src.tokens.range_of(range.start().into(), range.end().into());
            src.tokens.show(lo, hi)
        };
        let head = |node: &SyntaxNode| match kind {
            "let" => ast::LetStmt::cast(node.clone())
                .and_then(|stmt| stmt.pat())
                .map(|pat| pat.syntax().clone()),
            "arm" => ast::MatchArm::cast(node.clone())
                .and_then(|arm| arm.pat())
                .map(|pat| pat.syntax().clone()),
            "use" => ast::Use::cast(node.clone())
                .and_then(|item| item.use_tree())
                .map(|tree| tree.syntax().clone()),
            // A `use` item is a statement of this kind also outside a block.
            _ => ast::Stmt::cast(node.clone())
                .filter(|stmt| !matches!(stmt, ast::Stmt::Item(_)))
                .map(|_| node.clone())
                .or_else(|| ast::Use::cast(node.clone()).map(|_| node.clone())),
        };
        src.root
            .descendants()
            .filter_map(|node| {
                let name = show(&head(&node)?);
                Some(ItemScope { kind, name, node })
            })
            .collect()
    }

    /// True if `wanted` (in the form of [`ItemScope::normal_name`]) names this item. A local
    /// scope also takes its first tokens up to a run `$..`, a statement takes its first tokens,
    /// and a `let` takes its pattern with no `mut`.
    pub(crate) fn named(&self, wanted: &str) -> bool {
        let name = ItemScope::normal_name(self.kind, &self.name);
        if !crate::intent::LOCAL_KINDS.contains(&self.kind) {
            return name == wanted;
        }
        if self.kind == "use" || name.starts_with("use ") {
            // The braces of a `use` tree do not count: `a::B` names `use a::{B, C};`, so the
            // scope names one `use` item before and after a leaf goes into a group.
            let flat = |text: &str| text.split(' ').filter(|tok| !matches!(*tok, "{" | "}")).collect::<Vec<_>>().join(" ");
            let (name, wanted) = (flat(&name), flat(wanted));
            return name == wanted || name.starts_with(&format!("{wanted} "));
        }
        let bare = name.strip_prefix("mut ").unwrap_or(&name);
        match wanted.split_once('$') {
            Some((head, _)) => name.starts_with(head) || bare.starts_with(head),
            None if self.kind == "stmt" => name == wanted || name.starts_with(&format!("{wanted} ")),
            None => name == wanted || bare == wanted,
        }
    }

    fn header(src: &Source, item: &ast::Impl) -> String {
        let tokens = &src.tokens;
        let range = |node: Option<SyntaxNode>| node.map(|node| node.text_range());
        let skip: Vec<_> = [
            range(item.generic_param_list().map(|list| list.syntax().clone())),
            range(item.where_clause().map(|clause| clause.syntax().clone())),
        ]
        .into_iter()
        .flatten()
        .map(|range| tokens.range_of(range.start().into(), range.end().into()))
        .collect();
        let start = item.impl_token().map_or(0, |token| tokens.index_at(token.text_range().end().into()));
        let end = item
            .assoc_item_list()
            .map_or(start, |list| tokens.index_at(list.syntax().text_range().start().into()));
        let keep = |i: &usize| !skip.iter().any(|(lo, hi)| (*lo..*hi).contains(i));
        let kept: Vec<usize> = (start..end).filter(keep).collect();
        kept.iter()
            .enumerate()
            .map(|(k, i)| {
                let gap = k > 0 && kept[k - 1] + 1 == *i && tokens.toks[i - 1].end < tokens.toks[*i].start;
                if gap {
                    format!(" {}", tokens.toks[*i].text)
                } else {
                    tokens.toks[*i].text.clone()
                }
            })
            .collect()
    }

    /// The token range of the item.
    pub(crate) fn range(&self, src: &Source) -> (usize, usize) {
        let range = self.node.text_range();
        src.tokens.range_of(range.start().into(), range.end().into())
    }

    /// The text that names this item in an intent file.
    pub(crate) fn label(&self) -> String {
        if self.kind == "impl" {
            format!("in impl {{{}}}", self.name)
        } else if !matches!(self.kind, "let" | "use") && crate::intent::LOCAL_KINDS.contains(&self.kind) || self.name.contains(' ') {
            format!("in {} {{ {} }}", self.kind, self.name)
        } else {
            format!("in {} {}", self.kind, self.name)
        }
    }

    /// The text of a name of the intent file in the form of [`ItemScope::name`]: an impl
    /// header is lexed and joined by one space.
    pub(crate) fn normal_name(kind: &str, name: &str) -> String {
        if kind == "impl" || crate::intent::LOCAL_KINDS.contains(&kind) {
            Source::parse(name).tokens.show_all()
        } else {
            name.trim().to_string()
        }
    }
}
