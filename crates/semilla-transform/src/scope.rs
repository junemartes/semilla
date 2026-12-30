//! The items of a tree as scopes: their kind, their name, and their token range.
//!
//! The name of an impl is its header without `impl`, without the generic parameters, and
//! without the `where` clause: `Display for Gauge<T>`. Two impl names are equal when their
//! tokens are equal; the spaces do not count.

use semilla_syntax::lang::Lang;
use semilla_syntax::rs::ast::HasGenericParams as _;
use semilla_syntax::rs::{AstNode, SyntaxKind, SyntaxNode, ast};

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
    /// The type of a function that stands outside its type (see [`semilla_syntax::lang::Lang::owner`]).
    pub(crate) owner: Vec<String>,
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
        if let Some(name) = ItemScope::function_field(src, &node) {
            return Some(ItemScope {
                kind: "fn",
                name,
                owner: Vec::new(),
                node,
            });
        }
        // The name of a method of JavaScript can be an expression in brackets (`[Symbol.iterator]`).
        let named = |kind: &'static str, name: Option<ast::Name>| name.map(|name| (kind, name.syntax().text().to_string()));
        let (kind, name) = match ast::Item::cast(node.clone())? {
            ast::Item::Fn(item) => named("fn", ast::HasName::name(&item)),
            ast::Item::Struct(item) => named("struct", ast::HasName::name(&item)),
            ast::Item::Enum(item) => named("enum", ast::HasName::name(&item)),
            ast::Item::Union(item) => named("union", ast::HasName::name(&item)),
            ast::Item::Trait(item) => named(ItemScope::class_word(&node), ast::HasName::name(&item)),
            ast::Item::Module(item) => named(ItemScope::module_word(&node), ast::HasName::name(&item)),
            ast::Item::Const(item) => named("const", ast::HasName::name(&item)),
            ast::Item::Static(item) => named(if src.lang.is_lowered() { "var" } else { "static" }, ast::HasName::name(&item)),
            ast::Item::TypeAlias(item) => named("type", ast::HasName::name(&item)),
            ast::Item::MacroRules(item) => named("macro", ast::HasName::name(&item)),
            ast::Item::Impl(item) => Some(("impl", ItemScope::header(src, &item))),
            _ => None,
        }?;
        let owner = if kind == "fn" { src.lang.owner(&node) } else { Vec::new() };
        Some(ItemScope { kind, name, owner, node })
    }

    /// The name of a property of an object literal whose value is a function
    /// (`append: function () { … }`): the long form of the method `append() { … }`.
    fn function_field(src: &Source, node: &SyntaxNode) -> Option<String> {
        let field = ast::RecordExprField::cast(node.clone()).filter(|_| src.lang.is_lowered())?;
        let is_function = matches!(field.expr(), Some(ast::Expr::ClosureExpr(_)));
        field.name_ref().filter(|_| is_function).map(|name| name.syntax().text().to_string())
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
            "use" if src.lang.is_lowered() => ast::Use::cast(node.clone()).map(|item| item.syntax().clone()),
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
                Some(ItemScope {
                    kind,
                    name,
                    owner: Vec::new(),
                    node,
                })
            })
            .collect()
    }

    /// True if `wanted` (in the form of [`ItemScope::normal_name`]) names this item. A local
    /// scope also takes its first tokens up to a run `$..`, a statement takes its first tokens,
    /// and a `let` takes its pattern with no `mut`.
    pub(crate) fn named(&self, wanted: &str) -> bool {
        let name = self.normal();
        if !crate::intent::LOCAL_KINDS.contains(&self.kind) {
            // `A::f` and `A.f` name a function of the type `A`, and `n::A::f` its full path.
            let path: Vec<&str> = self.owner.iter().map(String::as_str).chain([name.as_str()]).collect();
            let wanted: Vec<&str> = if wanted.contains('[') {
                vec![wanted]
            } else {
                wanted.split("::").flat_map(|part| part.split('.')).collect()
            };
            return path.ends_with(&wanted);
        }
        if self.kind == "use" || name.starts_with("use ") {
            // The braces of a `use` tree do not count: `a::B` names `use a::{B, C};`, so the
            // scope names one `use` item before and after a leaf goes into a group.
            let flat = |text: &str| text.split(' ').filter(|tok| !matches!(*tok, "{" | "}")).collect::<Vec<_>>().join(" ");
            let (name, wanted) = (flat(&name), flat(wanted));
            if self.module().is_some_and(|module| module == wanted.replace(' ', "")) {
                return true;
            }
            return name == wanted || name.starts_with(&format!("{wanted} "));
        }
        let bare = name.strip_prefix("mut ").unwrap_or(&name);
        match wanted.split_once('$') {
            Some((head, _)) => name.starts_with(head) || bare.starts_with(head),
            None if self.kind == "stmt" => name == wanted || name.starts_with(&format!("{wanted} ")),
            None => name == wanted || bare == wanted,
        }
    }

    /// The module that an import of Python or JavaScript names: the text after `from` or
    /// `import`, or the text of the string. `None` for a `use` item of Rust.
    fn module(&self) -> Option<String> {
        if let Some(string) = ItemScope::module_string(&self.node) {
            return Some(string);
        }
        let words = ItemScope::words(&self.node);
        let first = words.iter().position(|token| matches!(token.text(), "from" | "import"))?;
        let path = words[first + 1..]
            .iter()
            .filter(|token| !token.kind().is_trivia())
            .map(semilla_syntax::rs::SyntaxToken::text);
        Some(
            path.take_while(|text| *text == "." || text.chars().all(|c| c.is_alphanumeric() || c == '_'))
                .take_while(|text| *text != "import" && *text != "as")
                .collect(),
        )
    }

    /// The string that names the module of an import: the first one after the `from`. A string
    /// before it is a name (`{ "a b" as c }`), and one after the module is an attribute (`with {
    /// type: "json" }`).
    pub(crate) fn module_string(import: &SyntaxNode) -> Option<String> {
        let words = ItemScope::words(import);
        let from = words.iter().rposition(|token| token.text() == "from").unwrap_or(0);
        let string = words[from..].iter().find(|token| token.kind() == SyntaxKind::STRING)?;
        Some(string.text().trim_matches(['"', '\'']).to_string())
    }

    fn words(node: &SyntaxNode) -> Vec<semilla_syntax::rs::SyntaxToken> {
        let elements = node.descendants_with_tokens();
        elements.filter_map(semilla_syntax::rs::NodeOrToken::into_token).collect()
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

    /// True for an item with a body: a function with a block, or a class with a list of members.
    pub(crate) fn has_body(&self) -> bool {
        let bodies = [SyntaxKind::BLOCK_EXPR, SyntaxKind::ASSOC_ITEM_LIST, SyntaxKind::VARIANT_LIST];
        self.node.children().any(|child| bodies.contains(&child.kind()))
    }

    /// Of the items that a name finds, the only one with a body, because a declaration with no body
    /// (a prototype in a header or in a class, an overload of TypeScript) only announces it. Each
    /// item, when no item or more than one item has a body.
    pub(crate) fn only_defined<'s, T: Clone>(found: Vec<T>, scope: impl Fn(&T) -> Option<(&'s Source, Scope)>) -> Vec<T> {
        let defines = |(src, scope): (&Source, Scope)| {
            let is = |item: &ItemScope| item.range(src) == (scope.lo, scope.hi) && item.has_body();
            src.lang.is_lowered() && ItemScope::all(src).iter().any(is)
        };
        let bodies: Vec<T> = found.iter().filter(|one| scope(one).is_some_and(defines)).cloned().collect();
        if bodies.len() == 1 { bodies } else { found }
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

    /// The name of this item for a compare with [`ItemScope::normal_name`]: the name of a local
    /// scope has that form already.
    pub(crate) fn normal(&self) -> String {
        if crate::intent::LOCAL_KINDS.contains(&self.kind) {
            self.name.clone()
        } else {
            ItemScope::normal_name(self.kind, &self.name, Lang::default())
        }
    }

    /// The text of a name of the intent file in the form of [`ItemScope::name`]: an impl
    /// header and the code of a local scope are lexed and joined by one space.
    pub(crate) fn normal_name(kind: &str, name: &str, lang: Lang) -> String {
        if kind == "impl" || crate::intent::LOCAL_KINDS.contains(&kind) {
            Source::part(name, lang).tokens.show_all()
        } else {
            name.trim().to_string()
        }
    }

    /// The word for a class: each type with a list of members of the other languages has the node
    /// of a Rust trait, and it keeps the word of its language. A record of Java is a class.
    pub(crate) fn class_word(node: &SyntaxNode) -> &'static str {
        let words = node.children_with_tokens().filter_map(semilla_syntax::rs::NodeOrToken::into_token);
        words
            .into_iter()
            .find_map(|word| match word.text() {
                "class" | "record" => Some("class"),
                "interface" => Some("interface"),
                "struct" => Some("struct"),
                "union" => Some("union"),
                _ => None,
            })
            .unwrap_or("trait")
    }

    /// The word for a module: the module of a TypeScript file is a namespace.
    fn module_word(node: &SyntaxNode) -> &'static str {
        let words = node.children_with_tokens().filter_map(semilla_syntax::rs::NodeOrToken::into_token);
        words
            .into_iter()
            .find(|word| matches!(word.text(), "namespace" | "module"))
            .map_or("mod", |_| "namespace")
    }
}
