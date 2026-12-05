//! A parsed Rust text: its tokens, its syntax tree, and the token range of each node.

use semilla_syntax::rs::{AstNode, Edition, SyntaxKind, SyntaxNode, SyntaxToken, ast};

use crate::lex::Tokens;

/// The kind that a hole of a pattern asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HoleKind {
    /// Any syntax node, or one token tree.
    Any,
    /// One token tree.
    Tt,
    /// One name.
    Ident,
    Expr,
    Ty,
    Pat,
    Stmt,
    Item,
    Path,
    Block,
    Literal,
    Lifetime,
}

impl HoleKind {
    pub(crate) fn parse(word: &str) -> Option<HoleKind> {
        let kind = match word {
            "tt" => HoleKind::Tt,
            "ident" => HoleKind::Ident,
            "expr" => HoleKind::Expr,
            "ty" => HoleKind::Ty,
            "pat" => HoleKind::Pat,
            "stmt" => HoleKind::Stmt,
            "item" => HoleKind::Item,
            "path" => HoleKind::Path,
            "block" => HoleKind::Block,
            "literal" => HoleKind::Literal,
            "lifetime" => HoleKind::Lifetime,
            _ => return None,
        };
        Some(kind)
    }

    /// True if a node of `kind` fits this hole kind.
    pub(crate) fn fits(self, kind: SyntaxKind) -> bool {
        match self {
            HoleKind::Any => true,
            HoleKind::Tt | HoleKind::Ident => false,
            HoleKind::Expr => ast::Expr::can_cast(kind),
            HoleKind::Ty => ast::Type::can_cast(kind),
            HoleKind::Pat => ast::Pat::can_cast(kind),
            HoleKind::Stmt => ast::Stmt::can_cast(kind),
            HoleKind::Item => ast::Item::can_cast(kind) || ast::AssocItem::can_cast(kind),
            HoleKind::Path => ast::Path::can_cast(kind),
            HoleKind::Block => ast::BlockExpr::can_cast(kind),
            HoleKind::Literal => ast::Literal::can_cast(kind),
            HoleKind::Lifetime => ast::Lifetime::can_cast(kind),
        }
    }
}

/// A parsed text. A text with a parse error still has its tokens and its tree.
#[derive(Clone, Debug)]
pub(crate) struct Source {
    pub(crate) tokens: Tokens,
    pub(crate) root: SyntaxNode,
    /// The parse errors: the line and the message.
    pub(crate) errors: Vec<(usize, String)>,
    /// The byte offset of each parse error.
    pub(crate) offsets: Vec<usize>,
    /// For each token index: the end index and the kind of each node that starts there.
    nodes: Vec<Vec<(usize, SyntaxKind)>>,
    /// The index of each `,` at the end of a list, which the compare does not count.
    pub(crate) end_commas: std::collections::BTreeSet<usize>,
    /// The tables that the check reads from the tree many times, built at the first read.
    /// Each copy of the source shares them: they depend only on the text.
    derived: std::rc::Rc<Derived>,
}

/// The tables of a tree that a check reads many times: the named items in the order of the
/// tree, and the nodes of each token range in the order of the tree (an outer node first).
#[derive(Debug, Default)]
struct Derived {
    items: std::cell::OnceCell<Vec<crate::scope::ItemScope>>,
    by_range: std::cell::OnceCell<std::collections::HashMap<(usize, usize), Vec<SyntaxNode>>>,
    /// For each token index: the end index and the kind of each node of a macro input that
    /// starts there (see `Source::macro_nodes`).
    macro_nodes: std::cell::OnceCell<Vec<Vec<(usize, SyntaxKind)>>>,
}

thread_local! {
    /// The parsed sources of the large texts of one check, by text: the check parses one
    /// large file many times (each round of the composition, the compare, the map).
    static PARSED: std::cell::RefCell<std::collections::HashMap<String, Source>> = std::cell::RefCell::new(std::collections::HashMap::new());
}

impl Source {
    /// A text of this size or more is kept in the memo of the parsed sources.
    const MEMO_SIZE: usize = 32 * 1024;
    /// The memo holds at most this many sources: when it is full, it starts again empty.
    const MEMO_COUNT: usize = 256;

    /// The source of a text. A parse depends only on the text, so a large text that the check
    /// parsed before gives a copy of that source.
    pub(crate) fn parse(text: &str) -> Source {
        if text.len() < Source::MEMO_SIZE {
            return Source::parse_text(text);
        }
        PARSED.with(|memo| {
            if let Some(src) = memo.borrow().get(text) {
                return src.clone();
            }
            let src = Source::parse_text(text);
            let mut memo = memo.borrow_mut();
            if memo.len() >= Source::MEMO_COUNT {
                memo.clear();
            }
            memo.insert(text.to_string(), src.clone());
            src
        })
    }

    fn parse_text(text: &str) -> Source {
        let parse = ast::SourceFile::parse(text, Edition::Edition2021);
        let root = parse.syntax_node();
        let tokens = Tokens::lex(text, &root);
        let errors = parse
            .errors()
            .iter()
            .map(|error| (tokens.line(usize::from(error.range().start())), error.to_string()))
            .collect();
        let offsets = parse.errors().iter().map(|error| usize::from(error.range().start())).collect();
        let mut nodes = vec![Vec::new(); tokens.toks.len() + 1];
        root.descendants()
            .filter_map(|node| Source::node_range(&tokens, &node))
            .for_each(|(lo, hi, kind)| nodes[lo].push((hi, kind)));
        let (end_commas, _) = Source::end_commas(&root, &tokens);
        Source {
            tokens,
            root,
            errors,
            offsets,
            nodes,
            end_commas,
            derived: std::rc::Rc::default(),
        }
    }

    /// Each named item of the tree (see [`crate::scope::ItemScope::of`]), in the order of the
    /// tree.
    pub(crate) fn items(&self) -> &[crate::scope::ItemScope] {
        self.derived.items.get_or_init(|| {
            self.root
                .descendants()
                .filter_map(|node| crate::scope::ItemScope::of(self, node))
                .collect()
        })
    }

    /// The nodes whose token range is `lo..hi`, in the order of the tree: an outer node first.
    pub(crate) fn nodes_of(&self, (lo, hi): (usize, usize)) -> &[SyntaxNode] {
        let table = self.derived.by_range.get_or_init(|| {
            let mut table: std::collections::HashMap<(usize, usize), Vec<SyntaxNode>> = std::collections::HashMap::new();
            for node in self.root.descendants() {
                let range = node.text_range();
                table
                    .entry(self.tokens.range_of(range.start().into(), range.end().into()))
                    .or_default()
                    .push(node);
            }
            table
        });
        table.get(&(lo, hi)).map_or(&[], Vec::as_slice)
    }

    /// The first node of a kind in the order of the tree whose token range is `lo..hi`.
    pub(crate) fn node_of(&self, (lo, hi): (usize, usize), kind: SyntaxKind) -> Option<SyntaxNode> {
        self.nodes_of((lo, hi)).iter().find(|node| node.kind() == kind).cloned()
    }

    /// The index of each `,` at the end of a list: before a close bracket or the `|` that ends the
    /// parameters of a closure, or as the last part
    /// of a `where` clause; and the `,` of a match arm whose body is a block (`_ => { … },`),
    /// which Rust does not need, as a `}` ends the arm. It counts in a macro input (a token tree) and in a tuple of one
    /// element, where it can change the meaning. One walk of the tree finds each one, and a
    /// `,` reads only its next siblings up to the first one that is not a space, so the count
    /// of the elements that it reads (the second value) is linear in the size of the text.
    pub(crate) fn end_commas(root: &SyntaxNode, tokens: &Tokens) -> (std::collections::BTreeSet<usize>, usize) {
        let steps = std::cell::Cell::new(0_usize);
        let step = || steps.set(steps.get() + 1);
        let end_comma = |token: &SyntaxToken, next: &str| {
            let Some(parent) = token.parent() else {
                return false;
            };
            // The `|` after the parameters of a closure closes its list too.
            let closure = || parent.kind() == SyntaxKind::PARAM_LIST && parent.parent().is_some_and(|node| node.kind() == SyntaxKind::CLOSURE_EXPR);
            let close = matches!(next, ")" | "]" | "}" | ">") || (next == "|" && closure());
            let last = || {
                token
                    .siblings_with_tokens(semilla_syntax::rs::Direction::Next)
                    .skip(1)
                    .inspect(|_| step())
                    .find(|e| !e.kind().is_trivia())
                    .is_none()
            };
            let at_end = close || (parent.kind() == SyntaxKind::WHERE_CLAUSE && last());
            // A tuple of one element has one `,`: the walk stops at the second one.
            let one = || {
                parent
                    .children_with_tokens()
                    .inspect(|_| step())
                    .filter(|child| child.kind() == SyntaxKind::COMMA)
                    .nth(1)
                    .is_none()
            };
            let tuple = || matches!(parent.kind(), SyntaxKind::TUPLE_EXPR | SyntaxKind::TUPLE_TYPE | SyntaxKind::TUPLE_PAT) && one();
            let block_arm = || {
                <semilla_syntax::rs::ast::MatchArm as semilla_syntax::rs::AstNode>::cast(parent.clone())
                    .and_then(|arm| arm.expr())
                    .is_some_and(|expr| expr.is_block_like())
            };
            (at_end && parent.kind() != SyntaxKind::TOKEN_TREE && !tuple()) || block_arm()
        };
        let commas = root
            .descendants_with_tokens()
            .inspect(|_| step())
            .filter_map(semilla_syntax::rs::NodeOrToken::into_token)
            .filter(|token| token.kind() == SyntaxKind::COMMA)
            .map(|token| (tokens.index_at(token.text_range().start().into()), token))
            .filter(|(i, token)| end_comma(token, tokens.toks.get(i + 1).map_or("", |next| next.text.as_str())))
            .map(|(i, _)| i)
            .collect();
        (commas, steps.get())
    }

    fn node_range(tokens: &Tokens, node: &SyntaxNode) -> Option<(usize, usize, SyntaxKind)> {
        let range = node.text_range();
        let (lo, hi) = tokens.range_of(range.start().into(), range.end().into());
        (hi > lo).then_some((lo, hi, node.kind()))
    }

    /// The end indices of the runs that can bind a hole of `kind` at token `at`, shortest first.
    pub(crate) fn hole_ends(&self, at: usize, kind: HoleKind, limit: usize) -> Vec<usize> {
        let tree = self.tokens.tree_end.get(at).copied().filter(|end| *end > at && !self.tokens.is_close(at));
        let one = match kind {
            HoleKind::Tt | HoleKind::Any => tree,
            HoleKind::Ident => tree.filter(|_| self.tokens.toks[at].class == crate::lex::Class::Ident),
            _ => None,
        };
        let nodes = self
            .nodes
            .get(at)
            .into_iter()
            .flatten()
            .filter(|(_, node)| kind.fits(*node))
            .map(|(end, _)| *end);
        let inputs = self
            .nodes_at(at)
            .is_empty()
            .then(|| self.macro_nodes().get(at))
            .flatten()
            .into_iter()
            .flatten()
            .filter(|(_, node)| kind.fits(*node))
            .map(|(end, _)| *end);
        let mut ends: Vec<usize> = one.into_iter().chain(nodes).chain(inputs).filter(|end| *end <= limit).collect();
        ends.sort_unstable();
        ends.dedup();
        ends
    }

    /// The nodes of the macro inputs, by the token where each one starts. A macro input is a
    /// token tree, not parsed code: each element of the input of a macro call (a run between
    /// two `,` of its outer tree) that parses as the body of a block with no error gives the
    /// nodes of that parse. So a hole in a macro input binds the nodes that it binds outside
    /// one (`$d` fits `&e()` in `assert!(!m::render(&e(), false))`), with the same precedence.
    fn macro_nodes(&self) -> &[Vec<(usize, SyntaxKind)>] {
        self.derived.macro_nodes.get_or_init(|| {
            let mut nodes = vec![Vec::new(); self.tokens.toks.len() + 1];
            let inputs = self
                .root
                .descendants()
                .filter(|node| node.kind() == SyntaxKind::TOKEN_TREE && node.parent().is_some_and(|parent| parent.kind() == SyntaxKind::MACRO_CALL));
            inputs
                .flat_map(|tree| Source::input_elements(&tree))
                .flat_map(|(start, end)| self.element_nodes(start, end))
                .for_each(|(lo, hi, kind)| nodes[lo].push((hi, kind)));
            nodes
        })
    }

    /// The byte range of each element of a macro input: the runs between the `,` children of
    /// the tree, inside its brackets.
    fn input_elements(tree: &SyntaxNode) -> Vec<(usize, usize)> {
        let children: Vec<_> = tree.children_with_tokens().filter(|child| !child.kind().is_trivia()).collect();
        let inner = children.get(1..children.len().saturating_sub(1)).unwrap_or_default();
        inner
            .split(|child| child.kind() == SyntaxKind::COMMA)
            .filter_map(|run| {
                Some((
                    usize::from(run.first()?.text_range().start()),
                    usize::from(run.last()?.text_range().end()),
                ))
            })
            .collect()
    }

    /// The nodes of the parse of the text `start..end` as the body of a block, as token
    /// ranges of this text; none when the parse has an error.
    fn element_nodes(&self, start: usize, end: usize) -> Vec<(usize, usize, SyntaxKind)> {
        const HEAD: &str = "const _: () = {";
        let text = format!("{HEAD}{}\n}};", &self.tokens.text[start..end]);
        let parse = ast::SourceFile::parse(&text, Edition::Edition2021);
        if !parse.errors().is_empty() {
            return Vec::new();
        }
        let inside = |node: &SyntaxNode| {
            let range = node.text_range();
            let (lo, hi) = (usize::from(range.start()), usize::from(range.end()));
            (lo >= HEAD.len() && hi <= HEAD.len() + end - start && hi > lo).then(|| (lo - HEAD.len() + start, hi - HEAD.len() + start))
        };
        parse
            .syntax_node()
            .descendants()
            .filter_map(|node| inside(&node).map(|(lo, hi)| (self.tokens.range_of(lo, hi), node.kind())))
            .filter(|((lo, hi), _)| hi > lo)
            .map(|((lo, hi), kind)| (lo, hi, kind))
            .collect()
    }

    /// True if token `at` (or the end of the text) lies in a macro input, a token tree.
    pub(crate) fn in_macro_input(&self, at: usize) -> bool {
        let offset = self.tokens.toks.get(at).or(self.tokens.toks.last()).map_or(0, |tok| tok.start);
        self.root
            .token_at_offset(semilla_syntax::rs::TextSize::new(Source::size(offset)))
            .right_biased()
            .and_then(|token| token.parent())
            .is_some_and(|parent| parent.kind() == SyntaxKind::TOKEN_TREE)
    }

    /// The end index and the kind of each node that starts at token `at`.
    pub(crate) fn nodes_at(&self, at: usize) -> &[(usize, SyntaxKind)] {
        self.nodes.get(at).map_or(&[], Vec::as_slice)
    }

    /// A byte offset as a text size. A text of this tool is never 4 GiB or more.
    pub(crate) fn size(offset: usize) -> u32 {
        u32::try_from(offset).unwrap_or(u32::MAX)
    }
}
