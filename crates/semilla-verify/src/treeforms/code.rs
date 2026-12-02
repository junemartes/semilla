//! The code of a form with a check on the syntax trees: the tokens of a node or of a text, the
//! pattern of a text with holes, and the parsed items of one version.

use semilla_core::report::Position;
use semilla_syntax::rs::{self, AstNode, NodeOrToken, SyntaxKind, SyntaxNode, ast};
use semilla_syntax::{Item, Workspace};

/// The mark of a hole in the code of a form: it takes a run of tokens that is equal on the two
/// sides (R132-2).
pub(crate) const HOLE: &str = "…";

/// The tokens of a piece of code: the text of each token with no space and no comment, and the
/// display text (one space where the source has space or a comment between two tokens).
pub(crate) struct Tokens {
    /// Each token: its text and its byte range in `display`.
    pub list: Vec<(String, usize, usize)>,
    pub display: String,
    /// The byte range in the source of the first token and the last token.
    pub span: Option<(usize, usize)>,
}

impl Tokens {
    /// The tokens of a node, with no token of the node `skip` (the body of an item).
    pub(crate) fn of_node(node: &SyntaxNode, skip: Option<&SyntaxNode>) -> Tokens {
        let mut out = Tokens {
            list: Vec::new(),
            display: String::new(),
            span: None,
        };
        let mut last: Option<usize> = None;
        node.descendants_with_tokens()
            .filter_map(NodeOrToken::into_token)
            .filter(|token| {
                !token.kind().is_trivia()
                    && !matches!(
                        token.kind(),
                        SyntaxKind::OUTER_DOC_COMMENT | SyntaxKind::INNER_DOC_COMMENT | SyntaxKind::DOC_COMMENT
                    )
            })
            .filter(|token| skip.is_none_or(|body| !body.text_range().contains_range(token.text_range())))
            .for_each(|token| {
                let (start, end) = (usize::from(token.text_range().start()), usize::from(token.text_range().end()));
                if last.is_some_and(|known| known != start) {
                    out.display.push(' ');
                }
                last = Some(end);
                out.span = Some((out.span.map_or(start, |(first, _)| first), end));
                let at = out.display.len();
                out.display.push_str(token.text());
                out.list.push((token.text().to_string(), at, out.display.len()));
            });
        out
    }

    /// The tokens of a text of the agent: the lexer of the parser library on the text.
    pub(crate) fn of_text(text: &str) -> Tokens {
        let file = ast::SourceFile::parse(text, rs::Edition::Edition2021).syntax_node();
        Tokens::of_node(&file, None)
    }

    /// The units of the compare: each name and literal, and each character of punctuation (so
    /// `>>` and `> >` are equal), with no comma before a closing delimiter.
    pub(crate) fn units(&self) -> Vec<String> {
        let split: Vec<String> = self
            .list
            .iter()
            .flat_map(|(text, _, _)| {
                if text.chars().all(|c| c.is_ascii_punctuation()) {
                    text.chars().map(String::from).collect()
                } else {
                    vec![text.clone()]
                }
            })
            .collect();
        split
            .iter()
            .enumerate()
            .filter(|(at, unit)| {
                !(*unit == ","
                    && split
                        .get(at + 1)
                        .is_some_and(|next| next.chars().all(|c| matches!(c, ')' | ']' | '}' | '>'))))
            })
            .map(|(_, unit)| unit.clone())
            .collect()
    }

    /// The display text of the tokens `from..to`.
    pub(crate) fn part(&self, from: usize, to: usize) -> &str {
        match (self.list.get(from), to.checked_sub(1).and_then(|last| self.list.get(last))) {
            (Some(first), Some(last)) if from < to => &self.display[first.1..last.2],
            _ => "",
        }
    }
}

/// The code of a form: the units of its text, with `None` for a hole.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Pattern(Vec<Option<String>>);

impl Pattern {
    pub(crate) fn new(text: &str) -> Pattern {
        Pattern(
            text.split(HOLE)
                .enumerate()
                .flat_map(|(at, piece)| {
                    let hole = (at > 0).then_some(None);
                    hole.into_iter().chain(Tokens::of_text(piece).units().into_iter().map(Some))
                })
                .collect(),
        )
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.0.iter().all(Option::is_none)
    }

    fn holes(&self) -> usize {
        self.0.iter().filter(|unit| unit.is_none()).count()
    }

    /// [R132-2] True when one run of units for each hole makes the old pattern the old units and
    /// the new pattern the new units: hole k takes the same run on the two sides.
    pub(crate) fn pair_fits(old: &Pattern, old_units: &[String], new: &Pattern, new_units: &[String]) -> bool {
        old.holes() == new.holes() && Self::joint(&old.0, old_units, &new.0, new_units)
    }

    fn joint(old: &[Option<String>], old_units: &[String], new: &[Option<String>], new_units: &[String]) -> bool {
        match (old.split_first(), new.split_first()) {
            (None, None) => old_units.is_empty() && new_units.is_empty(),
            (Some((Some(unit), rest)), _) => old_units.first() == Some(unit) && Self::joint(rest, &old_units[1..], new, new_units),
            (_, Some((Some(unit), rest))) => new_units.first() == Some(unit) && Self::joint(old, old_units, rest, &new_units[1..]),
            (Some((None, old_rest)), Some((None, new_rest))) => (0..=old_units.len()).any(|taken| {
                new_units.get(..taken) == Some(&old_units[..taken]) && Self::joint(old_rest, &old_units[taken..], new_rest, &new_units[taken..])
            }),
            _ => false,
        }
    }

    /// The runs of units that the holes take when the pattern fits the units (the first fit
    /// with the shortest holes), or `None`.
    pub(crate) fn bind(&self, units: &[String]) -> Option<Vec<Vec<String>>> {
        Self::fit(&self.0, units)
    }

    fn fit(pattern: &[Option<String>], units: &[String]) -> Option<Vec<Vec<String>>> {
        match pattern.split_first() {
            None => units.is_empty().then(Vec::new),
            Some((Some(unit), rest)) => (units.first() == Some(unit)).then(|| Self::fit(rest, &units[1..])).flatten(),
            Some((None, rest)) => (0..=units.len()).find_map(|taken| {
                let mut found = Self::fit(rest, &units[taken..])?;
                found.insert(0, units[..taken].to_vec());
                Some(found)
            }),
        }
    }
}

/// One version for the check of a form: its tree.
pub(crate) struct Version<'a> {
    pub tree: &'a Workspace,
}

/// An item of a version with its parsed node and the lines of its file.
pub(crate) struct Parsed<'a> {
    pub item: &'a Item,
    pub node: SyntaxNode,
    lines: rs::Lines,
}

impl Parsed<'_> {
    /// The lines of a range of the file of the item.
    pub(crate) fn position(&self, start: usize, end: usize, old: bool) -> Position {
        Position {
            file: self.item.file.clone(),
            old,
            start: self.lines.pos(start).0,
            end: self.lines.pos(end.saturating_sub(1).max(start)).0,
        }
    }

    /// [R132-1] The body of the item: the block of a function, the list of the items of an impl,
    /// a trait, a module, or an extern block, the variants of an enum, the fields of a struct or
    /// a union with named fields, the rules of a macro. Each other item has no body: its head is
    /// the full item (a constant with its value, a type alias, a `use` line).
    pub(crate) fn body(&self) -> Option<SyntaxNode> {
        let kind = match self.node.kind() {
            SyntaxKind::FN => SyntaxKind::BLOCK_EXPR,
            SyntaxKind::IMPL | SyntaxKind::TRAIT => SyntaxKind::ASSOC_ITEM_LIST,
            SyntaxKind::MODULE => SyntaxKind::ITEM_LIST,
            SyntaxKind::EXTERN_BLOCK => SyntaxKind::EXTERN_ITEM_LIST,
            SyntaxKind::ENUM => SyntaxKind::VARIANT_LIST,
            SyntaxKind::STRUCT | SyntaxKind::UNION => SyntaxKind::RECORD_FIELD_LIST,
            SyntaxKind::MACRO_RULES | SyntaxKind::MACRO_DEF => SyntaxKind::TOKEN_TREE,
            _ => return None,
        };
        self.node.children().find(|child| child.kind() == kind)
    }

    /// [R132-6] The lines of the doc comments of the item (`///`, `/** */`, a `#[doc]` attribute).
    pub(crate) fn doc_lines(&self, old: bool) -> Vec<Position> {
        let docs = self.node.children_with_tokens().filter(|element| match element {
            NodeOrToken::Token(token) => token.kind() == SyntaxKind::OUTER_DOC_COMMENT,
            // The parser puts each doc comment (`///`) in a node of its own.
            NodeOrToken::Node(node) if node.kind() == SyntaxKind::DOC_COMMENT => true,
            NodeOrToken::Node(node) => {
                node.kind() == SyntaxKind::ATTR
                    && ast::Attr::cast(node.clone())
                        .and_then(|attr| attr.path())
                        .is_some_and(|path| path.syntax().text() == "doc")
            }
        });
        docs.map(|element| {
            let range = element.text_range();
            self.position(range.start().into(), range.end().into(), old)
        })
        .collect()
    }

    /// [R132-7] The tokens of the body of the item, and its lines.
    pub(crate) fn body_code(&self, old: bool) -> Option<(Tokens, Position)> {
        let body = self.body()?;
        let range = body.text_range();
        Some((Tokens::of_node(&body, None), self.position(range.start().into(), range.end().into(), old)))
    }

    /// The head of the item: its tokens with no body and no comment.
    pub(crate) fn head(&self) -> Tokens {
        Tokens::of_node(&self.node, self.body().as_ref())
    }

    /// The lines of the head of the item.
    pub(crate) fn head_lines(&self, old: bool) -> Position {
        let range = rs::code_range(&self.node);
        let (start, end) = self.head().span.unwrap_or((range.start, range.end));
        let end = self.body().map_or(end, |body| usize::from(body.text_range().start()) + 1);
        self.position(start, end, old)
    }

    /// [R132-3] Each run of statements of a block of the item: the statements and the tail
    /// expression of each statement list, as nodes in their order.
    pub(crate) fn statement_lists(&self) -> Vec<Vec<SyntaxNode>> {
        self.node
            .descendants()
            .filter(|node| node.kind() == SyntaxKind::STMT_LIST)
            .map(|list| {
                list.children()
                    .filter(|child| ast::Stmt::can_cast(child.kind()) || ast::Expr::can_cast(child.kind()))
                    .collect()
            })
            .collect()
    }
}

impl<'a> Version<'a> {
    /// [R132-4] The items of a place: the item with the path, else each item of the file, else
    /// each item of the module (the path is a prefix). A string place of a test, a bench, or an
    /// example target is the path of the item tree (`num_traits (test "cast")::check`).
    pub(crate) fn items(&self, place: &str) -> Vec<&'a Item> {
        if let Some(item) = self.tree.items.get(place) {
            return vec![item];
        }
        let in_file: Vec<&Item> = self.tree.items.values().filter(|item| item.file == place).collect();
        if !in_file.is_empty() {
            return in_file;
        }
        let prefix = format!("{place}::");
        self.tree.items.values().filter(|item| item.path.starts_with(&prefix)).collect()
    }

    /// [R132-6] The lines of the inner doc comments (`//!`) of the file of the module `module`.
    pub(crate) fn inner_doc_lines(&self, module: &str, old: bool) -> Vec<Position> {
        let Some((file, _)) = self.tree.inner_attrs.get(module) else {
            return Vec::new();
        };
        let Some(text) = self.tree.rust_files.get(file) else { return Vec::new() };
        let lines = rs::Lines::new(text);
        ast::SourceFile::parse(text, rs::Edition::Edition2021)
            .syntax_node()
            .children_with_tokens()
            // The parser puts each doc comment (`//!`) in a node of its own.
            .filter_map(|element| match element {
                NodeOrToken::Token(token) => Some(token),
                NodeOrToken::Node(node) => node.first_token().filter(|_| node.kind() == SyntaxKind::DOC_COMMENT),
            })
            .filter(|token| token.kind() == SyntaxKind::INNER_DOC_COMMENT)
            .map(|token| Position {
                file: file.clone(),
                old,
                start: lines.pos(token.text_range().start().into()).0,
                end: lines.pos(usize::from(token.text_range().end()).saturating_sub(1)).0,
            })
            .collect()
    }

    /// The parsed node of an item: the item node of its file whose code starts and ends on the
    /// lines of the item, with the last name of the path when the node has a name.
    pub(crate) fn parse(&self, item: &'a Item) -> Option<Parsed<'a>> {
        let text = self.tree.rust_files.get(&item.file)?;
        let edition = self.tree.editions.get(&item.file).copied().unwrap_or(rs::Edition::Edition2021);
        let root = ast::SourceFile::parse(text, edition).syntax_node();
        let lines = rs::Lines::new(text);
        let name = item.path.rsplit("::").next().unwrap_or_default().split('#').next().unwrap_or_default();
        let node = root.descendants().filter(|node| ast::Item::can_cast(node.kind())).find(|node| {
            let range = rs::code_range(node);
            let named = node
                .children()
                .find(|child| child.kind() == SyntaxKind::NAME)
                .is_none_or(|own| own.text() == name);
            lines.pos(range.start).0 == item.line_start && lines.pos(range.end).0 == item.line_end && named
        })?;
        Some(Parsed { item, node, lines })
    }
}
