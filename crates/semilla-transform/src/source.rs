//! A parsed source text: its tokens, its syntax tree, and the token range of each node.

use semilla_syntax::lang::{Lang, part};
use semilla_syntax::rs::{AstNode, Edition, SyntaxKind, SyntaxNode, SyntaxToken, TextSize, ast};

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
    pub(crate) lang: Lang,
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
    /// The nodes of the macro inputs (see `Source::macro_nodes`).
    macro_nodes: std::cell::OnceCell<MacroNodes>,
}

/// The nodes of the macro inputs: for each token index, the end index and the kind of each
/// node that starts there, the token range of the innermost element that parses and holds the
/// token, and the nodes (by number) with a child that starts or ends there.
#[derive(Debug, Default)]
struct MacroNodes {
    starts: Vec<Vec<(usize, SyntaxKind)>>,
    element: Vec<Option<(usize, usize)>>,
    child_starts: Vec<Vec<usize>>,
    child_ends: std::collections::HashSet<(usize, usize)>,
}

/// One element of a macro input that parses: its token range and its nodes.
struct Parsed {
    range: (usize, usize),
    nodes: Vec<ParsedNode>,
}

/// One node of the parse of an element of a macro input: its token range, its kind, and the
/// token ranges of its children.
type ParsedNode = (usize, usize, SyntaxKind, Vec<(usize, usize)>);

/// The key of a parsed source: its text and its language.
type Memo = (String, Lang);

thread_local! {
    /// The parsed sources of the large texts of one check, by text and language: the check parses one
    /// large file many times (each round of the composition, the compare, the map).
    static PARSED: std::cell::RefCell<std::collections::HashMap<Memo, Source>> = std::cell::RefCell::new(std::collections::HashMap::new());
}

impl Source {
    /// A text of this size or more is kept in the memo of the parsed sources.
    const MEMO_SIZE: usize = 32 * 1024;
    /// The memo holds at most this many sources: when it is full, it starts again empty.
    const MEMO_COUNT: usize = 256;

    /// The source of a text of a language. A parse depends only on the text and the language, so
    /// a large text that the check parsed before gives a copy of that source.
    pub(crate) fn parse(text: &str, lang: Lang) -> Source {
        if text.len() < Source::MEMO_SIZE {
            return Source::parse_text(text, lang);
        }
        PARSED.with(|memo| {
            let key = (text.to_string(), lang);
            if let Some(src) = memo.borrow().get(&key) {
                return src.clone();
            }
            let src = Source::parse_text(text, lang);
            let mut memo = memo.borrow_mut();
            if memo.len() >= Source::MEMO_COUNT {
                memo.clear();
            }
            memo.insert(key, src.clone());
            src
        })
    }

    /// The source of a part of a file: the code of a pattern with its holes, or a run of code.
    /// The parser of Rust reads a part as it is. The other languages have a grammar for whole
    /// files, so [`part::parse`] finds the place that the part fits.
    pub(crate) fn part(text: &str, lang: Lang) -> Source {
        if lang.is_lowered() {
            Source::of(text, lang, part::parse(lang, text))
        } else {
            Source::parse(text, lang)
        }
    }

    fn parse_text(text: &str, lang: Lang) -> Source {
        Source::of(text, lang, lang.parse(text))
    }

    fn of(text: &str, lang: Lang, parsed: semilla_syntax::lang::Parsed) -> Source {
        let root = parsed.root;
        let tokens = Tokens::lex(text, lang, &root);
        let offsets = parsed.errors.iter().map(|(at, _)| *at).collect();
        let errors = parsed.errors.into_iter().map(|(at, message)| (tokens.line(at), message)).collect();
        let mut nodes = vec![Vec::new(); tokens.toks.len() + 1];
        root.descendants()
            .filter_map(|node| Source::node_range(&tokens, &node))
            .for_each(|(lo, hi, kind)| nodes[lo].push((hi, kind)));
        let (end_commas, _) = Source::end_commas(&root, &tokens);
        Source {
            lang,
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

    /// True for a token in a type.
    pub(crate) fn is_in_type(&self, i: usize) -> bool {
        let start = TextSize::new(Source::size(self.tokens.toks[i].start));
        let token = self.root.token_at_offset(start).right_biased();
        token.is_some_and(|token| token.parent_ancestors().any(|node| ast::Type::can_cast(node.kind())))
    }

    /// True for a token that the compare does not count at the end of a list: a `,`, and in a
    /// language with an optional statement end also the `;`.
    pub(crate) fn is_separator(&self, i: usize) -> bool {
        let text = self.tokens.toks[i].text.as_str();
        text == "," || (text == ";" && self.lang.is_lowered())
    }

    /// The end of a run of statements that stops at token `hi`, before a `;` that the language can
    /// leave out: the end after that `;`. Each other run keeps its end.
    pub(crate) fn optional_end(&self, hi: usize) -> usize {
        let optional = self.lang.is_lowered() && self.tokens.toks.get(hi).is_some_and(|tok| tok.text == ";");
        hi + usize::from(optional)
    }

    /// The index of each `,` at the end of a list: before a close bracket or the `|` that ends the
    /// parameters of a closure, or as the last part of a `where` clause; and the `,` of a match arm
    /// whose body is a block (`_ => { … },`), which Rust does not need, as a `}` ends the arm. In a
    /// language with an optional statement end, also each `;` before a `}` or the end of the file.
    /// A `,` counts in a macro input (a token tree) and in a tuple of one element, where it can
    /// change the meaning. One walk of the tree finds each one, and a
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
            // A Python index with a `,` is a tuple (`x[1,]`).
            let kinds = [
                SyntaxKind::TUPLE_EXPR,
                SyntaxKind::TUPLE_TYPE,
                SyntaxKind::TUPLE_PAT,
                SyntaxKind::INDEX_EXPR,
            ];
            let tuple = || kinds.contains(&parent.kind()) && one();
            // A `,` with no element before it makes an empty element of a JavaScript array.
            let hole = || {
                let before = token
                    .siblings_with_tokens(semilla_syntax::rs::Direction::Prev)
                    .skip(1)
                    .inspect(|_| step());
                let last = before.map(|e| e.kind()).find(|kind| !kind.is_trivia());
                matches!(parent.kind(), SyntaxKind::ARRAY_EXPR | SyntaxKind::SLICE_PAT)
                    && matches!(last, Some(SyntaxKind::COMMA | SyntaxKind::L_BRACK))
            };
            let block_arm = || {
                <semilla_syntax::rs::ast::MatchArm as semilla_syntax::rs::AstNode>::cast(parent.clone())
                    .and_then(|arm| arm.expr())
                    .is_some_and(|expr| expr.is_block_like())
            };
            (at_end && parent.kind() != SyntaxKind::TOKEN_TREE && !tuple() && !hole()) || block_arm()
        };
        // The statement end before the end of a block, or of the file, is layout too, except in
        // Rust: there it changes the value of the block.
        let last = |i: &usize| tokens.toks[*i].text == ";" && tokens.toks.get(i + 1).is_none_or(|next| next.text == "}");
        let ends = (0..tokens.toks.len()).filter(|_| tokens.lang.is_lowered()).filter(last);
        let commas = root
            .descendants_with_tokens()
            .inspect(|_| step())
            .filter_map(semilla_syntax::rs::NodeOrToken::into_token)
            .filter(|token| token.kind() == SyntaxKind::COMMA)
            .map(|token| (tokens.index_at(token.text_range().start().into()), token))
            .filter(|(i, token)| end_comma(token, tokens.toks.get(i + 1).map_or("", |next| next.text.as_str())))
            .map(|(i, _)| i)
            .chain(ends)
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
        // In a macro input, the tree of the file has only token trees: a `(` there starts a
        // token tree and maybe a node of the parse of the element (`(a) + b`).
        let inputs = self
            .nodes_at(at)
            .iter()
            .all(|(_, kind)| *kind == SyntaxKind::TOKEN_TREE)
            .then(|| self.macro_nodes().starts.get(at))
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
    /// The input of a macro call in that parse is a macro input too (`vec![f(&x)]` inside
    /// `assert!(…)`).
    fn macro_nodes(&self) -> &MacroNodes {
        self.derived.macro_nodes.get_or_init(|| {
            let count = self.tokens.toks.len() + 1;
            let mut table = MacroNodes {
                starts: vec![Vec::new(); count],
                element: vec![None; count],
                child_starts: vec![Vec::new(); count],
                child_ends: std::collections::HashSet::new(),
            };
            // An outer element comes before the elements of its inner macro inputs, so the
            // innermost element of a token is the last one that holds it.
            let parsed: Vec<Parsed> = Source::inputs(&self.root, 0)
                .into_iter()
                .flat_map(|(start, end)| self.parsed(start, end))
                .collect();
            parsed
                .iter()
                .flat_map(|one| (one.range.0..one.range.1).map(move |at| (at, one.range)))
                .for_each(|(at, range)| table.element[at] = Some(range));
            let nodes: Vec<_> = parsed.iter().flat_map(|one| &one.nodes).collect();
            for (lo, hi, kind, _) in &nodes {
                table.starts[*lo].push((*hi, *kind));
            }
            let children = nodes
                .iter()
                .enumerate()
                .flat_map(|(id, (_, _, _, children))| children.iter().map(move |child| (id, *child)));
            children.for_each(|(id, (lo, hi))| {
                table.child_starts[lo].push(id);
                table.child_ends.insert((id, hi));
            });
            table
        })
    }

    /// For a token range inside one element of a macro input that parses: true if it is a
    /// node of that parse, the whole element, or a run of whole children of one node, as a
    /// site outside a macro input. `None` for a range outside such an element: a macro input
    /// that does not parse is a run of token trees.
    pub(crate) fn macro_node(&self, lo: usize, hi: usize) -> Option<bool> {
        let table = self.macro_nodes();
        let (start, end) = table
            .element
            .get(lo)
            .copied()
            .flatten()
            .filter(|(start, end)| *start <= lo && hi <= *end)?;
        let exact = table.starts[lo].iter().any(|(node_end, _)| *node_end == hi);
        let run = || table.child_starts[lo].iter().any(|id| table.child_ends.contains(&(*id, hi)));
        Some(exact || (start, end) == (lo, hi) || run())
    }

    /// The byte range of each element of each macro input in a tree whose text starts at byte
    /// `offset` of this text.
    fn inputs(root: &SyntaxNode, offset: usize) -> Vec<(usize, usize)> {
        root.descendants()
            .filter(|node| node.kind() == SyntaxKind::TOKEN_TREE && node.parent().is_some_and(|parent| parent.kind() == SyntaxKind::MACRO_CALL))
            .flat_map(|tree| Source::input_elements(&tree))
            .map(|(start, end)| (start + offset, end + offset))
            .collect()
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

    /// The parse of the text `start..end` as the body of a block, with its nodes as token
    /// ranges of this text, and then the parse of each element of each macro input in it;
    /// none when the parse has an error.
    fn parsed(&self, start: usize, end: usize) -> Vec<Parsed> {
        const HEAD: &str = "const _: () = {";
        let text = format!("{HEAD}{}\n}};", &self.tokens.text[start..end]);
        let parse = ast::SourceFile::parse(&text, Edition::Edition2021);
        if !parse.errors().is_empty() {
            return Vec::new();
        }
        let root = parse.syntax_node();
        let inside_range = |(lo, hi): (usize, usize)| {
            (lo >= HEAD.len() && hi <= HEAD.len() + end - start && hi > lo).then(|| (lo - HEAD.len() + start, hi - HEAD.len() + start))
        };
        let inside = |node: &SyntaxNode| {
            let range = node.text_range();
            inside_range((usize::from(range.start()), usize::from(range.end())))
        };
        let tokens = |(lo, hi): (usize, usize)| Some(self.tokens.range_of(lo, hi)).filter(|(lo, hi)| hi > lo);
        let children = |node: &SyntaxNode| -> Vec<(usize, usize)> {
            node.children_with_tokens()
                .filter(|child| !child.kind().is_trivia())
                .filter_map(|child| {
                    let range = child.text_range();
                    inside_range((usize::from(range.start()), usize::from(range.end()))).and_then(tokens)
                })
                .collect()
        };
        let own = Parsed {
            range: self.tokens.range_of(start, end),
            nodes: root
                .descendants()
                .filter_map(|node| {
                    let (lo, hi) = inside(&node).and_then(tokens)?;
                    Some((lo, hi, node.kind(), children(&node)))
                })
                .collect(),
        };
        let nested = Source::inputs(&root, start)
            .into_iter()
            .flat_map(|(lo, hi)| self.parsed(lo - HEAD.len(), hi - HEAD.len()));
        std::iter::once(own).chain(nested).collect()
    }

    /// True if token `at` (or the end of the text) lies in a macro input, a token tree.
    pub(crate) fn in_macro_input(&self, at: usize) -> bool {
        let offset = self.tokens.toks.get(at).or(self.tokens.toks.last()).map_or(0, |tok| tok.start);
        self.root
            .token_at_offset(TextSize::new(Source::size(offset)))
            .right_biased()
            .and_then(|token| token.parent())
            .is_some_and(|parent| parent.kind() == SyntaxKind::TOKEN_TREE)
    }

    /// The end index and the kind of each node that starts at token `at`.
    pub(crate) fn nodes_at(&self, at: usize) -> &[(usize, SyntaxKind)] {
        self.nodes.get(at).map_or(&[], Vec::as_slice)
    }

    /// The syntax token of each token of a range. This is one walk over the tree: a search from the
    /// root for each token reads all the siblings on its path, and a list of a generated script has
    /// thousands of them.
    pub(crate) fn syntax_tokens(&self, (lo, hi): (usize, usize)) -> impl Iterator<Item = (usize, SyntaxToken)> + '_ {
        let start = |i: usize| TextSize::new(Source::size(self.tokens.toks[i].start));
        let first = (lo < hi).then(|| self.root.token_at_offset(start(lo)).right_biased());
        (lo..hi).scan(first.flatten(), move |here, i| {
            *here = std::iter::successors(here.take(), SyntaxToken::next_token).find(|token| start(i) < token.text_range().end());
            Some((i, here.clone()?))
        })
    }

    /// A byte offset as a text size. A text of this tool is never 4 GiB or more.
    pub(crate) fn size(offset: usize) -> u32 {
        u32::try_from(offset).unwrap_or(u32::MAX)
    }
}
