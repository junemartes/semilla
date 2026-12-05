//! The map from each MIR element that differs to a node of the lossless tree (design 40.2 and
//! 40.3).
//!
//! The driver records the source range of each MIR element. The map gives each range the
//! smallest node of the lossless tree of its side (old MIR to the old tree, new MIR to the new
//! tree) that contains the full range. A range that does not start and end at a token boundary
//! of the tree is a map error.
//!
//! The places of the changed nodes come from the pairs of the tree intent file of the step
//! (`MirMap::of_pairs`): a look-up gives the pair whose node holds a place. The owner rule of a
//! body (`MirMap::own`) has no changed node: an element that differs has the cause of a kept rule
//! (a jump with no value, glue whose node is a block or the body), or no cause.

use std::collections::{BTreeMap, BTreeSet};

use semilla_syntax::Workspace;
use semilla_syntax::rs::{self, AstNode, TextRange, TextSize};
use semilla_syntax::tree::Pos;

use crate::{MirDiff, MirPlace};

mod pairs;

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

/// The place of an edit node on one side.
#[derive(Clone)]
struct EditPlace {
    edit: usize,
    start: Pos,
    end: Pos,
    /// True for a statement that a move passes over: the place owns only an element with no
    /// other owner.
    jump: bool,
}

/// The trees and the edit places of the two sides of a step. The trees are made when a body
/// needs them.
pub struct MirMap<'a> {
    sides: [&'a Workspace; 2],
    trees: [BTreeMap<String, Option<FileTree>>; 2],
    /// The edit places of each side, by file.
    places: [BTreeMap<String, Vec<EditPlace>>; 2],
    /// The count of the map errors, and the first examples.
    pub errors: usize,
    pub examples: Vec<String>,
    /// The counts of the step (design 40.3).
    pub counts: semilla_core::report::MirMapCounts,
    /// [R86.1-6] The result of each look-up of [`MirMap::node`], by the side and the place: a
    /// second look-up of a place gives the first result (a map error counts again).
    found: std::collections::HashMap<(usize, MirPlace), Result<Mapped, String>>,
    /// [R112.1-5] The macro calls that only move: their elements are no elements with no owner.
    moved: Option<crate::moves::MovedCalls>,
}

/// The cause of a changed element (design 45; the names of `report::CAUSES`): a kept rule (a
/// jump with no value, glue at the end of a block), or no cause.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cause {
    Jump,
    Glue,
    Nothing,
}

impl Cause {
    fn name(self) -> String {
        let index = match self {
            Cause::Jump => 4,
            Cause::Glue => 5,
            Cause::Nothing => 8,
        };
        semilla_core::report::CAUSES[index].to_string()
    }
}

/// The most examples of map errors that the report keeps.
const EXAMPLES: usize = 5;

/// The result of the owner rule for one body.
#[derive(Clone, Debug, Default)]
pub struct Ownership {
    /// The nodes of the elements that differ with no owner, with their side (0: old, 1: new).
    pub unowned: BTreeSet<(usize, Mapped)>,
    /// The count of the elements that differ with no owner and no node.
    pub lost: usize,
    /// The count of the `goto` elements with no owner (they need no owner).
    pub glue: usize,
    /// The count of the changed elements by their cause (design 45).
    pub causes: BTreeMap<String, usize>,
}

impl<'a> MirMap<'a> {
    /// The map with no changed node: [`MirMap::of_pairs`] gives the nodes of a tree step.
    pub fn new(before: &'a Workspace, after: &'a Workspace) -> MirMap<'a> {
        MirMap {
            sides: [before, after],
            trees: [BTreeMap::new(), BTreeMap::new()],
            places: [BTreeMap::new(), BTreeMap::new()],
            errors: 0,
            examples: Vec::new(),
            counts: semilla_core::report::MirMapCounts::default(),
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
    /// and for a map error (counted).
    pub fn node(&mut self, side: usize, place: &MirPlace) -> Option<Mapped> {
        let key = (side, place.clone());
        let found = if let Some(found) = self.found.get(&key) {
            found.clone()
        } else {
            let found = self.find_node(side, place);
            if let Err(Some(_)) | Ok(_) = &found {
                self.found.insert(key, found.clone().map_err(std::option::Option::unwrap_or_default));
            }
            match found {
                Ok(mapped) => Ok(mapped),
                Err(None) => return None,
                Err(Some(example)) => Err(example),
            }
        };
        match found {
            Ok(mapped) => Some(mapped),
            Err(example) => {
                self.errors += 1;
                if self.examples.len() < EXAMPLES {
                    self.examples.push(example);
                }
                None
            }
        }
    }

    /// The look-up of [`MirMap::node`]. `Err(None)`: the side has no such file; `Err(Some)`: a
    /// map error, with its example text.
    fn find_node(&mut self, side: usize, place: &MirPlace) -> Result<Mapped, Option<String>> {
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
        let tree = tree.as_ref().ok_or(None)?;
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
            let at = tree.lines.pos((start).min(length));
            return Err(Some(format!("{file}:{}:{} (bytes {start}..{end})", at.0, at.1)));
        }
        let range = TextRange::new(crate::num::text_size(start), crate::num::text_size(end));
        // An empty range (the end of a block, the unit value of an `if` with no `else`) belongs
        // to the token that ends at it, if that token is not a space or a comment.
        let left = (start == end)
            .then(|| tree.root.token_at_offset(range.start()).left_biased())
            .flatten()
            .filter(|token| !token.kind().is_trivia() && token.text_range().end() == range.start());
        let node = match left {
            Some(token) => token.parent().ok_or(None)?,
            None => match tree.root.covering_element(range) {
                rs::NodeOrToken::Node(node) => node,
                rs::NodeOrToken::Token(token) => token.parent().ok_or(None)?,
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
        Ok(Mapped {
            file: file.clone(),
            start: tree.lines.pos(from),
            end: tree.lines.pos(to),
            text,
            block_free,
        })
    }

    /// [R98.3-1] The edit of the smallest changed node that holds a place on one side (rule 1 of
    /// the owner rule), else the first edit whose node is inside the node of the place (rule 1b):
    /// the entry of an implicit graph change (design 98).
    pub fn holder(&mut self, side: usize, place: &MirPlace) -> Option<usize> {
        let node = self.node(side, place)?;
        self.owner(side, &node).or_else(|| self.inner(side, &node).first().copied())
    }

    /// [R125-6] The edits of pass A around the node of a place on one side: the smallest edit
    /// whose node holds it (`None` for a node in no changed node), and the edits whose nodes are
    /// inside it. `None` for a place with no node.
    pub(crate) fn edits_at(&mut self, side: usize, place: &MirPlace) -> Option<(Option<usize>, Vec<usize>)> {
        let node = self.node(side, place)?;
        Some((self.owner(side, &node), self.inner(side, &node)))
    }

    /// The smallest edit whose node contains a node on one side.
    fn owner(&self, side: usize, node: &Mapped) -> Option<usize> {
        self.owner_place(side, node).map(|place| place.edit)
    }

    fn owner_place(&self, side: usize, node: &Mapped) -> Option<&EditPlace> {
        let places = self.places[side].get(&node.file)?;
        places
            .iter()
            .filter(|place| !place.jump)
            .filter(|place| place.start <= node.start && node.end <= place.end)
            .max_by(|a, b| a.start.cmp(&b.start).then(b.end.cmp(&a.end)))
    }

    /// The edits whose nodes are inside a node on one side.
    fn inner(&self, side: usize, node: &Mapped) -> Vec<usize> {
        let Some(places) = self.places[side].get(&node.file) else {
            return Vec::new();
        };
        let mut found: Vec<usize> = places
            .iter()
            .filter(|place| !place.jump && node.start <= place.start && place.end <= node.end)
            .map(|place| place.edit)
            .collect();
        found.sort_unstable();
        found.dedup();
        found
    }

    /// The cause of each element that differs in a body. The map of the owner rule has no
    /// changed node, so an element has the cause of a kept rule (a jump, glue) or no cause.
    pub fn own(&mut self, diff: &MirDiff) -> Ownership {
        let kept = self.moved.as_ref().and_then(|moved| moved.kept(diff));
        let diff = kept.as_ref().unwrap_or(diff);
        let mut out = Ownership::default();
        for (side, elements) in [&diff.old, &diff.new].into_iter().enumerate() {
            for element in elements {
                // The place of the element in the body: its tokens if they are in the body
                // (a macro input), else the outermost macro call.
                let inside = |tokens: &MirPlace, call: &MirPlace| tokens.0 == call.0 && call.1 <= tokens.1 && tokens.2 <= call.2;
                let (own, definition) = match (&element.tokens, &element.call) {
                    (Some(tokens), Some(call)) if !inside(tokens, call) => (Some(call), Some(tokens)),
                    (Some(tokens), _) => (Some(tokens), None),
                    (None, Some(call)) => (Some(call), None),
                    (None, None) => (None, None),
                };
                let node = own.and_then(|place| self.node(side, place));
                // A glue element (a `goto`, a `return`, a `drop`) whose node is a block or the
                // body follows a change at a different place.
                let glue = element.glue && node.as_ref().is_none_or(|node| !node.block_free);
                // The node of the tokens of an element from a definition: a map error counts.
                if !element.jump
                    && let Some(place) = definition
                {
                    self.node(side, place);
                }
                // A jump with no value has no value of the source: its target follows a change
                // at a different place, and that change has its own elements (fix round 2).
                let cause = if element.jump {
                    Cause::Jump
                } else if glue {
                    Cause::Glue
                } else {
                    Cause::Nothing
                };
                *out.causes.entry(cause.name()).or_default() += 1;
                match (cause, node) {
                    (Cause::Jump | Cause::Glue, _) => out.glue += 1,
                    (_, Some(node)) => {
                        out.unowned.insert((side, node));
                    }
                    (_, None) => out.lost += 1,
                }
            }
        }
        out
    }
}

impl MirMap<'_> {}
