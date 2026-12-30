//! The nodes of a source by token ranges: runs of nodes, list elements, and the trivia that
//! belongs to a node.
//!
//! The rules of ownership:
//! - The outer attributes and the doc comments of a node are inside the node; a doc comment
//!   directly above a node belongs to it also when the parser puts it outside.
//! - The plain comments directly above a list element belong to it: each comment on its own
//!   line, with no blank line between it and the element.
//! - A comment on the line where a list element ends belongs to that element.
//! - The `,` after an element of a comma list belongs to that element.

use semilla_syntax::lang::Docs;
use semilla_syntax::rs::{NodeOrToken, SyntaxElement, SyntaxKind, SyntaxNode, TextRange, TextSize};

use crate::lex::Class;
use crate::source::Source;

/// The kinds of the nodes whose children are list elements.
pub(crate) const LISTS: &[SyntaxKind] = &[
    SyntaxKind::SOURCE_FILE,
    SyntaxKind::ITEM_LIST,
    SyntaxKind::ASSOC_ITEM_LIST,
    SyntaxKind::EXTERN_ITEM_LIST,
    SyntaxKind::STMT_LIST,
    SyntaxKind::RECORD_FIELD_LIST,
    SyntaxKind::TUPLE_FIELD_LIST,
    SyntaxKind::VARIANT_LIST,
    SyntaxKind::MATCH_ARM_LIST,
    SyntaxKind::PARAM_LIST,
    SyntaxKind::ARG_LIST,
    SyntaxKind::GENERIC_PARAM_LIST,
    SyntaxKind::GENERIC_ARG_LIST,
    SyntaxKind::WHERE_CLAUSE,
    SyntaxKind::USE_TREE_LIST,
    SyntaxKind::RECORD_EXPR_FIELD_LIST,
    SyntaxKind::RECORD_PAT_FIELD_LIST,
    SyntaxKind::TOKEN_TREE,
    SyntaxKind::ARRAY_EXPR,
    SyntaxKind::TUPLE_EXPR,
    SyntaxKind::TUPLE_PAT,
    SyntaxKind::TUPLE_STRUCT_PAT,
    SyntaxKind::SLICE_PAT,
    SyntaxKind::TUPLE_TYPE,
    SyntaxKind::TYPE_BOUND_LIST,
    SyntaxKind::MACRO_ITEMS,
    SyntaxKind::MACRO_STMTS,
];

impl Source {
    /// The byte range of a token range as a text range.
    fn text_range(&self, lo: usize, hi: usize) -> TextRange {
        let (start, end) = self.tokens.bytes(lo, hi);
        TextRange::new(TextSize::new(Source::size(start)), TextSize::new(Source::size(end)))
    }

    /// The token range of a node or a token. A plain comment has an empty range.
    pub(crate) fn tok_range(&self, element: &SyntaxElement) -> (usize, usize) {
        let range = element.text_range();
        self.tokens.range_of(range.start().into(), range.end().into())
    }

    /// The smallest node or token that holds a token range.
    pub(crate) fn covering(&self, lo: usize, hi: usize) -> SyntaxElement {
        self.root.covering_element(self.text_range(lo, hi))
    }

    /// The token ranges of the children of a node that hold a token.
    fn child_ranges(&self, node: &SyntaxNode) -> Vec<(usize, usize)> {
        node.children_with_tokens()
            .map(|child| self.tok_range(&child))
            .filter(|(lo, hi)| hi > lo)
            .collect()
    }

    /// True if a token range is one node or token of the tree, or a run of whole children
    /// of one node. The ranges are token ranges, so a comment before a child does not count.
    pub(crate) fn is_node_run(&self, lo: usize, hi: usize) -> bool {
        self.run_parent(lo, hi).is_some()
    }

    /// The node whose children the run `lo..hi` is, or the node that the range is.
    fn run_parent(&self, lo: usize, hi: usize) -> Option<SyntaxElement> {
        if hi <= lo {
            return None;
        }
        let element = self.covering(lo, hi);
        if self.tok_range(&element) == (lo, hi) {
            return Some(element);
        }
        let NodeOrToken::Node(node) = &element else {
            return None;
        };
        let children = self.child_ranges(node);
        let starts = children.iter().any(|(start, _)| *start == lo);
        let ends = children.iter().any(|(_, end)| *end == hi);
        (starts && ends).then(|| element.clone())
    }

    /// The token ranges of the nodes before and after the run `lo..hi` among the child nodes
    /// of its parent: the nearest one on each side.
    pub(crate) fn sibling_nodes(&self, lo: usize, hi: usize) -> [Option<(usize, usize)>; 2] {
        let run = self.run_parent(lo, hi).filter(|element| self.tok_range(element) != (lo, hi));
        let parent = run.and_then(SyntaxElement::into_node).or_else(|| self.outer(lo, hi)?.parent());
        let kids: Vec<(usize, usize)> = parent.map_or_else(Vec::new, |node| {
            let ranges = node.children().map(|child| self.tok_range(&NodeOrToken::Node(child)));
            ranges.filter(|(a, b)| b > a).collect()
        });
        [
            kids.iter().rev().find(|(_, b)| *b <= lo).copied(),
            kids.iter().find(|(a, _)| *a >= hi).copied(),
        ]
    }

    /// The outermost node whose token range is `lo..hi`; `None` when the range is no node.
    fn outer(&self, lo: usize, hi: usize) -> Option<SyntaxNode> {
        let node = self.covering(lo, hi).into_node().filter(|_| self.is_one_node(lo, hi))?;
        let same = |node: &SyntaxNode| self.tok_range(&NodeOrToken::Node(node.clone())) == (lo, hi);
        std::iter::successors(Some(node), SyntaxNode::parent).take_while(same).last()
    }

    /// The kind of the parent of the outermost node whose token range is `lo..hi`.
    fn slot(&self, lo: usize, hi: usize) -> Option<SyntaxKind> {
        self.outer(lo, hi)?.parent().map(|parent| parent.kind())
    }

    /// True if `lo..hi` is one whole node or a run of whole child nodes of a list node: one or
    /// more elements of a list.
    pub(crate) fn list_run(&self, lo: usize, hi: usize) -> bool {
        let run = self.run_parent(lo, hi).filter(|element| self.tok_range(element) != (lo, hi));
        let kind = run.and_then(SyntaxElement::into_node).map(|node| node.kind());
        kind.or_else(|| self.slot(lo, hi)).is_some_and(|kind| LISTS.contains(&kind))
    }

    /// True if the old node `lo..hi` of this source and the new node `x..y` of `other` are in
    /// a slot of the same kind of parent that is no list: two different nodes in the same place.
    pub(crate) fn same_slot(&self, (lo, hi): (usize, usize), other: &Source, (x, y): (usize, usize)) -> bool {
        let slot = self.slot(lo, hi);
        slot.is_some_and(|kind| !LISTS.contains(&kind)) && slot == other.slot(x, y)
    }

    /// True if a token range is exactly one node or token.
    pub(crate) fn is_one_node(&self, lo: usize, hi: usize) -> bool {
        hi > lo && self.tok_range(&self.covering(lo, hi)) == (lo, hi)
    }

    /// True if the token range `lo..hi` is an operand of a binary expression with the same
    /// operator as its own (`a && b` in `a && b && c`): it is a part of a chain, not a whole
    /// node of it.
    pub(crate) fn chain_part(&self, lo: usize, hi: usize) -> bool {
        let op = |node: &SyntaxNode| {
            (node.kind() == SyntaxKind::BIN_EXPR)
                .then(|| {
                    node.children_with_tokens()
                        .find_map(|child| child.into_token().filter(|tok| !tok.kind().is_trivia()))
                })
                .flatten()
                .map(|tok| tok.text().to_string())
        };
        let element = self.covering(lo, hi);
        std::iter::successors(element.into_node(), SyntaxNode::parent)
            .take_while(|node| self.tok_range(&NodeOrToken::Node(node.clone())) == (lo, hi))
            .any(|node| op(&node).is_some_and(|own| node.parent().and_then(|parent| op(&parent)) == Some(own)))
    }

    /// True if token `at` is the operator between the operands of a binary expression.
    pub(crate) fn is_operator(&self, at: usize) -> bool {
        let NodeOrToken::Token(tok) = self.covering(at, at + 1) else {
            return false;
        };
        let parent = tok.parent().filter(|node| node.kind() == SyntaxKind::BIN_EXPR);
        parent.is_some_and(|node| self.tok_range(&NodeOrToken::Node(node)).0 < at)
    }

    /// The list node whose whole elements the run `lo..hi` is, if any.
    pub(crate) fn list_of(&self, lo: usize, hi: usize) -> Option<SyntaxNode> {
        let element = self.run_parent(lo, hi)?;
        if self.tok_range(&element) != (lo, hi) {
            return element
                .into_node()
                .filter(|node| LISTS.contains(&node.kind()) || (Source::holds_attrs(node) && self.only_attrs(node, (lo, hi))));
        }
        std::iter::successors(Some(element), |at| at.parent().map(NodeOrToken::Node))
            .take_while(|at| self.tok_range(at) == (lo, hi))
            .filter_map(|at| {
                let attr = Source::attr(&at);
                // The run of all statements of a file is a run of the file, which has no parent.
                let list = at.parent().or_else(|| at.into_node());
                list.filter(|node| LISTS.contains(&node.kind()) || attr)
            })
            .last()
    }

    /// True if each child of `node` in the run `lo..hi` is an attribute or a doc comment.
    fn only_attrs(&self, node: &SyntaxNode, (lo, hi): (usize, usize)) -> bool {
        node.children_with_tokens()
            .filter(|child| {
                let (a, b) = self.tok_range(child);
                b > a && a >= lo && b <= hi
            })
            .all(|child| Source::attr(&child) || child.kind() == SyntaxKind::COMMENT)
    }

    /// True for an attribute node: the attributes of an item are a list of its own.
    fn attr(element: &SyntaxElement) -> bool {
        element.kind() == SyntaxKind::ATTR
    }

    /// The kind of the outermost node whose tokens are `lo..hi`: a path `A` in a type and a
    /// use-list element `A` have one token, but different kinds.
    pub(crate) fn outer_kind(&self, lo: usize, hi: usize) -> SyntaxKind {
        let start = self.covering(lo, hi.max(lo + 1));
        let up = std::iter::successors(start.parent(), SyntaxNode::parent)
            .take_while(|node| self.tok_range(&NodeOrToken::Node(node.clone())) == (lo, hi))
            .last();
        up.map_or_else(|| start.kind(), |node| node.kind())
    }

    /// The tokens of the smallest node that holds the run `lo..hi` before `lo`, after the
    /// attributes and docs of the node: the head tokens that a pattern of the run leaves out
    /// (a visibility, `unsafe`). `None` when the run starts at the first such token.
    pub(crate) fn left_out(&self, lo: usize, hi: usize) -> Option<String> {
        let NodeOrToken::Node(node) = self.covering(lo, hi) else {
            return None;
        };
        let first = node
            .children_with_tokens()
            .filter(|child| !Source::attr(child) && child.kind() != SyntaxKind::DOC_COMMENT && !child.kind().is_trivia())
            .map(|child| self.tok_range(&child))
            .find(|(a, b)| b > a)?
            .0;
        (first < lo).then(|| self.tokens.short(first, lo, 6))
    }

    /// True for a node whose children are list elements.
    pub(crate) fn is_list(node: &SyntaxNode) -> bool {
        LISTS.contains(&node.kind())
    }

    /// True for a node whose outer attributes are a list of their own: an item, or a node
    /// with an attribute child (a variant, a field, a statement, an arm, a parameter). Only
    /// doc comments stand before the attributes of a node.
    pub(crate) fn holds_attrs(node: &SyntaxNode) -> bool {
        let head = node.children().find(|child| child.kind() != SyntaxKind::DOC_COMMENT);
        Source::is_item(node) || head.is_some_and(|child| child.kind() == SyntaxKind::ATTR)
    }

    /// True for an item node or an associated item node.
    pub(crate) fn is_item(node: &SyntaxNode) -> bool {
        <semilla_syntax::rs::ast::Item as semilla_syntax::rs::AstNode>::can_cast(node.kind())
            || <semilla_syntax::rs::ast::AssocItem as semilla_syntax::rs::AstNode>::can_cast(node.kind())
    }

    /// True if token `lo` starts a part of the head of a node with attributes (an attribute,
    /// the visibility): the doc comments above it are elements of the same node, not its own.
    fn item_part(&self, lo: usize) -> bool {
        let NodeOrToken::Token(tok) = self.covering(lo, lo + 1) else {
            return false;
        };
        let part = std::iter::successors(tok.parent(), SyntaxNode::parent).find(|node| {
            node.parent()
                .is_some_and(|parent| Source::holds_attrs(&parent) && !Source::is_list(&parent))
        });
        part.is_some_and(|node| self.tok_range(&NodeOrToken::Node(node)).0 == lo)
    }

    /// The start of a site that begins after the attributes and doc comments of its node: the
    /// start of that node. A site over a run of list elements that begins after the
    /// attributes and doc comments of its first element starts at that element. Each other
    /// site keeps its start.
    pub(crate) fn snap_start(&self, lo: usize, hi: usize) -> usize {
        if let Some(start) = self.element_start(lo, hi).or_else(|| self.tree_element_start(lo, hi)) {
            return start;
        }
        let NodeOrToken::Node(node) = self.covering(lo, hi) else {
            return lo;
        };
        let (start, end) = self.tok_range(&NodeOrToken::Node(node.clone()));
        let covers_rest = self.tokens.toks[hi..end].iter().all(|tok| tok.text == "," || tok.text == ";");
        if start < lo && self.prefix_is_trivia(&node, lo) && covers_rest {
            return start;
        }
        let first = match self.covering(lo, lo + 1) {
            NodeOrToken::Token(tok) => std::iter::successors(tok.parent(), SyntaxNode::parent)
                .take_while(|element| *element != node)
                .find(|element| element.parent().is_some_and(|parent| Source::is_list(&parent))),
            NodeOrToken::Node(_) => None,
        };
        first
            .map(|element| (self.tok_range(&NodeOrToken::Node(element.clone())).0, element))
            .filter(|(start, element)| *start < lo && element.parent().as_ref() == Some(&node) && self.prefix_is_trivia(element, lo))
            .map_or(lo, |(start, _)| start)
    }

    /// The start of the list element whose rest after its docs and attributes is the run
    /// `lo..hi` (the name of a unit variant): the docs and the attributes belong to it, so the
    /// site grows to the whole element. `None` when no such element starts before `lo`.
    fn element_start(&self, lo: usize, hi: usize) -> Option<usize> {
        let base = match self.covering(lo, hi) {
            NodeOrToken::Node(node) => node,
            NodeOrToken::Token(tok) => tok.parent()?,
        };
        base.ancestors()
            .take_while(|up| {
                let end = self.tok_range(&NodeOrToken::Node(up.clone())).1;
                self.tokens.toks[hi..end].iter().all(|tok| tok.text == "," || tok.text == ";") && self.prefix_is_trivia(up, lo)
            })
            .find(|up| up.parent().is_some_and(|parent| Source::is_list(&parent)))
            .map(|up| self.tok_range(&NodeOrToken::Node(up)).0)
            .filter(|start| *start < lo)
    }

    /// The start of the run of outer attributes and outer doc comments directly before the site
    /// `lo..hi` in a macro input, when the site is the rest of an element: it does not start with
    /// an attribute or a doc comment, and a `,`, a `;`, or the end of its group comes after it. In
    /// a macro input, as in a list of nodes, the attributes and the docs before an element belong
    /// to it. `None` when no such run comes before the site.
    fn tree_element_start(&self, lo: usize, hi: usize) -> Option<usize> {
        let toks = &self.tokens.toks;
        let ends = |i: usize, texts: &[&str]| toks.get(i).is_none_or(|tok| texts.contains(&tok.text.as_str()));
        let rest = ends(hi, &[",", ";", ")", "]", "}"]) || (hi > lo && ends(hi - 1, &[",", ";"]));
        if !rest || self.attr_end(lo).is_some() || lo == 0 || !self.in_macro_input(lo) {
            return None;
        }
        let start = std::iter::successors(Some(lo), |at| self.attr_before(*at)).last()?;
        (start < lo).then_some(start)
    }

    /// The first token of the outer attribute or the outer doc comment that ends just before
    /// token `at`.
    fn attr_before(&self, at: usize) -> Option<usize> {
        let toks = &self.tokens.toks;
        let k = at.checked_sub(1)?;
        let doc = toks[k].class == Class::Doc && !toks[k].text.starts_with("//!") && !toks[k].text.starts_with("/*!");
        if doc {
            return Some(k);
        }
        let open = (toks[k].text == "]")
            .then(|| (0..k).rev().find(|i| self.tokens.tree_end[*i] == at))
            .flatten()?;
        open.checked_sub(1).filter(|hash| toks[open].text == "[" && toks[*hash].text == "#")
    }

    /// True if each child of `node` before token `lo` is an attribute, a doc comment, or trivia.
    fn prefix_is_trivia(&self, node: &SyntaxNode, lo: usize) -> bool {
        node.children_with_tokens()
            .filter(|child| self.tok_range(child).0 < lo)
            .all(|child| matches!(child.kind(), SyntaxKind::ATTR | SyntaxKind::DOC_COMMENT) || child.kind().is_trivia())
    }

    /// The end of the run of whole list elements from `lo` whose last element holds token
    /// `hi - 1`: a run that names its last element by its first tokens.
    pub(crate) fn grow_end(&self, lo: usize, hi: usize) -> Option<usize> {
        let NodeOrToken::Token(tok) = self.covering(hi - 1, hi) else {
            return None;
        };
        std::iter::successors(tok.parent(), SyntaxNode::parent)
            .filter(|node| node.parent().is_some_and(|parent| Source::is_list(&parent)))
            .map(|node| self.tok_range(&NodeOrToken::Node(node)).1)
            .find(|end| self.list_of(lo, *end).is_some())
    }

    /// The end of a site that stops before the `,` or `;` that ends its node: the end of that
    /// node. Each other site keeps its end.
    pub(crate) fn snap_end(&self, lo: usize, hi: usize) -> usize {
        let hi = self.statement_end(lo, hi);
        let NodeOrToken::Node(node) = self.covering(lo, hi) else {
            return hi;
        };
        let (start, end) = self.tok_range(&NodeOrToken::Node(node));
        let rest_is_separator = end > hi && self.tokens.toks[hi..end].iter().all(|tok| tok.text == "," || tok.text == ";");
        if start == lo && rest_is_separator { end } else { hi }
    }

    /// The byte where the plain comments directly above token `lo` start, or the start of the
    /// token.
    pub(crate) fn lead(&self, lo: usize) -> usize {
        self.comments_above(if self.item_part(lo) { lo } else { self.docs_above(lo) })
    }

    /// The byte where the plain comments directly above token `lo` start, or the start of the
    /// token.
    pub(crate) fn comments_above(&self, lo: usize) -> usize {
        let tokens = &self.tokens;
        let Some(tok) = tokens.toks.get(lo) else {
            return tokens.text.len();
        };
        let prev_end = lo.checked_sub(1).map_or(0, |prev| tokens.toks[prev].end);
        let gap: Vec<_> = tokens
            .comments
            .iter()
            .filter(|comment| comment.start >= prev_end && comment.end <= tok.start)
            .collect();
        let own_line = |start: usize| prev_end == 0 || tokens.text[prev_end..start].contains('\n');
        let joined = |end: usize, next: usize| tokens.text[end..next].matches('\n').count() <= 1;
        gap.iter()
            .rev()
            .scan(tok.start, |next, comment| {
                let fits = own_line(comment.start) && joined(comment.end, *next);
                *next = comment.start;
                fits.then_some(comment.start)
            })
            .last()
            .unwrap_or(tok.start)
    }

    /// The byte where the element `lo..hi` starts with its comments. The first doc or
    /// attribute of a node is a part of that node: a plain comment above it belongs to the
    /// whole node, so the element starts at its own first token. Each other element starts
    /// at `lead`.
    pub(crate) fn lead_of(&self, lo: usize, hi: usize) -> usize {
        let NodeOrToken::Token(tok) = self.covering(lo, lo + 1) else {
            return self.lead(lo);
        };
        let head = matches!(tok.kind(), SyntaxKind::POUND | SyntaxKind::COMMENT);
        let owner = std::iter::successors(tok.parent(), SyntaxNode::parent)
            .find(|node| node.kind() != SyntaxKind::ATTR && Source::holds_attrs(node))
            .map(|node| self.tok_range(&NodeOrToken::Node(node)));
        let first = owner.is_some_and(|(start, end)| head && start == lo && hi < end);
        if first { self.tokens.toks[lo].start } else { self.lead(lo) }
    }

    /// The comments and the docs that lie in the bytes `start..end`, in their order. A text that this
    /// file has two times is not one of them: it does not say which of the two it is.
    pub(crate) fn texts_in(&self, start: usize, end: usize) -> Vec<&str> {
        let docs = self
            .tokens
            .toks
            .iter()
            .filter(|tok| tok.class == Class::Doc)
            .map(|tok| (tok.start, tok.end));
        let comments = self.tokens.comments.iter().map(|comment| (comment.start, comment.end));
        let mut texts: Vec<(usize, usize)> = docs.chain(comments).collect();
        texts.sort_unstable();
        let text = |(a, b): &(usize, usize)| &self.tokens.text[*a..*b];
        let once = |own: &&(usize, usize)| texts.iter().filter(|other| text(other) == text(own)).count() == 1;
        texts.iter().filter(|(a, b)| start <= *a && *b <= end).filter(once).map(text).collect()
    }

    /// The byte after a node that ends at token `hi` and after the comments below it that are the
    /// first ones of `texts`: an empty line parts them from each node, so the new tree says on
    /// which side of an added node they lie.
    pub(crate) fn past_texts(&self, hi: usize, texts: &[&str]) -> usize {
        let start = self.trail(hi, true);
        texts
            .iter()
            .fold((start, true), |(at, on), text| {
                let next = at + self.tokens.text[at..].len() - self.tokens.text[at..].trim_start().len();
                let fits = on && self.tokens.text[next..].starts_with(text);
                if fits { (next + text.len(), true) } else { (at, false) }
            })
            .0
    }

    /// The byte where the element `lo..hi` starts with its comments, or where the comments above
    /// them start that are the last ones of `texts` (see [`Source::past_texts`]).
    pub(crate) fn before_texts(&self, (lo, hi): (usize, usize), texts: &[&str]) -> usize {
        texts
            .iter()
            .rev()
            .fold((self.lead_of(lo, hi), true), |(at, on), text| {
                let above = self.tokens.text[..at].trim_end();
                let fits = on && above.ends_with(text);
                if fits { (above.len() - text.len(), true) } else { (at, false) }
            })
            .0
    }

    /// The first token of the run of outer doc comments directly before token `lo`, or `lo`.
    pub(crate) fn docs_above(&self, lo: usize) -> usize {
        let toks = &self.tokens.toks;
        let outer_doc = |i: &usize| toks[*i].class == Class::Doc && !toks[*i].text.starts_with("//!") && !toks[*i].text.starts_with("/*!");
        (0..lo).rev().take_while(outer_doc).last().unwrap_or(lo)
    }

    /// The byte where the new element `lo..hi` starts with its comments: as [`Source::lead_of`], but
    /// an empty line parts a doc from the element, so a statement that adds the element does not
    /// write that doc. In Rust, a doc belongs to the next item also over an empty line.
    pub(crate) fn own_lead(&self, lo: usize, hi: usize) -> usize {
        let toks = &self.tokens.toks;
        let parts = |i: &usize| self.tokens.text[toks[*i].end..toks[*i + 1].start].matches('\n').count() > 1;
        let over_gaps = self.lang.comments().docs == Docs::Lines;
        let parted = (self.docs_above(lo)..lo).rev().find(parts).filter(|_| !over_gaps);
        parted.map_or_else(|| self.lead_of(lo, hi), |doc| self.comments_above(doc + 1))
    }

    /// The byte after a node that ends at token `hi`: after its `,` when `comma` holds and the
    /// next token is a `,`, and after a comment on the same line.
    pub(crate) fn trail(&self, hi: usize, comma: bool) -> usize {
        let tokens = &self.tokens;
        let has_comma = comma && tokens.toks.get(hi).is_some_and(|tok| tok.text == "," && tok.class == Class::Punct);
        let end = if has_comma { tokens.toks[hi].end } else { tokens.toks[hi - 1].end };
        let next = tokens.toks.get(hi + usize::from(has_comma)).map_or(tokens.text.len(), |tok| tok.start);
        tokens
            .comments
            .iter()
            .find(|comment| comment.start >= end && comment.end <= next && !tokens.text[end..comment.start].contains('\n'))
            .map_or(end, |comment| comment.end)
    }

    /// True when the bytes `start..end` are the last elements of a list where a `,` at the end
    /// is an error or counts in the compare, and no `,` follows them: the input of a macro or of
    /// an attribute (a token tree), a list with no brackets, and a list that its language keeps
    /// strict. The `,` before such elements goes away with them. A run that is only attributes
    /// and doc comments is a part of the element after it.
    pub(crate) fn takes_sep(&self, (start, end): (usize, usize)) -> bool {
        let (lo, hi) = self.tokens.range_of(start, end);
        let comma = |i: usize| self.tokens.toks.get(i).is_some_and(|tok| tok.text == ",");
        let strict = |list: &SyntaxNode| list.kind() == SyntaxKind::TOKEN_TREE || self.lang.is_strict_list(list.kind()) || self.bare_list(list);
        hi > lo && !comma(hi) && !comma(hi - 1) && self.list_of(lo, hi).is_some_and(|list| strict(&list)) && !self.attrs_only(lo, hi)
    }

    /// The elements of a token tree: the token ranges of the runs of its children between two
    /// `,` children (or a bracket of the tree). The input of a macro is a token tree, not parsed
    /// nodes: a struct expression `S { a: x, b: y }` in it is the tokens `S` and the tree
    /// `{ … }`, and the runs of that tree are its fields, the elements of the field list of a
    /// struct expression. A tree with no `,` has one run.
    pub(crate) fn tree_runs(&self, tree: &SyntaxNode) -> Vec<(usize, usize)> {
        let children: Vec<SyntaxElement> = tree.children_with_tokens().filter(|child| !child.kind().is_trivia()).collect();
        let inner = children.get(1..children.len().saturating_sub(1)).unwrap_or_default();
        let sep = |child: &SyntaxElement| child.as_token().is_some_and(|tok| tok.text() == ",");
        inner
            .split(sep)
            .filter_map(|run| {
                let (lo, _) = self.tok_range(run.first()?);
                let (_, hi) = self.tok_range(run.last()?);
                (hi > lo).then_some((lo, hi))
            })
            .collect()
    }

    /// The or-pattern whose alternative is the token range `lo..hi`: the alternatives of a
    /// pattern are list elements with the separator `|`.
    fn or_pattern(&self, lo: usize, hi: usize) -> Option<SyntaxNode> {
        let element = self.covering(lo, hi);
        std::iter::successors(Some(element), |at| at.parent().map(NodeOrToken::Node))
            .take_while(|at| self.tok_range(at) == (lo, hi))
            .find_map(|at| at.parent().filter(|node| node.kind() == SyntaxKind::OR_PAT))
    }

    /// True if the token range `lo..hi` is one alternative of an or-pattern.
    pub(crate) fn alternative(&self, lo: usize, hi: usize) -> bool {
        lo < hi && self.or_pattern(lo, hi).is_some()
    }

    /// The byte range of the alternative `lo..hi` of an or-pattern with one `|`: the `|` after
    /// it and the spaces up to the next alternative, or for the last alternative the `|` before
    /// it and the spaces before that `|`. So the pattern keeps one `|` between two alternatives.
    pub(crate) fn alternative_bytes(&self, lo: usize, hi: usize) -> (usize, usize) {
        let toks = &self.tokens.toks;
        let bar = |i: usize| toks.get(i).is_some_and(|tok| tok.text == "|");
        if bar(hi) {
            return (toks[lo].start, toks.get(hi + 1).map_or(toks[hi].end, |next| next.start));
        }
        if lo > 1 && bar(lo - 1) {
            return (toks[lo - 2].end, toks[hi - 1].end);
        }
        self.tokens.bytes(lo, hi)
    }

    /// The parts of a new alternative of an or-pattern at a point of the old text: a `|`
    /// before it when the old token before the point ends a pattern, and a `|` after it when
    /// the old token after the point starts a pattern.
    pub(crate) fn alternative_join(&self, point: usize, part: crate::edits::Part) -> Vec<crate::edits::Part> {
        let toks = &self.tokens.toks;
        let after = toks.partition_point(|tok| tok.start < point);
        let before = toks[..after].iter().rposition(|tok| tok.end <= point);
        let pattern_edge = |k: usize, end: bool| {
            let NodeOrToken::Token(tok) = self.covering(k, k + 1) else {
                return false;
            };
            std::iter::successors(tok.parent(), SyntaxNode::parent)
                .take_while(|node| {
                    let (lo, hi) = self.tok_range(&NodeOrToken::Node(node.clone()));
                    if end { hi == k + 1 } else { lo == k }
                })
                .any(|node| <semilla_syntax::rs::ast::Pat as semilla_syntax::rs::AstNode>::can_cast(node.kind()))
        };
        let bar = || crate::edits::Part::Text(" | ".to_string());
        let lead = before.filter(|k| toks[*k].text != "|" && pattern_edge(*k, true)).map(|_| bar());
        let tail = (after < toks.len() && pattern_edge(after, false)).then(bar);
        lead.into_iter().chain([part]).chain(tail).collect()
    }

    /// True if token `k` ends a match arm whose body is a block (`_ => { … }`, `_ => if c { … }`).
    pub(crate) fn ends_block_arm(&self, k: usize) -> bool {
        let NodeOrToken::Token(tok) = self.covering(k, k + 1) else {
            return false;
        };
        std::iter::successors(tok.parent(), SyntaxNode::parent)
            .find_map(<semilla_syntax::rs::ast::MatchArm as semilla_syntax::rs::AstNode>::cast)
            .filter(|arm| self.tok_range(&NodeOrToken::Node(semilla_syntax::rs::AstNode::syntax(arm).clone())).1 == k + 1)
            .and_then(|arm| arm.expr())
            .is_some_and(|expr| expr.is_block_like())
    }

    /// True if the element `lo..hi` needs no `,` after it: it ends with its own `,`, or it is
    /// a match arm whose body is a block.
    pub(crate) fn own_comma(&self, lo: usize, hi: usize) -> bool {
        self.tokens.toks[hi - 1].text == "," || (lo < hi && self.ends_block_arm(hi - 1)) || self.is_rest(lo, hi)
    }

    /// True if the run `lo..hi` is the rest of a struct expression or a struct pattern
    /// (`..Places::default()`, `..`): it ends its list, and Rust takes no `,` after it.
    fn is_rest(&self, lo: usize, hi: usize) -> bool {
        let text = |i: usize| self.tokens.toks.get(i).map(|tok| tok.text.as_str());
        let list = self.list_of(lo, hi).map(|list| list.kind());
        text(lo) == Some(".")
            && text(lo + 1) == Some(".")
            && matches!(list, Some(SyntaxKind::RECORD_EXPR_FIELD_LIST | SyntaxKind::RECORD_PAT_FIELD_LIST))
    }

    /// True if the run `lo..hi` is an element of a comma list: a `,` follows it or comes before
    /// it, or it is a match arm that ends with its own `,`.
    pub(crate) fn in_comma_list(&self, lo: usize, hi: usize) -> bool {
        let comma = |i: usize| self.tokens.toks.get(i).is_some_and(|tok| tok.text == ",");
        let list = self.list_of(lo, hi);
        let arm = || list.as_ref().is_some_and(|list| list.kind() == SyntaxKind::MATCH_ARM_LIST) && comma(hi - 1);
        list.is_some() && (comma(hi) || lo.checked_sub(1).is_some_and(comma) || arm())
    }

    /// True if token `lo` is the name of an item (`fn run`, `struct S`) and the run `lo..hi`
    /// holds a token of its parameters or of its fields. A method of JavaScript starts with its
    /// name: a run that is the whole method is no head, but `run(a)` alone reads as a call.
    pub(crate) fn declaration_head(&self, lo: usize, hi: usize) -> bool {
        let NodeOrToken::Token(tok) = self.covering(lo, lo + 1) else {
            return false;
        };
        let lists = [SyntaxKind::PARAM_LIST, SyntaxKind::RECORD_FIELD_LIST, SyntaxKind::TUPLE_FIELD_LIST];
        tok.parent()
            .filter(|node| node.kind() == SyntaxKind::NAME)
            .and_then(|name| name.parent())
            .filter(Source::is_item)
            .filter(|owner| {
                let whole = self.tok_range(&NodeOrToken::Node(owner.clone())) == (lo, self.statement_end(lo, hi));
                !whole || self.tokens.toks[hi - 1].text == ")"
            })
            .is_some_and(|owner| {
                owner
                    .children()
                    .filter(|child| lists.contains(&child.kind()))
                    .any(|child| self.tok_range(&NodeOrToken::Node(child)).0 < hi)
            })
    }

    /// True if the tokens `lo..hi` are only attributes and doc comments (also in a token tree):
    /// a part of the element after them, never an element of a list of their own.
    pub(crate) fn attrs_only(&self, lo: usize, hi: usize) -> bool {
        lo < hi && std::iter::successors(Some(lo), |i| (*i < hi).then(|| self.attr_end(*i)).flatten()).any(|i| i == hi)
    }

    /// The end of the attribute or the doc comment that starts at token `i`.
    pub(crate) fn attr_end(&self, i: usize) -> Option<usize> {
        let toks = &self.tokens.toks;
        let text = |i: usize| toks.get(i).map(|tok| tok.text.as_str());
        match text(i)? {
            "#" => {
                let open = if text(i + 1) == Some("!") { i + 2 } else { i + 1 };
                (text(open) == Some("[")).then(|| self.tokens.tree_end[open])
            }
            _ if toks[i].class == crate::lex::Class::Doc => Some(i + 1),
            _ => None,
        }
    }

    /// True if the run `lo..hi` is a visibility (`pub`, `pub(crate)`).
    pub(crate) fn is_visibility(&self, lo: usize, hi: usize) -> bool {
        self.nodes_at(lo).iter().any(|(end, kind)| *end == hi && *kind == SyntaxKind::VISIBILITY)
    }

    /// The first token at or after token `i` that is no attribute and no doc comment.
    pub(crate) fn past_attrs(&self, i: usize) -> usize {
        std::iter::successors(Some(i), |k| self.attr_end(*k)).last().unwrap_or(i)
    }

    /// Each node in a token range with a kind and its token range.
    pub(crate) fn nodes_in(&self, lo: usize, hi: usize) -> impl Iterator<Item = (usize, usize, SyntaxKind)> + '_ {
        (lo..hi)
            .flat_map(move |at| self.nodes_at(at).iter().map(move |(end, kind)| (at, *end, *kind)))
            .filter(move |(_, end, _)| *end <= hi)
    }
}
