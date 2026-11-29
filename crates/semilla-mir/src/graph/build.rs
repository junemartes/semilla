//! The build of the graph of one body: the raw form of each block, the walk from the entry, the
//! points, and the arrows.

use std::collections::{BTreeMap, HashMap};

use rustc_public::mir::{Body, TerminatorKind, UnwindAction};

use super::raw::{BodyReader, Group, Parts};
use super::{
    Graph, Hir, Point, Raw, Target, YIELD, add_callee, arm_roles, array, back_edge_span, body_place, check_kind, construct_name, discriminant_tables,
    head_span, last_segment, loop_keyword, merge_macro_exits, place, point_text,
};

/// An arrow: the index of the first point, the index of the second point, the label.
type Arrow = (u32, u32, String);

/// `drops`: [R100.6-1] a `Drop` terminator is a point. A coroutine body has the MIR before the
/// drop elaboration (R76.2-1), whose drops are not the drops of the code (a moved value keeps its
/// drop), so its graph has no drop point.
pub(super) fn build_with(
    tcx: rustc_middle::ty::TyCtxt<'_>,
    body: &Body,
    item: Option<rustc_public::DefId>,
    yields: &BTreeMap<usize, usize>,
    drops: bool,
) -> Graph {
    let mut graph = Graph::default();
    let local = item.and_then(|item| rustc_public::rustc_internal::internal(tcx, item).as_local());
    let hir = local.map_or_default(|local| arm_roles(tcx, local));
    let typing = local.map(|local| rustc_middle::ty::TypingEnv::post_analysis(tcx, local.to_def_id()));
    let discriminants = discriminant_tables(body);
    let consts = crate::consts::Consts::new(body, item);
    let reader = BodyReader {
        tcx,
        typing,
        body,
        discriminants: &discriminants,
        lets: &hir.lets,
        consts: &consts,
        drops,
    };
    let (raws, groups, parts) = reader.read_blocks(&hir, yields, &mut graph);
    let blocks = raws.len();
    let mut build = Build {
        tcx,
        body,
        hir: &hir,
        parts,
        blocks: Blocks {
            raws,
            groups,
            state: vec![0u8; blocks],
            heads: vec![false; blocks],
            point_of: vec![None; blocks],
            loop_of: vec![None; blocks],
        },
        out: Out {
            points: Vec::new(),
            group_of_point: BTreeMap::new(),
            arrows: Vec::new(),
            fail_of: BTreeMap::new(),
            graph,
        },
    };
    build.walk();
    build.group_points();
    build.loop_points();
    build.entry_arrow();
    build.loop_arrows();
    build.point_arrows();
    build.construct_arrows();
    build.count_unwinds();
    build.finish()
}

/// The blocks of a body: their raw form, and the points that they lead to.
struct Blocks {
    raws: Vec<Raw>,
    groups: Vec<Option<Group>>,
    /// The state of each block in the walk from the entry: 0 not reached, 1 on the stack, 2
    /// done.
    state: Vec<u8>,
    /// True for a loop head: the target of a back edge of the walk.
    heads: Vec<bool>,
    point_of: Vec<Option<usize>>,
    loop_of: Vec<Option<usize>>,
}

impl Blocks {
    /// The first raw points of the construct of `point`, whose raw points are `blocks_of`: no
    /// other raw point of it leads to them.
    fn starts(&self, point: usize, blocks_of: &[usize]) -> Vec<usize> {
        let inner_next = |block: usize| -> Vec<usize> {
            let mut found = Vec::new();
            let Raw::Point(_, edges) = &self.raws[block] else { return found };
            for (_, target) in edges {
                let Target::Block(inner) = target else { continue };
                let mut inner = *inner;
                let mut seen = 0;
                while let Raw::Pass(after) = &self.raws[inner] {
                    inner = *after;
                    seen += 1;
                    if seen > self.raws.len() {
                        break;
                    }
                }
                if self.point_of[inner] == Some(point) && self.loop_of[inner].is_none() {
                    found.push(inner);
                }
            }
            found
        };
        let reached: Vec<usize> = blocks_of.iter().flat_map(|block| inner_next(*block)).collect();
        blocks_of.iter().copied().filter(|block| !reached.contains(block)).collect()
    }

    /// The point that a block leads to: its loop point, its own point, or the point after a chain
    /// of blocks with no point. `None`: a dead end (an `unreachable`).
    fn resolve(&self, start: usize, from_group: Option<usize>) -> Option<usize> {
        let blocks = self.raws.len();
        let mut block = start;
        let mut seen = 0;
        loop {
            if let Some(head) = self.loop_of[block] {
                return Some(head);
            }
            match &self.raws[block] {
                Raw::Point(..) => {
                    let point = self.point_of[block]?;
                    // Inside the same construct: the walk goes on in the construct.
                    if from_group == Some(point) {
                        return None;
                    }
                    return Some(point);
                }
                Raw::Pass(next) => block = *next,
                Raw::End => return None,
            }
            seen += 1;
            if seen > blocks {
                return None;
            }
        }
    }
}

/// The output of the build: the points, the arrows, and the graph with its counts.
struct Out {
    points: Vec<Point>,
    group_of_point: BTreeMap<usize, (rustc_span::ExpnId, bool)>,
    arrows: Vec<Arrow>,
    /// The fail points of the checks, made in the order of the walk.
    fail_of: BTreeMap<usize, usize>,
    graph: Graph,
}

impl Out {
    /// Adds an arrow once.
    fn push(&mut self, from: usize, to: usize, label: String) {
        let arrow = (crate::cast::index_u32(from), crate::cast::index_u32(to), label);
        if !self.arrows.contains(&arrow) {
            self.arrows.push(arrow);
        }
    }
}

/// The state of the build of the graph of one body.
struct Build<'a, 'tcx> {
    tcx: rustc_middle::ty::TyCtxt<'tcx>,
    body: &'a Body,
    hir: &'a Hir,
    parts: Parts,
    blocks: Blocks,
    out: Out,
}

impl Build<'_, '_> {
    /// The back edges of a walk from the entry along the normal edges: their targets are loop
    /// heads.
    fn walk(&mut self) {
        let blocks = &mut self.blocks;
        if !blocks.raws.is_empty() {
            let mut stack: Vec<(usize, Vec<usize>, usize)> = vec![(0, blocks.raws[0].successors(), 0)];
            blocks.state[0] = 1;
            while let Some((block, next, at)) = stack.last_mut() {
                if *at < next.len() {
                    let target = next[*at];
                    *at += 1;
                    match blocks.state[target] {
                        0 => {
                            blocks.state[target] = 1;
                            let list = blocks.raws[target].successors();
                            stack.push((target, list, 0));
                        }
                        1 => blocks.heads[target] = true,
                        _ => {}
                    }
                } else {
                    blocks.state[*block] = 2;
                    stack.pop();
                }
            }
        }
        self.out.graph.n.cleanup = blocks.state.iter().fold(0, |count, seen| count + usize::from(*seen == 0));
    }

    /// The point of each raw point: a group of one desugaring expansion is one point.
    fn group_points(&mut self) {
        let tcx = self.tcx;
        let body = self.body;
        let out = &mut self.out;
        out.points.push(Point {
            k: "entry".into(),
            t: String::new(),
            m: None,
            r: None,
            c: None,
            x: Vec::new(),
            v: None,
            s: None,
        });
        if let Some((tokens, call)) = crate::guarded(|| body_place(tcx, body, &mut out.graph.f)) {
            out.points[0].r = tokens;
            out.points[0].c = call;
        }
        let blocks = &mut self.blocks;
        let parts = &self.parts;
        let mut group_point: HashMap<rustc_span::ExpnId, usize> = HashMap::new();
        for index in 0..blocks.raws.len() {
            if blocks.state[index] == 0 {
                continue;
            }
            let Raw::Point(point, _) = &blocks.raws[index] else { continue };
            if let Some((expn, call_site, kind)) = blocks.groups[index] {
                let id = *group_point.entry(expn).or_insert_with(|| {
                    // R76.2-2: a construct with parts in more than one expansion (an `.await`:
                    // the expression and the keyword) has the place and the text of the call
                    // site that holds each part. A construct of one expansion keeps the text of
                    // its head (R60.2-2).
                    let (call_site, head) = match parts.get(&expn).filter(|(members, _)| members.len() > 1) {
                        Some((_, site)) => (*site, *site),
                        None => (call_site, head_span(tcx, &body.blocks, &blocks.groups, expn)),
                    };
                    let (tokens, call) = place(tcx, call_site, &mut out.graph.f);
                    let text = point_text(tcx, call_site, head);
                    out.points.push(Point {
                        k: construct_name(kind).to_string(),
                        t: text,
                        m: None,
                        r: tokens.map(array),
                        c: call.map(array),
                        x: Vec::new(),
                        v: None,
                        s: Some(call_site),
                    });
                    out.group_of_point.insert(out.points.len() - 1, (expn, false));
                    out.points.len() - 1
                });
                // A call of the construct (`IntoIterator::into_iter`, `Iterator::next`,
                // `Try::branch`) is a part of the point: a changed callee changes the point.
                if matches!(point.k.as_str(), "call" | "panic") {
                    add_callee(&mut out.points[id].x, point);
                }
                blocks.point_of[index] = Some(id);
            } else {
                out.points.push(*point.clone());
                blocks.point_of[index] = Some(out.points.len() - 1);
            }
        }
    }

    /// The loop heads. A head inside a construct makes the construct a loop head; each other head
    /// gets a `loop` point.
    fn loop_points(&mut self) {
        let tcx = self.tcx;
        let blocks = &mut self.blocks;
        let out = &mut self.out;
        for index in 0..blocks.raws.len() {
            if !blocks.heads[index] {
                continue;
            }
            if let (Some(point), Some(_)) = (blocks.point_of[index], blocks.groups[index]) {
                if let Some(entry) = out.group_of_point.get_mut(&point) {
                    entry.1 = true;
                }
                continue;
            }
            let raws = &blocks.raws;
            let span = back_edge_span(tcx, self.body, index, &blocks.state, &|index: usize| raws[index].successors());
            let (tokens, call) = span.map_or((None, None), |span| place(tcx, span, &mut out.graph.f));
            let text = span
                .and_then(|span| tcx.sess.source_map().span_to_snippet(span).ok())
                .map_or_default(|text| loop_keyword(&text));
            out.points.push(Point {
                k: "loop".into(),
                t: text,
                m: None,
                r: tokens.map(array),
                c: call.map(array),
                x: Vec::new(),
                v: None,
                s: span,
            });
            blocks.loop_of[index] = Some(out.points.len() - 1);
        }
    }

    /// The arrow of the entry.
    fn entry_arrow(&mut self) {
        match self.blocks.resolve(0, None) {
            Some(first) => self.out.push(0, first, String::new()),
            None => self.out.graph.n.unreachable += usize::from(!self.blocks.raws.is_empty()),
        }
    }

    /// The loop points: the arrow to the first point of the head block. A chain back to the
    /// head itself (`loop {}`) gives an arrow to the loop point.
    fn loop_arrows(&mut self) {
        let blocks = &self.blocks;
        let count = blocks.raws.len();
        for index in 0..count {
            let Some(head) = blocks.loop_of[index] else { continue };
            let mut block = index;
            let mut seen = 0;
            let target = loop {
                if block != index
                    && let Some(other) = blocks.loop_of[block]
                {
                    break Some(other);
                }
                match &blocks.raws[block] {
                    Raw::Point(..) => break blocks.point_of[block],
                    Raw::Pass(next) if *next == index => break Some(head),
                    Raw::Pass(next) => block = *next,
                    Raw::End => break None,
                }
                seen += 1;
                if seen > count {
                    break Some(head);
                }
            };
            match target {
                Some(target) => self.out.push(head, target, String::new()),
                None => self.out.graph.n.unreachable += 1,
            }
        }
    }

    /// The out arrows of each point that is not a construct.
    fn point_arrows(&mut self) {
        let blocks = &self.blocks;
        let out = &mut self.out;
        for index in 0..blocks.raws.len() {
            if blocks.state[index] == 0 || blocks.groups[index].is_some() {
                continue;
            }
            let (Raw::Point(point, edges), Some(from)) = (&blocks.raws[index], blocks.point_of[index]) else {
                continue;
            };
            for (label, target) in edges {
                match target {
                    Target::Block(block) => match blocks.resolve(*block, None) {
                        Some(to) => out.push(from, to, label.clone()),
                        None => out.graph.n.unreachable += 1,
                    },
                    Target::Fail => {
                        let fail = *out.fail_of.entry(index).or_insert_with(|| {
                            out.points.push(Point {
                                k: "panic".into(),
                                t: check_kind(&point.t),
                                m: None,
                                r: point.r,
                                c: point.c,
                                x: Vec::new(),
                                v: None,
                                s: point.s,
                            });
                            out.points.len() - 1
                        });
                        out.push(from, fail, label.clone());
                    }
                }
            }
        }
    }

    /// The out arrows of each construct: a walk from each raw point of the construct through
    /// the other raw points of the construct. The label comes from the first arm of a switch of
    /// the construct on the way, as its role; with no switch, from the edge.
    fn construct_arrows(&mut self) {
        let blocks = &self.blocks;
        let mut members: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for index in 0..blocks.raws.len() {
            if blocks.state[index] != 0
                && blocks.groups[index].is_some()
                && let Some(point) = blocks.point_of[index]
            {
                members.entry(point).or_default().push(index);
            }
        }
        for (point, blocks_of) in &members {
            self.construct_walk(*point, blocks_of);
        }
    }

    /// The out arrows of the construct of `point`, whose raw points are `blocks_of`.
    fn construct_walk(&mut self, point: usize, blocks_of: &[usize]) {
        let blocks = &self.blocks;
        let out = &mut self.out;
        let count = blocks.raws.len();
        let roles = &self.hir.roles;
        let (expn, is_loop) = out.group_of_point.get(&point).copied().unwrap_or((rustc_span::ExpnId::root(), false));
        let role = |label: &str| -> String {
            match roles.get(&(expn, last_segment(label).to_string())) {
                Some(role) if !role.is_empty() => role.to_string(),
                Some(_) => {
                    if is_loop {
                        "next".into()
                    } else {
                        "continue".into()
                    }
                }
                None => label.to_string(),
            }
        };
        let mut starts = blocks.starts(point, blocks_of);
        let mut work: Vec<(usize, Option<String>)> = Vec::new();
        let mut visited: Vec<(usize, Option<String>)> = Vec::new();
        loop {
            if work.is_empty() {
                // A raw point that no walk reached (a cycle inside the construct) starts a walk.
                let next = starts
                    .pop()
                    .or_else(|| blocks_of.iter().copied().find(|block| !visited.iter().any(|(seen, _)| seen == block)));
                match next {
                    Some(block) => work.push((block, None)),
                    None => break,
                }
            }
            let Some((block, carried)) = work.pop() else { break };
            if visited.contains(&(block, carried.clone())) {
                continue;
            }
            visited.push((block, carried.clone()));
            let Raw::Point(raw, edges) = &blocks.raws[block] else { continue };
            for (label, target) in edges {
                // A switch of the construct gives the label to the walk after it.
                let own = if raw.k == "branch" { role(label) } else { label.clone() };
                // R76.2-2: a suspension ends the label: after the resume, the walk is a new pass
                // through the construct (the poll loop of an `.await` gives no arrow of the arm
                // before the suspension).
                let next_carried = if raw.k == YIELD {
                    None
                } else {
                    carried.clone().or_else(|| (raw.k == "branch").then(|| own.clone()))
                };
                let label = carried.clone().unwrap_or(own);
                match target {
                    Target::Fail => {
                        let fail = *out.fail_of.entry(block).or_insert_with(|| {
                            out.points.push(Point {
                                k: "panic".into(),
                                t: check_kind(&raw.t),
                                m: None,
                                r: out.points[point].r,
                                c: out.points[point].c,
                                x: Vec::new(),
                                v: None,
                                s: raw.s,
                            });
                            out.points.len() - 1
                        });
                        out.push(point, fail, label);
                    }
                    Target::Block(next) => {
                        if let Some(to) = blocks.resolve(*next, Some(point)) {
                            out.push(point, to, label);
                        } else {
                            // A block of the same construct, or a dead end.
                            let mut inner = *next;
                            let mut seen = 0;
                            loop {
                                match &blocks.raws[inner] {
                                    Raw::Pass(after) => inner = *after,
                                    Raw::Point(..) => {
                                        work.push((inner, next_carried.clone()));
                                        break;
                                    }
                                    Raw::End => {
                                        out.graph.n.unreachable += 1;
                                        break;
                                    }
                                }
                                seen += 1;
                                if seen > count {
                                    break;
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    /// The unwind arrows and the drops that the walk reaches.
    fn count_unwinds(&mut self) {
        for (index, block) in self.body.blocks.iter().enumerate() {
            if self.blocks.state[index] == 0 {
                continue;
            }
            if let TerminatorKind::Drop { .. } = &block.terminator.kind {
                self.out.graph.n.drops += 1;
            }
            if let Some(UnwindAction::Cleanup(_)) = block.terminator.kind.unwind() {
                self.out.graph.n.unwind += 1;
            }
        }
    }

    /// The graph: the macro exits merged, and the points in the order of a walk from the entry.
    fn finish(self) -> Graph {
        let Out {
            points, arrows, mut graph, ..
        } = self.out;
        let (points, arrows) = merge_macro_exits(self.tcx, points, arrows, &mut graph.f);
        // The order of a walk from the entry along the arrows: the same MIR gives the same order.
        let mut order: Vec<usize> = vec![0];
        let mut at = 0;
        while at < order.len() {
            let from = crate::cast::index_u32(order[at]);
            for (a, b, _) in &arrows {
                if *a == from && !order.contains(&(*b as usize)) {
                    order.push(*b as usize);
                }
            }
            at += 1;
        }
        for index in 0..points.len() {
            if !order.contains(&index) {
                order.push(index);
            }
        }
        let mut new_index = vec![0u32; points.len()];
        for (new, old) in order.iter().enumerate() {
            new_index[*old] = crate::cast::index_u32(new);
        }
        graph.p = order.iter().map(|old| points[*old].clone()).collect();
        graph.a = arrows
            .into_iter()
            .map(|(a, b, label)| (new_index[a as usize], new_index[b as usize], label))
            .collect();
        graph
    }
}
