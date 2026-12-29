//! A part of a source with holes: the code of an intent file.
//!
//! `$x`, `$x:KIND`, `$..x`, `${x}`, and `…` stand for code, and `$$x` is the text `$x`. For the
//! grammar, each one is a name of the same length, so each byte keeps its place. A part is code
//! of any place of a file (a member, a parameter, a case), so it is parsed inside the frame that
//! gives the fewest errors.

use std::ops::ControlFlow;

use tree_sitter::Node;

use super::scan::{Piece, Scan};
use super::spec::{Frame, Language, Syntax};
use super::{Lang, Parsed};
use crate::rs::{NodeOrToken, SyntaxKind, SyntaxToken, SyntaxTreeBuilder, WalkEvent};

/// The kinds of a hole `$x:KIND`.
pub const KINDS: &[&str] = &["tt", "ident", "expr", "ty", "pat", "stmt", "item", "path", "block", "literal", "lifetime"];

/// The hole with no name: a run of code.
const RUN: char = '…';

fn word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The length of the word at the start of a text.
fn word_len(text: &str) -> usize {
    text.find(|c| !word(c)).unwrap_or(text.len())
}

/// The length of the hole or the escape that a text starts with, if any.
#[must_use]
pub fn hole_len(text: &str) -> Option<usize> {
    if text.starts_with(RUN) {
        return Some(RUN.len_utf8());
    }
    let rest = text.strip_prefix('$')?;
    if let Some(name) = rest.strip_prefix('$') {
        return Some(2 + word_len(name));
    }
    if let Some(run) = rest.strip_prefix("..") {
        return (!run.starts_with('.')).then(|| 3 + word_len(run));
    }
    if let Some(name) = rest.strip_prefix('{') {
        let len = word_len(name);
        return (len > 0 && name[len..].starts_with('}')).then_some(len + 3);
    }
    let len = word_len(rest);
    let kind = rest[len..].strip_prefix(':').map(|kind| &kind[..word_len(kind)]);
    let kind = kind.filter(|kind| KINDS.contains(kind)).map_or(0, |kind| kind.len() + 1);
    (len > 0).then_some(1 + len + kind)
}

/// The byte range of each hole and each escape of a part. A `$` in a literal or in a comment
/// is text, but the values of a template are code.
#[must_use]
pub fn holes(lang: Lang, part: &str) -> Vec<std::ops::Range<usize>> {
    holes_in(lang, part, (0, part.len()))
}

fn holes_in(lang: Lang, part: &str, (lo, hi): (usize, usize)) -> Vec<std::ops::Range<usize>> {
    let mut scan = Scan::new(lang, &part[..hi], lo);
    let mut found = Vec::new();
    while let Some((start, piece)) = scan.step() {
        match piece {
            Piece::Literal => found.extend(scan.values((start, scan.at)).into_iter().flat_map(|range| holes_in(lang, part, range))),
            Piece::Word | Piece::Punct => {
                if let Some(len) = hole_len(&part[start..hi]) {
                    scan.at = start + len;
                    found.push(start..start + len);
                }
            }
            _ => {}
        }
    }
    found
}

/// The part with a name of the same length in the place of each hole.
pub(super) fn plain(lang: Lang, part: &str) -> String {
    holes(lang, part).into_iter().fold(part.to_string(), |mut text, hole| {
        let name: String = part[hole.clone()]
            .chars()
            .map(|c| if word(c) { c.to_string() } else { "_".repeat(c.len_utf8()) })
            .collect();
        // A name of the grammar starts with a letter or `_`; the `$` gives the `_`.
        text.replace_range(hole, &name);
        text
    })
}

/// Parses a marked part (see [`marks::mark_part`]). The text of the tree is the text of the
/// part, and each hole is its tokens: `$`, `..`, the name, `:`, and the kind.
#[must_use]
pub fn parse(lang: Lang, part: &str) -> Parsed {
    let code = plain(lang, part);
    let (head, tail) = language!(lang, L => <L as Language>::Syntax::frame(lang, &code));
    let parsed = lang.parse(&format!("{head}{code}{tail}"));
    let own = head.len()..head.len() + part.len();
    let mut cut = Cut {
        part,
        holes: holes(lang, part),
        own: own.clone(),
        out: SyntaxTreeBuilder::default(),
    };
    cut.out.start_node(SyntaxKind::SOURCE_FILE);
    parsed.root.preorder_with_tokens().for_each(|event| cut.event(&event));
    cut.out.finish_node();
    Parsed {
        root: cut.out.finish().syntax_node(),
        errors: parsed
            .errors
            .into_iter()
            .map(|(at, message)| (at.clamp(own.start, own.end) - own.start, message))
            .collect(),
    }
}

/// The nodes of a tree, each one before the nodes in it.
pub(super) struct Nodes<'t>(pub(super) Vec<Node<'t>>);

impl<'t> Nodes<'t> {
    pub(super) fn children(node: Node<'t>) -> Vec<Node<'t>> {
        node.children(&mut node.walk()).collect()
    }
}

impl<'t> Iterator for Nodes<'t> {
    type Item = Node<'t>;

    fn next(&mut self) -> Option<Node<'t>> {
        let node = self.0.pop()?;
        self.0.extend(Nodes::children(node).into_iter().rev());
        Some(node)
    }
}

impl Lang {
    /// The frame in which a part parses with the fewest errors.
    pub(super) fn best_frame<'f>(self, frames: impl IntoIterator<Item = &'f Frame>, code: &str) -> Frame {
        let best = frames.into_iter().try_fold((usize::MAX, Frame::default()), |best, frame| {
            match self.cost(&format!("{}{code}{}", frame.0, frame.1)) {
                0 => ControlFlow::Break((0, *frame)),
                cost if cost < best.0 => ControlFlow::Continue((cost, *frame)),
                _ => ControlFlow::Continue(best),
            }
        });
        let (ControlFlow::Break((_, frame)) | ControlFlow::Continue((_, frame))) = best;
        frame
    }

    /// The size of the errors of a text: one for each error node, and the length of its text.
    fn cost(self, text: &str) -> usize {
        let tree = self.tree(text);
        let root = Some(tree.root_node()).filter(Node::has_error);
        let errors = Nodes(root.into_iter().collect()).filter(|node| node.is_error() || node.is_missing());
        errors.map(|node| 1 + node.end_byte() - node.start_byte()).sum()
    }
}

/// The copy of the tree of a framed part that leaves out the frame.
struct Cut<'a> {
    part: &'a str,
    holes: Vec<std::ops::Range<usize>>,
    /// The byte range of the part in the framed text.
    own: std::ops::Range<usize>,
    out: SyntaxTreeBuilder,
}

impl Cut<'_> {
    fn event(&mut self, event: &WalkEvent<NodeOrToken<crate::rs::SyntaxNode, SyntaxToken>>) {
        match event {
            WalkEvent::Enter(NodeOrToken::Node(node)) if self.holds(node) => self.out.start_node(node.kind()),
            WalkEvent::Leave(NodeOrToken::Node(node)) if self.holds(node) => self.out.finish_node(),
            WalkEvent::Enter(NodeOrToken::Token(token)) => self.token(token),
            _ => {}
        }
    }

    /// True for a node of the part itself: a node that holds a token of the frame is a node of
    /// the frame.
    fn holds(&self, node: &crate::rs::SyntaxNode) -> bool {
        let range = node.text_range();
        let (start, end) = (usize::from(range.start()), usize::from(range.end()));
        node.kind() != SyntaxKind::SOURCE_FILE && self.own.start <= start && end <= self.own.end && start < end
    }

    fn token(&mut self, token: &SyntaxToken) {
        let start = usize::from(token.text_range().start()).max(self.own.start);
        let end = usize::from(token.text_range().end()).min(self.own.end);
        if start >= end {
            return;
        }
        let (start, end) = (start - self.own.start, end - self.own.start);
        let inside: Vec<_> = self.holes.iter().filter(|hole| start <= hole.start && hole.end <= end).cloned().collect();
        let last = inside.into_iter().fold(start, |at, hole| {
            self.plain(token.kind(), at..hole.start);
            self.hole(&self.part[hole.clone()]);
            hole.end
        });
        self.plain(token.kind(), last..end);
    }

    /// A token of the part. The spaces at the two ends of a part are no text of an element:
    /// they are the spaces after `{` and before `}` in the intent file.
    fn plain(&mut self, kind: SyntaxKind, range: std::ops::Range<usize>) {
        let text = &self.part[range.clone()];
        let page = kind == super::JSX_TEXT;
        let lead = if page && range.start == 0 {
            text.len() - text.trim_start().len()
        } else {
            0
        };
        let rest = &text[lead..];
        let tail = if page && range.end == self.part.len() {
            rest.trim_end().len()
        } else {
            rest.len()
        };
        let pieces = [
            (SyntaxKind::WHITESPACE, &text[..lead]),
            (kind, &rest[..tail]),
            (SyntaxKind::WHITESPACE, &rest[tail..]),
        ];
        pieces
            .into_iter()
            .filter(|(_, piece)| !piece.is_empty())
            .for_each(|(kind, piece)| self.out.token(kind, piece));
    }

    /// The tokens of a hole or an escape. A `…` is no token of a language, as in the tree of Rust.
    fn hole(&mut self, text: &str) {
        let mut rest = text;
        while let Some(first) = rest.chars().next() {
            let (kind, len) = match first {
                '$' => (SyntaxKind::DOLLAR, 1),
                '.' => (SyntaxKind::DOT2, 2),
                '{' => (SyntaxKind::L_CURLY, 1),
                '}' => (SyntaxKind::R_CURLY, 1),
                ':' => (SyntaxKind::COLON, 1),
                RUN => (SyntaxKind::ERROR, RUN.len_utf8()),
                _ => (SyntaxKind::IDENT, word_len(rest)),
            };
            self.out.token(kind, &rest[..len]);
            rest = &rest[len..];
        }
    }
}
