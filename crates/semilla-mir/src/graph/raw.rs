//! The raw form of the blocks of a body: a pass to the next block, a dead end, or a point with
//! its edges.

use std::collections::{BTreeMap, HashMap};

use rustc_public::mir::{AssertMessage, Body, Operand, TerminatorKind};
use rustc_span::Span;

use super::{
    Graph, Hir, Point, RESUME, Raw, Target, YIELD, array, assert_kind, callee_text, condition_text, drop_text, place, source_text, switch_labels,
};
/// The desugaring expansion of a raw point: the group, the call site, and the kind.
pub(super) type Group = (rustc_span::ExpnId, Span, rustc_span::DesugaringKind);

/// R76.2-2: the expansions with a raw point of each group, and the call site that holds the
/// call site of each one.
pub(super) type Parts = HashMap<rustc_span::ExpnId, (Vec<rustc_span::ExpnId>, Span)>;

/// The inputs of the raw form of the blocks of one body: the body and its tables.
pub(super) struct BodyReader<'a, 'tcx> {
    pub(super) tcx: rustc_middle::ty::TyCtxt<'tcx>,
    pub(super) typing: Option<rustc_middle::ty::TypingEnv<'tcx>>,
    pub(super) body: &'a Body,
    pub(super) discriminants: &'a HashMap<usize, Vec<(u128, String)>>,
    pub(super) lets: &'a HashMap<Span, String>,
    pub(super) consts: &'a crate::consts::Consts,
    pub(super) drops: bool,
}

impl BodyReader<'_, '_> {
    /// The raw form of each block, the desugaring expansion of each raw point, and the parts of
    /// each group.
    pub(super) fn read_blocks(&self, hir: &Hir, yields: &BTreeMap<usize, usize>, graph: &mut Graph) -> (Vec<Raw>, Vec<Option<Group>>, Parts) {
        let tcx = self.tcx;
        let blocks = self.body.blocks.len();
        let mut raws: Vec<Raw> = Vec::with_capacity(blocks);
        let mut groups: Vec<Option<Group>> = Vec::with_capacity(blocks);
        let mut parts: Parts = HashMap::new();
        for (index, block) in self.body.blocks.iter().enumerate() {
            let span = rustc_public::rustc_internal::internal(tcx, block.terminator.source_info.span);
            // R76.2-1: a suspension of a coroutine is a point: the code goes out and back.
            let raw = match yields.get(&index) {
                Some(resume) => {
                    let (tokens, call) = place(tcx, span, &mut graph.f);
                    Raw::Point(
                        Box::new(Point {
                            k: YIELD.into(),
                            t: source_text(tcx, span),
                            m: None,
                            r: tokens.map(array),
                            c: call.map(array),
                            x: Vec::new(),
                            v: None,
                            s: Some(span),
                        }),
                        vec![(RESUME.to_string(), Target::Block(*resume))],
                    )
                }
                None => self.raw(&block.terminator.kind, span, graph),
            };
            // R76.2-2: the expansions of one desugared construct are one group (`Hir::parts`).
            // [R125-1] A drop is never a part of a construct: the drop of the loop variable and of
            // the loop iterator of a `for` has the span of the desugaring, and it stays a point of
            // its own, so a loop that comes or goes shows its drops.
            let group = match (&raw, span.desugaring_kind()) {
                (Raw::Point(point, _), Some(kind)) if point.k != "drop" => Some(hir.group_of(&mut parts, span, kind)),
                _ => None,
            };
            raws.push(raw);
            groups.push(group);
        }
        (raws, groups, parts)
    }

    /// A point of the kind `k` with the text `t` at the span of the terminator.
    fn point(&self, k: &str, t: String, m: Option<&'static str>, span: Span, graph: &mut Graph) -> Point {
        let (tokens, call) = place(self.tcx, span, &mut graph.f);
        Point {
            k: k.to_string(),
            t,
            m,
            r: tokens.map(array),
            c: call.map(array),
            x: Vec::new(),
            v: None,
            s: Some(span),
        }
    }

    /// The raw form of a block.
    fn raw(&self, kind: &TerminatorKind, span: Span, graph: &mut Graph) -> Raw {
        match kind {
            TerminatorKind::Goto { target } => Raw::Pass(*target),
            // [R100.6-1] A drop of a value with drop glue is a point (design 100; R60.2-4 before
            // batch 15c2). The MIR of the driver is after the drop elaboration, so each `Drop` that is
            // left runs the drop glue of its value. Its text is the name of the variable (when the
            // debug data has one) and the type of the place.
            TerminatorKind::Drop { target, .. } if !self.drops => Raw::Pass(*target),
            TerminatorKind::Drop { place, target, .. } => {
                let mut found = self.point("drop", drop_text(self.tcx, self.body, place), None, span, graph);
                found.x = self.glue_parts(place);
                Raw::Point(Box::new(found), vec![(String::new(), Target::Block(*target))])
            }
            TerminatorKind::Resume | TerminatorKind::Abort | TerminatorKind::Unreachable => Raw::End,
            TerminatorKind::Return => Raw::Point(Box::new(self.point("return", String::new(), None, span, graph)), Vec::new()),
            TerminatorKind::SwitchInt { discr, targets } => self.switch(discr, targets, span, graph),
            TerminatorKind::Assert {
                cond, expected, msg, target, ..
            } => self.check(cond, *expected, msg, *target, span, graph),
            TerminatorKind::Call { func, target, .. } => self.call(func, *target, span, graph),
            TerminatorKind::InlineAsm { destination, .. } => match destination {
                Some(target) => Raw::Point(
                    Box::new(self.point("call", "asm!".into(), None, span, graph)),
                    vec![("return".into(), Target::Block(*target))],
                ),
                None => Raw::Point(Box::new(self.point("panic", "asm!".into(), None, span, graph)), Vec::new()),
            },
        }
    }

    /// [R125-3] The parts of the drop glue of the value of a place (`glue.rs`).
    fn glue_parts(&self, place: &rustc_public::mir::Place) -> Vec<String> {
        let (Some(typing), Ok(ty)) = (self.typing, place.ty(self.body.locals())) else {
            return Vec::new();
        };
        let ty = rustc_public::rustc_internal::internal(self.tcx, ty);
        super::glue::Glue { tcx: self.tcx, typing }.parts(ty)
    }

    /// The raw form of a `SwitchInt` terminator.
    fn switch(&self, discr: &Operand, targets: &rustc_public::mir::SwitchTargets, span: Span, graph: &mut Graph) -> Raw {
        // A branch on a known value follows the one arrow that the value selects (design
        // 61, A1).
        if let Some(crate::consts::Val::Bits { v, .. }) = self.consts.operand(discr) {
            graph.n.folded_branches += 1;
            return Raw::Pass(
                targets
                    .branches()
                    .find(|(value, _)| *value == v)
                    .map_or(targets.otherwise(), |(_, target)| target),
            );
        }
        let text = self.lets.get(&span).cloned().unwrap_or_else(|| condition_text(self.tcx, span));
        let labels = switch_labels(
            self.body,
            discr,
            &targets.branches().map(|(value, _)| value).collect::<Vec<_>>(),
            self.discriminants,
        );
        let mut edges: Vec<(String, Target)> = targets
            .branches()
            .zip(labels.0)
            .map(|((_, target), label)| (label, Target::Block(target)))
            .collect();
        edges.push((labels.1, Target::Block(targets.otherwise())));
        let mut found = self.point("branch", text, None, span, graph);
        found.v = self.consts.switch_key(self.body, discr);
        Raw::Point(Box::new(found), edges)
    }

    /// The raw form of an `Assert` terminator.
    fn check(&self, cond: &Operand, expected: bool, msg: &AssertMessage, target: usize, span: Span, graph: &mut Graph) -> Raw {
        // A check whose condition is a known value that passes can never fail: it is not a
        // point, and its panic is not a point (design 61, A1). A check that always fails
        // stays a point.
        if let Some(crate::consts::Val::Bits { v, .. }) = self.consts.operand(cond)
            && (v == 1) == expected
        {
            graph.n.folded_checks += 1;
            return Raw::Pass(target);
        }
        let snippet = source_text(self.tcx, span);
        let text = if snippet.is_empty() {
            assert_kind(msg).to_string()
        } else {
            format!("{}: {snippet}", assert_kind(msg))
        };
        let mut found = self.point("check", text, None, span, graph);
        let consts = self.consts;
        found.v = match msg {
            AssertMessage::Overflow(op, left, right) => consts.key(&format!("{op:?}"), &[left, right]),
            AssertMessage::OverflowNeg(value) => consts.key("Neg", &[value]),
            AssertMessage::DivisionByZero(value) => consts.key("DivZero", &[value]),
            AssertMessage::RemainderByZero(value) => consts.key("RemZero", &[value]),
            AssertMessage::BoundsCheck { len, index } => consts.key("Bounds", &[len, index]),
            _ => None,
        };
        Raw::Point(Box::new(found), vec![("ok".into(), Target::Block(target)), ("fail".into(), Target::Fail)])
    }

    /// The raw form of a `Call` terminator.
    fn call(&self, func: &Operand, target: Option<usize>, span: Span, graph: &mut Graph) -> Raw {
        if crate::is_opaque_wrap(func) {
            return match target {
                Some(target) => Raw::Pass(target),
                None => Raw::End,
            };
        }
        let (text, mark) = callee_text(self.tcx, self.typing, self.body, func, span);
        match target {
            Some(target) => Raw::Point(
                Box::new(self.point("call", text, mark, span, graph)),
                vec![("return".into(), Target::Block(target))],
            ),
            None => Raw::Point(Box::new(self.point("panic", text, mark, span, graph)), Vec::new()),
        }
    }
}

impl Hir {
    /// R76.2-2: the group of a raw point of a desugaring expansion. `parts` gets the expansion,
    /// and its call site grows to hold the call site of the point.
    fn group_of(&self, parts: &mut Parts, span: Span, kind: rustc_span::DesugaringKind) -> Group {
        let expn = span.ctxt().outer_expn();
        let call_site = span.ctxt().outer_expn_data().call_site;
        let group = self.parts.get(&expn).copied().unwrap_or(expn);
        let entry = parts.entry(group).or_insert_with(|| (Vec::new(), call_site));
        if !entry.0.contains(&expn) {
            entry.0.push(expn);
            entry.1 = if entry.1.contains(call_site) {
                entry.1
            } else if call_site.contains(entry.1) {
                call_site
            } else {
                entry.1.to(call_site)
            };
        }
        (group, call_site, kind)
    }
}

impl Raw {
    /// The blocks that the normal edges of a block lead to.
    pub(super) fn successors(&self) -> Vec<usize> {
        match self {
            Raw::Pass(next) => vec![*next],
            Raw::End => Vec::new(),
            Raw::Point(_, edges) => edges
                .iter()
                .filter_map(|(_, target)| match target {
                    Target::Block(block) => Some(*block),
                    Target::Fail => None,
                })
                .collect(),
        }
    }
}
