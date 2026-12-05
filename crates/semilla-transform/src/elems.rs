//! The list elements of a source as a tree: the unit of a pair.
//!
//! An element is a child of a list of the grammar (the items of a file, a module, an impl, a
//! trait, an extern block; the statements and the tail of a block; the fields, the variants,
//! the arms, the parameters, the generic parameters, the leaves of a `use` tree, the fields of
//! a struct pattern, the shorthand fields of a struct expression), or an attribute or a doc
//! comment of an item. A field of a struct expression with a value (`a: f(x)`) is a part of
//! the expression: an expression is no element. The parent of an element is the nearest element
//! around it; the file is the root.

use semilla_syntax::rs::{AstNode as _, NodeOrToken, SyntaxElement, SyntaxKind, SyntaxNode};

use crate::scope::ItemScope;
use crate::source::Source;

/// The kinds of the nodes whose children are elements.
const LISTS: &[SyntaxKind] = &[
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
    SyntaxKind::GENERIC_PARAM_LIST,
    SyntaxKind::USE_TREE_LIST,
    SyntaxKind::RECORD_PAT_FIELD_LIST,
    SyntaxKind::RECORD_EXPR_FIELD_LIST,
];

/// One element: its token range, its byte range with the comments that belong to it, its
/// parent, its kind, and a label.
#[derive(Clone, Debug)]
pub(crate) struct El {
    pub(crate) lo: usize,
    pub(crate) hi: usize,
    pub(crate) start: usize,
    pub(crate) end: usize,
    pub(crate) parent: Option<usize>,
    pub(crate) kind: SyntaxKind,
    /// `fn name` for a named item, else the kind word and the first tokens.
    pub(crate) label: String,
    /// The byte where the list node (or the item) of the element starts: two elements with
    /// the same value are in one list.
    pub(crate) list: usize,
    /// The node, for a node element.
    pub(crate) node: Option<SyntaxNode>,
}

/// The elements of a source, in the order of their start, a parent before its children.
pub(crate) struct Els {
    pub(crate) list: Vec<El>,
    /// The innermost element of each token.
    owner: Vec<Option<usize>>,
}

impl Els {
    pub(crate) fn of(src: &Source) -> Els {
        let mut els = Els {
            list: Vec::new(),
            owner: vec![None; src.tokens.toks.len()],
        };
        els.walk(src, &src.root, None);
        let spans: Vec<(usize, usize)> = els
            .list
            .iter()
            .enumerate()
            .flat_map(|(i, el)| (el.lo..el.hi).map(move |tok| (tok, i)))
            .collect();
        for (tok, i) in spans {
            els.owner[tok] = Some(i);
        }
        els
    }

    fn walk(&mut self, src: &Source, node: &SyntaxNode, parent: Option<usize>) {
        let list = LISTS.contains(&node.kind());
        let item = Source::is_item(node);
        node.children_with_tokens()
            .for_each(|child| self.child(src, (&child, list, item), parent));
    }

    fn child(&mut self, src: &Source, (child, list, item): (&SyntaxElement, bool, bool), parent: Option<usize>) {
        let doc = child.as_token().is_some_and(|tok| crate::lex::Comment::is_doc(tok.text()));
        let attr = item && (matches!(child.kind(), SyntaxKind::ATTR | SyntaxKind::DOC_COMMENT) || doc);
        let leaf = Els::use_leaf(src, child);
        let element = (list && (child.as_node().is_some_and(Els::no_value) || doc)) || attr || leaf.is_some();
        let (lo, hi) = leaf.unwrap_or_else(|| src.tok_range(child));
        if element && hi > lo {
            let index = self.list.len();
            self.list.push(El {
                lo,
                hi,
                start: src.lead_of(lo, hi),
                end: src.trail(hi, false),
                parent,
                kind: child.kind(),
                label: Els::label(src, child, (lo, hi)),
                node: child.as_node().filter(|_| leaf.is_none()).cloned(),
                list: child.parent().map_or(0, |node| usize::from(node.text_range().start())),
            });
            if let NodeOrToken::Node(node) = child {
                self.walk(src, node, Some(index));
            }
            return;
        }
        if let NodeOrToken::Node(node) = child {
            self.walk(src, node, parent);
        }
    }

    /// The token range of the one leaf of a `use` tree with no braces (`use a::b::C;`): the
    /// part after its last `::` (`C`, `C as D`, `*`). A leaf of a `use` tree is a list element
    /// also when the tree has one leaf: `use a::{B, C};` and `use a::C;` share the leaf `C`.
    pub(crate) fn use_leaf(src: &Source, child: &SyntaxElement) -> Option<(usize, usize)> {
        let node = child.as_node().filter(|node| node.kind() == SyntaxKind::USE_TREE)?;
        let top = node.parent().is_some_and(|parent| parent.kind() == SyntaxKind::USE);
        let list = node.children().any(|part| part.kind() == SyntaxKind::USE_TREE_LIST);
        if !top || list {
            return None;
        }
        let (lo, hi) = src.tok_range(child);
        // The last segment of the path (with a rename after it), or the `*` after a `::`.
        let glob = node.children_with_tokens().find(|part| part.kind() == SyntaxKind::COLON2);
        let segment = node
            .children()
            .find(|part| part.kind() == SyntaxKind::PATH)
            .and_then(|path| path.children().find(|part| part.kind() == SyntaxKind::PATH_SEGMENT));
        let start = match (glob, segment) {
            (Some(colons), _) => src.tok_range(&colons).1,
            (None, Some(segment)) => src.tok_range(&NodeOrToken::Node(segment)).0,
            (None, None) => lo,
        };
        (start < hi).then_some((start, hi))
    }

    /// True for each node except a field of a struct expression with a value (`a: f(x)`): a
    /// shorthand field (`a`) names one field, and the rest `..base` ends the list.
    fn no_value(node: &SyntaxNode) -> bool {
        node.kind() != SyntaxKind::RECORD_EXPR_FIELD || !node.children_with_tokens().any(|child| child.kind() == SyntaxKind::COLON)
    }

    pub(crate) fn label(src: &Source, child: &SyntaxElement, (lo, hi): (usize, usize)) -> String {
        let named = child.as_node().and_then(|node| ItemScope::of(src, node.clone()));
        if let Some(item) = named {
            return format!("{} {}", item.kind, item.name);
        }
        let word = match child.kind() {
            SyntaxKind::ATTR => "attr",
            SyntaxKind::COMMENT | SyntaxKind::DOC_COMMENT => "doc",
            SyntaxKind::RECORD_FIELD | SyntaxKind::TUPLE_FIELD | SyntaxKind::RECORD_EXPR_FIELD | SyntaxKind::RECORD_PAT_FIELD => "field",
            SyntaxKind::VARIANT => "variant",
            SyntaxKind::MATCH_ARM => "arm",
            SyntaxKind::PARAM | SyntaxKind::SELF_PARAM => "param",
            SyntaxKind::USE_TREE => "use-leaf",
            kind if format!("{kind:?}").contains("PARAM") => "generic",
            kind if semilla_syntax::rs::ast::Item::can_cast(kind) => "item",
            kind if semilla_syntax::rs::ast::Stmt::can_cast(kind) => "stmt",
            _ => "expr",
        };
        format!("{word} `{}`", src.tokens.short(lo, hi, 6))
    }

    /// The children of an element, or of the root for `None`.
    pub(crate) fn children(&self, parent: Option<usize>) -> Vec<usize> {
        (0..self.list.len()).filter(|i| self.list[*i].parent == parent).collect()
    }

    /// The token range of the doc lines and the attributes at the start of element `at`: its
    /// children of those kinds that follow each other from its first token.
    pub(crate) fn head_range(&self, at: usize) -> (usize, usize) {
        let el = &self.list[at];
        let head = |c: usize| matches!(self.list[c].kind, SyntaxKind::ATTR | SyntaxKind::COMMENT | SyntaxKind::DOC_COMMENT);
        let mut end = el.lo;
        for c in self.children(Some(at)) {
            if !head(c) || self.list[c].lo != end {
                break;
            }
            end = self.list[c].hi;
        }
        (el.lo, end)
    }

    /// The innermost element that holds token `tok`.
    pub(crate) fn at_tok(&self, tok: usize) -> Option<usize> {
        self.owner.get(tok).copied().flatten()
    }

    /// The child of `parent` that holds token `tok`, if `parent` holds it.
    pub(crate) fn child_at(&self, tok: usize, parent: Option<usize>) -> Option<usize> {
        let mut chain = std::iter::successors(self.at_tok(tok), |i| self.list[*i].parent);
        chain.find(|i| self.list[*i].parent == parent)
    }

    /// The path of an element: the labels of its named ancestors and its own label.
    pub(crate) fn path(&self, at: usize) -> String {
        let chain: Vec<&str> = std::iter::successors(Some(at), |i| self.list[*i].parent)
            .map(|i| self.list[i].label.as_str())
            .collect();
        chain.into_iter().rev().collect::<Vec<_>>().join(" > ")
    }

    /// The place of an element under its parent element: for each node above the element up to
    /// the node of the parent element, its kind and its index among the children of that kind
    /// of its parent node (the index of the element in its own list does not count). Two elements of one unit are at the same place when the two places
    /// are equal: the same list of the same owner (the parameters of the closure of the first
    /// argument of the outer call, not of a different closure). A doc line has no node: its
    /// place is empty. See `owner` for the owner of an element.
    /// The node that owns the list of an element (a closure for its parameters), when it is
    /// below the parent element: an owner that stays whole keeps its elements, also when it
    /// moves to a different place.
    pub(crate) fn owner(&self, at: usize) -> Option<SyntaxNode> {
        let el = &self.list[at];
        let owner = el.node.as_ref()?.parent()?.parent()?;
        let stop = el.parent.and_then(|parent| self.list[parent].node.clone());
        (stop.as_ref() != Some(&owner)).then_some(owner)
    }

    pub(crate) fn place(&self, at: usize) -> Vec<(SyntaxKind, usize)> {
        let el = &self.list[at];
        // The one leaf of a `use` tree with no braces is at the place of a leaf of the top group.
        if el.kind == SyntaxKind::USE_TREE && el.node.is_none() {
            return vec![(SyntaxKind::USE_TREE_LIST, 0), (SyntaxKind::USE_TREE, 0)];
        }
        let stop = el.parent.and_then(|parent| self.list[parent].node.clone());
        std::iter::successors(el.node.as_ref().and_then(SyntaxNode::parent), SyntaxNode::parent)
            .take_while(|node| stop.as_ref() != Some(node))
            .filter_map(|node| {
                let parent = node.parent()?;
                let k = parent
                    .children()
                    .filter(|child| child.kind() == node.kind())
                    .position(|child| child == node)?;
                Some((node.kind(), k))
            })
            .collect()
    }
}
