//! The map from each MIR element that differs to a node of the lossless tree (design 40.2 and
//! 40.3).
//!
//! The driver records the source range of each MIR element. The map gives each range the
//! smallest node of the lossless tree of its side (old MIR to the old tree, new MIR to the new
//! tree) that contains the full range. A range that does not start and end at a token boundary
//! of the tree is a map error.
//!
//! The owner rule of a body (`MirMap::own`) has no changed node: an element that differs has the
//! cause of a kept rule (a jump with no value, glue whose node is a block or the body), or no
//! cause. The changed nodes of a step are the pairs of its tree intent file: only the map of the
//! graph compare (`PairMap`) has them.

use std::collections::{BTreeMap, BTreeSet};

use semilla_syntax::Workspace;
use semilla_syntax::rs::{self, AstNode, TextRange, TextSize};
use semilla_syntax::tree::Pos;

use crate::{MirDiff, MirPlace};

mod pairs;

pub(crate) use pairs::PairMap;

/// The node of a source range.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Mapped {
    pub file: String,
    pub start: Pos,
    pub end: Pos,
    /// The display text of the node (design 39.2), on one line.
    pub text: String,
    /// True if the node contains no statement list.
    pub block_free: bool,
}

/// The lossless tree of one file of one side, with its line index.
struct FileTree {
    lines: rs::Lines,
    root: rs::SyntaxNode,
}

/// The trees of the two sides of a step. The trees are made when a body needs them.
pub struct MirMap<'a> {
    sides: [&'a Workspace; 2],
    trees: [BTreeMap<String, Option<FileTree>>; 2],
    /// [R86.1-6] The result of each look-up of [`MirMap::node`], by the side and the place: a
    /// second look-up of a place gives the first result.
    found: std::collections::HashMap<(usize, MirPlace), Option<Mapped>>,
    /// [R112.1-5] The macro calls that only move: their elements are no elements with no owner.
    moved: Option<crate::moves::MovedCalls>,
}

impl<'a> MirMap<'a> {
    /// The map of the two sides of a step.
    pub fn new(before: &'a Workspace, after: &'a Workspace) -> MirMap<'a> {
        MirMap {
            sides: [before, after],
            trees: [BTreeMap::new(), BTreeMap::new()],
            found: std::collections::HashMap::default(),
            moved: None,
        }
    }

    /// [R112.1-5] The map with the macro calls that only move.
    pub(crate) fn with_moved(mut self, moved: crate::moves::MovedCalls) -> MirMap<'a> {
        self.moved = Some(moved);
        self
    }

    /// The node of a source range on one side. `None` for a file that the side does not have,
    /// and for a map error.
    pub fn node(&mut self, side: usize, place: &MirPlace) -> Option<Mapped> {
        let key = (side, place.clone());
        if let Some(found) = self.found.get(&key) {
            return found.clone();
        }
        let found = self.find_node(side, place);
        self.found.insert(key, found.clone());
        found
    }

    /// The look-up of [`MirMap::node`].
    fn find_node(&mut self, side: usize, place: &MirPlace) -> Option<Mapped> {
        let (file, start, end) = (&place.0, place.1, place.2);
        let ws = self.sides[side];
        let tree = self.trees[side].entry(file.clone()).or_insert_with(|| {
            let text = ws.rust_files.get(file)?;
            // The edition of the package of the file (design 40; FIX 1 of design 44).
            let parsed = rs::ast::SourceFile::parse(text, ws.editions.get(file).copied().unwrap_or(rs::Edition::Edition2021)).tree();
            Some(FileTree {
                lines: rs::Lines::new(text),
                root: parsed.syntax().clone(),
            })
        });
        let tree = tree.as_ref()?;
        let length = tree.lines.text().len();
        let boundary = |offset: usize| -> bool {
            if offset == 0 || offset == length {
                return true;
            }
            let Ok(at) = u32::try_from(offset) else { return false };
            let at = TextSize::from(at);
            let found = tree.root.token_at_offset(at);
            let ends = |token: Option<rs::SyntaxToken>| token.is_some_and(|token| token.text_range().start() == at || token.text_range().end() == at);
            ends(found.clone().left_biased()) || ends(found.right_biased())
        };
        // A range inside one token is the range of the token if it is in a string literal (a
        // placeholder of a format string), or if it is the last character of the token (the
        // `end_point` of a span in `rustc`).
        let (start, end) = match u32::try_from(start)
            .ok()
            .and_then(|at| tree.root.token_at_offset(TextSize::from(at)).right_biased())
        {
            Some(token) if !boundary(start) && usize::from(token.text_range().end()) >= end => {
                let (first, last) = (usize::from(token.text_range().start()), usize::from(token.text_range().end()));
                let last_char = end == last && tree.lines.text().get(start..end).is_some_and(|part| part.chars().count() == 1);
                // A byte string and a C string too: a 2015 file can split `c"…"` into two tokens
                // that the lossless tree keeps as one (design 44).
                let string = matches!(
                    token.kind(),
                    rs::SyntaxKind::STRING | rs::SyntaxKind::BYTE_STRING | rs::SyntaxKind::C_STRING
                );
                if string || last_char { (first, last) } else { (start, end) }
            }
            _ => (start, end),
        };
        if end > length || start > end || !boundary(start) || !boundary(end) {
            return None;
        }
        let range = TextRange::new(crate::num::text_size(start), crate::num::text_size(end));
        // An empty range (the end of a block, the unit value of an `if` with no `else`) belongs
        // to the token that ends at it, if that token is not a space or a comment.
        let left = (start == end)
            .then(|| tree.root.token_at_offset(range.start()).left_biased())
            .flatten()
            .filter(|token| !token.kind().is_trivia() && token.text_range().end() == range.start());
        let node = match left {
            Some(token) => token.parent()?,
            None => match tree.root.covering_element(range) {
                rs::NodeOrToken::Node(node) => node,
                rs::NodeOrToken::Token(token) => token.parent()?,
            },
        };
        let block_free = node.kind() != rs::SyntaxKind::STMT_LIST && !node.descendants().any(|inner| inner.kind() == rs::SyntaxKind::STMT_LIST);
        let code = rs::code_range(&node);
        // A node with only trivia in the range keeps the range itself.
        let (from, to) = if code.start <= start && end <= code.end {
            (code.start, code.end)
        } else {
            (start, end)
        };
        let text = semilla_syntax::tree::short(&rs::display_syntax(&node), 60);
        Some(Mapped {
            file: file.clone(),
            start: tree.lines.pos(from),
            end: tree.lines.pos(to),
            text,
            block_free,
        })
    }

    /// The nodes of the elements that differ in a body and that no kept rule explains, with their
    /// side (0: old, 1: new).
    pub fn own(&mut self, diff: &MirDiff) -> BTreeSet<(usize, Mapped)> {
        let kept = self.moved.as_ref().and_then(|moved| moved.kept(diff));
        let diff = kept.as_ref().unwrap_or(diff);
        let mut out = BTreeSet::new();
        for (side, elements) in [&diff.old, &diff.new].into_iter().enumerate() {
            // A jump with no value has no value of the source: its target follows a change at a
            // different place, and that change has its own elements (fix round 2).
            for element in elements.iter().filter(|element| !element.jump) {
                // The place of the element in the body: its tokens if they are in the body
                // (a macro input), else the outermost macro call.
                let inside = |tokens: &MirPlace, call: &MirPlace| tokens.0 == call.0 && call.1 <= tokens.1 && tokens.2 <= call.2;
                let own = match (&element.tokens, &element.call) {
                    (Some(tokens), Some(call)) if !inside(tokens, call) => Some(call),
                    (tokens, call) => tokens.as_ref().or(call.as_ref()),
                };
                // A glue element (a `goto`, a `return`, a `drop`) whose node is a block or the
                // body follows a change at a different place.
                out.extend(
                    own.and_then(|place| self.node(side, place))
                        .filter(|node| !element.glue || node.block_free)
                        .map(|node| (side, node)),
                );
            }
        }
        out
    }
}
