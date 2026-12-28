//! The box of a loop, and the box of a block with a head: `try` with its handlers, and `with`.

use semilla_syntax::rs::{Direction, SyntaxKind, SyntaxNode, TextRange, TextSize};

use super::boxes::Boxes;
use super::code::Code;
use super::source::{NodeExt as _, Part};
use super::{BoxKind, Exit, FlowBox, Lane};

/// The place of a block in a scope.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Place {
    First,
    Handler,
    /// The block runs after the first block, when no handler runs.
    Else,
    /// The block always runs.
    Last,
}

impl Place {
    fn of(part: &SyntaxNode) -> Place {
        let before = part.siblings_with_tokens(Direction::Prev).skip(1);
        let mut before = before.filter(|kid| !kid.kind().is_trivia() && kid.kind() != SyntaxKind::COLON);
        match part.kind() {
            SyntaxKind::MATCH_ARM => Place::Handler,
            _ if before.next().is_some_and(|word| word.kind() == SyntaxKind::ELSE_KW) => Place::Else,
            _ if before.any(|kid| kid.kind() == SyntaxKind::TRY_KW) => Place::Last,
            _ => Place::First,
        }
    }

    /// The word `else` says nothing about a `try`.
    fn label(self) -> &'static str {
        match self {
            Place::Else => "no error",
            Place::First | Place::Handler | Place::Last => "",
        }
    }

    /// True when no path of the lanes goes to the box after them.
    fn all_leave(lanes: &[(Place, Lane)]) -> bool {
        let one_ends = |place: Place| lanes.iter().any(|(own, lane)| *own == place && lane.ends);
        let mut handlers = lanes.iter().filter(|(place, _)| *place == Place::Handler);
        one_ends(Place::Last) || (one_ends(Place::First) || one_ends(Place::Else)) && handlers.all(|(_, lane)| lane.ends)
    }
}

impl Code<'_> {
    /// True for a loop that only a `break` leaves: it has no condition, or its condition is a
    /// constant.
    fn is_endless(node: &SyntaxNode, body: &SyntaxNode) -> bool {
        let is_constant = |value: &SyntaxNode| value.has(SyntaxKind::TRUE_KW) || value.has(SyntaxKind::INT_NUMBER);
        let mut parts = node.children().filter(|kid| kid != body && kid.kind() != SyntaxKind::LABEL);
        parts.all(|part| part.kind() == SyntaxKind::LITERAL && is_constant(&part))
    }
}

impl Boxes<'_> {
    pub(super) fn loop_box(&mut self, node: &SyntaxNode, start: TextSize) -> Option<FlowBox> {
        let body = Code::body(node)?;
        let source = &self.code.source;
        let inside = source.inside(&body);
        // The value before the body: the condition of a `while`, or the iterator of a `for`.
        let value = body.prev_sibling().filter(|value| value.kind() != SyntaxKind::LABEL);
        let other = node.place_of(SyntaxKind::ELSE_KW);
        let end = other.map_or(node.text_range().end(), TextRange::start);
        // The condition of a `do` loop.
        let tail = source.tail(Part::new(source.past(&body), end));
        let head = self.head(Part::new(start, inside.start), value);
        let lane = Lane {
            tail,
            ..Lane::new("", Vec::new(), self.block(&body))
        };
        // The `else` of a loop runs when no `break` leaves the loop.
        let last = node.last_child().filter(|_| other.is_some());
        let other = last.map(|last| Lane::new("no break", Vec::new(), self.block(&last)));
        Some(FlowBox {
            exit: if Code::is_endless(node, &body) { Exit::Leaves } else { Exit::Next },
            ..head.into_box(BoxKind::Loop, [lane].into_iter().chain(other).collect())
        })
    }

    /// The first lane is the block. Each handler and each block after it has a lane with its head.
    pub(super) fn scope_box(&mut self, node: &SyntaxNode, start: TextSize) -> Option<FlowBox> {
        let mut at = start;
        let lanes = Code::scope_parts(node).into_iter().filter_map(|part| {
            let block = if part.kind() == SyntaxKind::MATCH_ARM {
                Code::body(&part)?
            } else {
                part.clone()
            };
            let inside = self.code.source.inside(&block);
            let head = self.code.source.span(Part::new(at, inside.start));
            at = self.code.source.past(&block);
            let place = Place::of(&part);
            Some((place, Lane::new(place.label(), vec![head], self.block(&block))))
        });
        let lanes: Vec<(Place, Lane)> = lanes.collect();
        let exit = if Place::all_leave(&lanes) { Exit::Leaves } else { Exit::Next };
        let mut lanes: Vec<Lane> = lanes.into_iter().map(|(_, lane)| lane).collect();
        let head = std::mem::take(&mut lanes.first_mut()?.head);
        Some(FlowBox {
            exit,
            ..FlowBox::new(BoxKind::Scope, head, lanes)
        })
    }
}
