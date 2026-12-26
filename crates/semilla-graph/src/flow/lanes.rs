//! The box of each kind of control expression, with its lanes.

use std::iter;

use semilla_syntax::rs::{AstNode as _, SyntaxKind, SyntaxNode, TextRange, TextSize, ast};

use super::boxes::Boxes;
use super::code::Code;
use super::controls::Controls;
use super::marks::Mark;
use super::source::{NodeExt as _, Part};
use super::{BoxKind, Exit, FlowBox, HeadChain, Lane, Span};

/// The text of a head and the chains in it.
struct Head {
    text: Vec<Span>,
    chains: Vec<HeadChain>,
}

impl Head {
    fn into_box(self, kind: BoxKind, lanes: Vec<Lane>) -> FlowBox {
        FlowBox {
            chains: self.chains,
            ..FlowBox::new(kind, self.text, lanes)
        }
    }

    fn into_lane(self, label: &str, boxes: Vec<FlowBox>) -> Lane {
        Lane {
            chains: self.chains,
            ..Lane::new(label, self.text, boxes)
        }
    }
}

impl Boxes<'_> {
    /// The box of a control expression. Its head goes from `start` to the opening brace. A
    /// control expression with no block, in code with an error, has no box.
    pub(super) fn control_box(&mut self, node: &SyntaxNode, start: TextSize) -> Option<FlowBox> {
        match node.kind() {
            _ if Controls::is_link(node) => Some(self.chain_box(node, start)),
            SyntaxKind::IF_EXPR => self.if_box(node, start),
            SyntaxKind::MATCH_EXPR => self.match_box(node, start),
            SyntaxKind::FN => self.inner_function_box(node, start),
            SyntaxKind::CLOSURE_EXPR => self.closure_box(node, start, BoxKind::Closure),
            SyntaxKind::LET_STMT => match Code::named_closure(node) {
                Some(closure) => self.closure_box(closure.syntax(), start, BoxKind::Definition),
                None => self.let_else_box(node, start),
            },
            _ => self.loop_box(node, start),
        }
    }

    /// The text of a head, and the chains in it: each `&&` part of a condition can be a chain.
    fn head(&mut self, part: Part, value: Option<SyntaxNode>) -> Head {
        let operands: Vec<SyntaxNode> = value.map_or_else(Vec::new, |value| value.operands());
        let controls = operands.iter().flat_map(|operand| self.controls.within(&Self::compared(operand)));
        let chains: Vec<SyntaxNode> = controls.filter(Controls::is_link).collect();
        let starts = iter::once(part.start).chain(chains.iter().map(|chain| chain.text_range().end()));
        let last = Part::new(chains.last().map_or(part.start, |chain| chain.text_range().end()), part.end);
        let made: Vec<FlowBox> = chains.iter().zip(starts).map(|(chain, start)| self.chain_box(chain, start)).collect();
        let (mut texts, calls): (Vec<_>, Vec<_>) = made.into_iter().map(|made| (made.head, made.lanes)).unzip();
        texts.push(vec![self.code.source.span(last)]);
        let mut texts = texts.into_iter();
        Head {
            text: texts.next().unwrap_or_default(),
            chains: calls.into_iter().zip(texts).map(|(calls, after)| HeadChain { calls, after }).collect(),
        }
    }

    /// The value of `let P = value`, or the operand.
    fn compared(operand: &SyntaxNode) -> SyntaxNode {
        let value = operand.last_child().filter(|_| operand.kind() == SyntaxKind::LET_EXPR);
        value.unwrap_or_else(|| operand.clone())
    }

    fn if_box(&mut self, node: &SyntaxNode, start: TextSize) -> Option<FlowBox> {
        let (head, boxes) = self.branch(node, start)?;
        let mut lanes = vec![Lane::new("yes", Vec::new(), boxes)];
        let branches: Vec<SyntaxNode> = Code::branches(node).collect();
        lanes.extend(branches.windows(2).filter_map(|pair| {
            let [_, brace] = Code::blocks(&pair[0]).next()?.braces();
            let (head, boxes) = self.branch(&pair[1], brace.start())?;
            Some(head.into_lane("else if", boxes))
        }));
        let other = branches.last().and_then(|branch| Code::blocks(branch).nth(1));
        lanes.extend(other.map(|block| Lane::new("else", Vec::new(), self.block(&block))));
        Some(head.into_box(BoxKind::If, lanes))
    }

    /// The question of one `if`, and the boxes of its first block.
    fn branch(&mut self, node: &SyntaxNode, start: TextSize) -> Option<(Head, Vec<FlowBox>)> {
        let then = Code::blocks(node).next()?;
        let end = then.inside().start;
        Some((self.head(Part::new(start, end), node.first_child()), self.block(&then)))
    }

    /// `let P = value else { … }` is a decision with one lane.
    fn let_else_box(&mut self, node: &SyntaxNode, start: TextSize) -> Option<FlowBox> {
        let other = node.kid(SyntaxKind::LET_ELSE)?.kid(SyntaxKind::BLOCK_EXPR)?;
        let end = other.inside().start;
        let value = node.children().filter(|kid| kid.kind() != SyntaxKind::LET_ELSE).last();
        let head = self.head(Part::new(start, end), value);
        Some(head.into_box(BoxKind::If, vec![Lane::new("no match", Vec::new(), self.block(&other))]))
    }

    fn match_box(&mut self, node: &SyntaxNode, start: TextSize) -> Option<FlowBox> {
        let arms = node.kid(SyntaxKind::MATCH_ARM_LIST)?;
        self.marks.set(node.place_of(SyntaxKind::MATCH_KW), &Mark::Match);
        let mut rest = arms.inside();
        let head = self.head(Part::new(start, rest.start), node.first_child());
        let mut lanes: Vec<Lane> = arms
            .children()
            .filter_map(ast::MatchArm::cast)
            .filter_map(|arm| {
                let (lane, end) = self.case(&arm, rest)?;
                rest.start = end;
                Some(lane)
            })
            .collect();
        let source = &self.code.source;
        let text = Some(rest).filter(|rest| !source.text(*rest).trim_ascii().is_empty());
        lanes.extend(text.map(|text| Lane::new("", vec![source.span(text)], Vec::new())));
        Some(head.into_box(BoxKind::Match, lanes))
    }

    /// The lane of a case and its end. The case starts at the start of the part, with the
    /// comments above it.
    fn case(&mut self, arm: &ast::MatchArm, part: Part) -> Option<(Lane, TextSize)> {
        let body = arm.expr()?.syntax().clone();
        let end = arm.syntax().text_range().end();
        let note = self.code.source.line_note(Part::new(end, part.end));
        let has_box = self.code.is_open(&body) || !self.controls.within(&body).is_empty();
        let (inner, boxes) = if has_box {
            self.body(&body)
        } else {
            (Part::new(note, note), Vec::new())
        };
        let head = self.code.source.span(Part::new(part.start, inner.start));
        let last = if boxes.is_empty() { note } else { end };
        let lane = Lane::new("", vec![head], boxes);
        let ends = lane.ends || !has_box && Self::exit_of(&body) != Exit::Next;
        Some((Lane { ends, ..lane }, last))
    }

    /// The boxes of the body of a closure or of a case, and their part of the text.
    pub(super) fn body(&mut self, body: &SyntaxNode) -> (Part, Vec<FlowBox>) {
        if self.code.is_open(body) {
            (body.inside(), self.block(body))
        } else {
            self.values(std::slice::from_ref(body))
        }
    }

    /// The boxes of values that follow each other, and their part of the text.
    pub(super) fn values(&mut self, values: &[SyntaxNode]) -> (Part, Vec<FlowBox>) {
        let ranges = values.iter().map(SyntaxNode::text_range);
        let part = ranges.reduce(TextRange::cover).unwrap_or_default().into();
        (part, self.run(values, part))
    }

    fn closure_box(&mut self, node: &SyntaxNode, start: TextSize, kind: BoxKind) -> Option<FlowBox> {
        let body = ast::ClosureExpr::cast(node.clone())?.body()?;
        self.boxed.insert(node.clone());
        let (inner, boxes) = self.body(body.syntax());
        let head = self.code.source.span(Part::new(start, inner.start));
        let lane = Lane {
            ends: kind == BoxKind::Closure,
            ..Lane::new("", Vec::new(), boxes)
        };
        Some(FlowBox::new(kind, vec![head], vec![lane]))
    }

    fn inner_function_box(&mut self, node: &SyntaxNode, start: TextSize) -> Option<FlowBox> {
        let body = node.kid(SyntaxKind::BLOCK_EXPR)?;
        self.boxed.insert(node.clone());
        self.marks.set(node.place_of(SyntaxKind::FN_KW), &Mark::InnerFunction);
        let end = body.inside().start;
        let lane = Lane {
            ends: false,
            ..Lane::new("", Vec::new(), self.block(&body))
        };
        Some(FlowBox::new(
            BoxKind::Definition,
            vec![self.code.source.span(Part::new(start, end))],
            vec![lane],
        ))
    }

    fn loop_box(&mut self, node: &SyntaxNode, start: TextSize) -> Option<FlowBox> {
        let body = node.kid(SyntaxKind::BLOCK_EXPR)?;
        let end = body.inside().start;
        let parts: Vec<SyntaxNode> = node.children().filter(|kid| kid.kind() != SyntaxKind::LABEL).collect();
        // The value before the body: the condition of a `while`, or the iterator of a `for`.
        let value = parts.into_iter().rev().nth(1);
        let head = self.head(Part::new(start, end), value);
        Some(head.into_box(BoxKind::Loop, vec![Lane::new("", Vec::new(), self.block(&body))]))
    }
}
