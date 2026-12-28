//! The box of a `match` or of a `switch`, with one lane for each case.
//!
//! In some languages a case runs on into the next case, and `break` leaves the switch. The lane of
//! such a case says so, because the page draws the ways between the lanes.

use semilla_syntax::lang::Falls;
use semilla_syntax::rs::{AstNode as _, SyntaxKind, SyntaxNode, TextRange, TextSize, ast};

use super::boxes::Boxes;
use super::code::Code;
use super::marks::Mark;
use super::source::{NodeExt as _, Part};
use super::{BoxKind, Exit, FlowBox, Lane};

impl Code<'_> {
    /// The switch that a `break` leaves. `None` for a `break` that leaves a loop.
    fn switch_of(&self, node: &SyntaxNode) -> Option<SyntaxNode> {
        let is_break = node.kind() == SyntaxKind::BREAK_EXPR && (node.has(SyntaxKind::BREAK_KW) || node.has(SyntaxKind::YIELD_KW));
        if !is_break || node.has(SyntaxKind::LIFETIME) || !self.lang.flow().cases.breaks {
            return None;
        }
        let around = node.ancestors().skip(1).find(|around| {
            matches!(
                around.kind(),
                SyntaxKind::MATCH_EXPR
                    | SyntaxKind::FOR_EXPR
                    | SyntaxKind::WHILE_EXPR
                    | SyntaxKind::LOOP_EXPR
                    | SyntaxKind::CLOSURE_EXPR
                    | SyntaxKind::FN
            )
        });
        around.filter(|around| around.kind() == SyntaxKind::MATCH_EXPR)
    }

    /// True for the word that runs on into the next case.
    pub(super) fn is_fall(&self, value: &SyntaxNode) -> bool {
        let first = || value.first_token().map(|token| token.text().to_string());
        matches!(self.lang.flow().cases.falls, Falls::Word(word) if first().as_deref() == Some(word))
    }

    /// True when a case that goes on runs into the next case.
    fn falls(&self, arm: &SyntaxNode, body: &SyntaxNode) -> bool {
        match self.lang.flow().cases.falls {
            Falls::Never => false,
            Falls::Word(_) => Self::last_statement(body).is_some_and(|last| self.is_fall(&last)),
            Falls::Always => arm.has(SyntaxKind::COLON),
        }
    }

    /// The last statement of a block with no braces, or the body itself.
    fn last_statement(body: &SyntaxNode) -> Option<SyntaxNode> {
        let list = body.kid(SyntaxKind::STMT_LIST).filter(|list| !list.has(SyntaxKind::L_CURLY));
        list.map_or_else(|| Some(body.clone()), |list| list.last_child())
    }

    /// The block that is the only statement of a case: `case 1: { … }`.
    fn only_block(body: &SyntaxNode) -> Option<SyntaxNode> {
        let last = Self::last_statement(body).filter(|last| last != body && last.prev_sibling().is_none())?;
        last.kid(SyntaxKind::BLOCK_EXPR).filter(|block| !Self::is_scope(block))
    }

    /// True when one of the cases always runs: a `switch` with no `default` can run none.
    fn is_total(&self, node: &SyntaxNode, arms: &SyntaxNode) -> bool {
        let word = node.place_of(SyntaxKind::MATCH_KW).map(|word| self.source.text(word));
        let is_value = node.parent().is_none_or(|parent| parent.kind() != SyntaxKind::EXPR_STMT);
        let is_default = |arm: SyntaxNode| arm.has(SyntaxKind::WILDCARD_PAT) && !arm.has(SyntaxKind::MATCH_GUARD);
        is_value || word == self.lang.flow().cases.total || arms.children().any(is_default)
    }
}

impl Boxes<'_> {
    pub(super) fn match_box(&mut self, node: &SyntaxNode, start: TextSize) -> Option<FlowBox> {
        let arms = node.kid(SyntaxKind::MATCH_ARM_LIST)?;
        self.marks.set(node.place_of(SyntaxKind::MATCH_KW), &Mark::Match);
        let mut rest = self.code.source.inside(&arms);
        let head = self.head(Part::new(start, rest.start), arms.prev_sibling());
        let mut lanes: Vec<Lane> = arms
            .children()
            .filter_map(ast::MatchArm::cast)
            .filter_map(|arm| {
                let (lane, end) = self.case(&arm, rest)?;
                rest.start = end;
                Some(lane)
            })
            .collect();
        Self::connect(&mut lanes);
        let source = &self.code.source;
        let text = Some(rest).filter(|rest| !source.is_blank(*rest));
        lanes.extend(text.map(|text| Lane::new("", vec![source.span(text)], Vec::new())));
        if lanes.iter().all(|lane| lane.ends) && !self.code.is_total(node, &arms) {
            lanes.push(Lane::new("no case", Vec::new(), Vec::new()));
        }
        Some(head.into_box(BoxKind::Match, lanes))
    }

    /// A lane that runs on ends when the next lane ends. The last lane has no next lane.
    fn connect(lanes: &mut [Lane]) {
        let mut next = None;
        for lane in lanes.iter_mut().rev() {
            lane.falls &= next.is_some();
            lane.ends |= lane.falls && next == Some(true);
            next = Some(lane.ends);
        }
    }

    /// The lane of a case and its end. The case starts at the start of the part, with the
    /// comments above it.
    fn case(&mut self, arm: &ast::MatchArm, part: Part) -> Option<(Lane, TextSize)> {
        let (code, arm) = (self.code, arm.syntax());
        let body = arm
            .last_child()
            .filter(|body| ast::Expr::can_cast(body.kind()) && !body.text_range().is_empty())?;
        let body = Code::only_block(&body).unwrap_or(body);
        let end = code.source.end(arm);
        let note = code.source.line_note(Part::new(end, part.end));
        let has_box = code.is_open(&body) || !self.controls.within(&body).is_empty();
        let (inner, boxes) = if has_box {
            self.body(&body)
        } else {
            (Part::new(note, note), Vec::new())
        };
        let head = code.source.span(Part::new(part.start, inner.start));
        let last = if boxes.is_empty() { note } else { end };
        let lane = Lane::new("", vec![head], boxes);
        let exit = || Code::last_statement(&body).map_or(Exit::Next, |last| self.exit_of(&last));
        let is_done = lane.ends || !has_box && exit() != Exit::Next;
        let switch = arm.parent().and_then(|arms| arms.parent());
        let breaks = body
            .descendants()
            .any(|part| code.switch_of(&part).is_some_and(|own| Some(own) == switch));
        let lane = Lane {
            ends: is_done && !breaks,
            falls: !is_done && code.falls(arm, &body),
            ..lane
        };
        Some((lane, last))
    }

    /// Marks each `break` of the function that leaves a switch: the page draws no way out of the loop
    /// around it.
    pub(super) fn breaks(&mut self, function: &SyntaxNode) {
        let breaks = function.descendants().filter(|node| self.code.switch_of(node).is_some());
        let words: Vec<TextRange> = breaks.filter_map(|node| node.place_of(SyntaxKind::BREAK_KW)).collect();
        self.marks.set(words, &Mark::CaseEnd);
    }
}
