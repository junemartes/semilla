//! The box of a decision, a closure, or an inner function, with its lanes.

use std::iter;

use semilla_syntax::lang::Reading;
use semilla_syntax::rs::{AstNode as _, SyntaxKind, SyntaxNode, TextRange, TextSize, ast};

use super::boxes::Boxes;
use super::code::Code;
use super::controls::Controls;
use super::marks::Mark;
use super::source::{NodeExt as _, Part};
use super::{BoxKind, FlowBox, HeadChain, Lane, Span};

/// The text of a head and the chains in it.
pub(super) struct Head {
    text: Vec<Span>,
    chains: Vec<HeadChain>,
}

impl Head {
    pub(super) fn into_box(self, kind: BoxKind, lanes: Vec<Lane>) -> FlowBox {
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
            _ if Code::is_scope(node) => self.scope_box(node, start),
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
    pub(super) fn head(&mut self, part: Part, value: Option<SyntaxNode>) -> Head {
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
            let before = self.code.source.inside(&Code::then(&pair[0])?);
            let (head, boxes) = self.branch(&pair[1], before.end)?;
            Some(head.into_lane("else if", boxes))
        }));
        lanes.extend(branches.last().and_then(|last| self.else_lane(last)));
        // The directive `#endif` is after the last block.
        let last = branches.last().and_then(|last| Code::otherwise(last).or_else(|| Code::then(last)));
        if let (Some(lane), Some(last)) = (lanes.last_mut(), last) {
            let source = &self.code.source;
            lane.tail = source.tail(Part::new(source.past(&last), node.text_range().end()));
        }
        Some(head.into_box(BoxKind::If, lanes))
    }

    /// The lane of the last `else`. The label shows the word, so the head has only other text: a
    /// comment, or the row of the word when no brace is on it.
    fn else_lane(&mut self, branch: &SyntaxNode) -> Option<Lane> {
        let source = &self.code.source;
        let block = Code::otherwise(branch)?;
        let part = Part::new(source.inside(&Code::then(branch)?).end, source.inside(&block).start);
        let is_frame = source.dense(TextRange::new(part.start, part.end)) == "}else{";
        let head = (!is_frame).then(|| source.span(part));
        Some(Lane::new("else", head.into_iter().collect(), self.block(&block)))
    }

    /// The question of one `if`, and the boxes of its first block.
    fn branch(&mut self, node: &SyntaxNode, start: TextSize) -> Option<(Head, Vec<FlowBox>)> {
        let then = Code::then(node)?;
        let end = self.code.source.inside(&then).start;
        Some((self.head(Part::new(start, end), then.prev_sibling()), self.block(&then)))
    }

    /// `let P = value else { … }` is a decision with one lane.
    fn let_else_box(&mut self, node: &SyntaxNode, start: TextSize) -> Option<FlowBox> {
        let other = node.kid(SyntaxKind::LET_ELSE)?.kid(SyntaxKind::BLOCK_EXPR)?;
        let end = self.code.source.inside(&other).start;
        let value = node.children().filter(|kid| kid.kind() != SyntaxKind::LET_ELSE).last();
        let head = self.head(Part::new(start, end), value);
        Some(head.into_box(BoxKind::If, vec![Lane::new("no match", Vec::new(), self.block(&other))]))
    }

    /// The boxes of the body of a closure or of a case, and their part of the text.
    pub(super) fn body(&mut self, body: &SyntaxNode) -> (Part, Vec<FlowBox>) {
        if self.code.is_open(body) {
            (self.code.source.inside(body), self.block(body))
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
        let body = Code::closure_body(&ast::ClosureExpr::cast(node.clone())?)?;
        self.boxed.insert(node.clone());
        let (inner, boxes) = self.body(&body);
        let head = self.code.source.span(Part::new(start, inner.start));
        let lane = Lane {
            ends: kind == BoxKind::Closure,
            ..Lane::new("", Vec::new(), boxes)
        };
        Some(FlowBox::new(kind, vec![head], vec![lane]))
    }

    fn inner_function_box(&mut self, node: &SyntaxNode, start: TextSize) -> Option<FlowBox> {
        let body = Code::body(node)?;
        self.boxed.insert(node.clone());
        // An inner function of Python or JavaScript also has its own card.
        let word = node.place_of(SyntaxKind::FN_KW).filter(|_| self.code.lang.reading() == Reading::Signs);
        self.marks.set(word, &Mark::InnerFunction);
        let end = self.code.source.inside(&body).start;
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
}
