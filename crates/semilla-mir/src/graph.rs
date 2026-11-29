//! The control flow graph of a body (design 60, part A).
//!
//! The graph comes from the MIR that the driver reads at N0: after the drop elaboration, before
//! the optimization passes. A point is a place where the control flow can choose, leave, or go
//! out and back:
//!
//! - `entry`: one for each body;
//! - `branch`: a `switchInt`. Its text is the source text of the condition or of the scrutinee;
//! - `call`: its text is the callee that the MIR calls, with each generic argument (the impl
//!   item of a resolved trait method; R60.2-11). A call of a closure, through a function
//!   pointer, or through `dyn` has the text of the operand and a mark (`closure`, `pointer`,
//!   `dyn`);
//! - `return`; `panic` (a call that never returns); `check` (an `Assert` terminator; its arrow
//!   `fail` goes to a `panic` point of its own);
//! - `loop`: the head of a loop (the target of a back edge);
//! - [R100.6-1] `drop`: a `Drop` terminator (the drop glue of a value). Its text is the name of
//!   the variable and the type of the place.
//!
//! The terminators of one desugaring expansion (`?`, `for`, `.await`, each kind that the
//! compiler gives) are one point with the name of the construct (`try`, `for`). Its arrows get
//! the role of the arm of the desugared `match` in the HIR: an arm whose body is `return` is
//! `exit`, an arm whose body is `break` is `done`; each other arm is `next` for a loop head and
//! `continue` else. A construct point has the callees of its parts (`x`).
//!
//! The points of the expansion of one macro call from outside the workspace that lead only to a
//! panic of the same expansion are one `panic` point with the text of the macro call
//! (`panic!("too big")`, `assert!(x < 9)`; R60.2-12).
//!
//! An arrow goes from a point to the next point along the normal MIR edges. A chain of blocks
//! with no point is not in the graph. The unwind arrows, the cleanup blocks, and the arrows to
//! `unreachable` are not in the graph; the record has their counts. The record has no block number, no local number, and no hash, so two runs give the
//! same graph.

use std::collections::{BTreeMap, HashMap};

use rustc_public::CrateDef;
use rustc_public::mir::{AssertMessage, Body, Operand, Rvalue, StatementKind, TerminatorKind};
use rustc_public::ty::{AdtKind, GenericArgKind, IntTy, RigidTy, TyKind};
use rustc_span::{ExpnKind, Span};

mod build;
mod raw;
use build::build_with;

/// The graph of one body.
#[derive(serde::Serialize, Default)]
pub(crate) struct Graph {
    /// The points, in the order of a walk from the entry.
    pub p: Vec<Point>,
    /// The arrows: the index of the first point, the index of the second point, the label.
    pub a: Vec<(u32, u32, String)>,
    /// The files of the places (relative to the workspace root).
    pub f: Vec<String>,
    /// The counts of the parts that are not in the graph.
    pub n: Counts,
    /// True for the body of a coroutine (an `async` body) whose MIR before the coroutine
    /// transform the driver does not have (R76.2-1): the MIR of the driver is then the state
    /// machine after the transform, not the source, and the graph has only its entry.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub co: bool,
}

/// One point of the graph.
#[derive(serde::Serialize, Clone, Debug, PartialEq)]
pub(crate) struct Point {
    /// The kind: `entry`, `branch`, `call`, `return`, `panic`, `check`, `loop`, or the name of a
    /// construct (`try`, `for`, `await`, …).
    pub k: String,
    /// The text (none for an empty text).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub t: String,
    /// The mark of a call that the MIR does not resolve: `closure`, `pointer`, `dyn`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub m: Option<&'static str>,
    /// The range of the tokens: `[file, start, end]` (an index into `f`), as in `spans.rs`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub r: Option<[i64; 3]>,
    /// The range of the outermost macro call, for a point from a macro expansion.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub c: Option<[i64; 3]>,
    /// The callees of the parts of a point that holds more than one terminator (a construct, a
    /// panic of a macro): each text one time, in order (design 60, R60.2-11).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub x: Vec<String>,
    /// The value key of a check or a branch (design 61, A1): the operation and each operand as
    /// a value (a constant, or a parameter that the body never writes). Two points with equal
    /// keys do the same operation on the same values.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub v: Option<String>,
    /// The span of the terminator of the point (not in the record).
    #[serde(skip)]
    pub s: Option<Span>,
}

/// The counts of the parts that are not in the graph (design 60, A4).
#[derive(serde::Serialize, Default)]
pub(crate) struct Counts {
    /// The unwind arrows of the points and the drops that the walk reaches.
    #[serde(skip_serializing_if = "is_zero")]
    pub unwind: usize,
    /// The blocks that the walk from the entry does not reach (the cleanup blocks).
    #[serde(skip_serializing_if = "is_zero")]
    pub cleanup: usize,
    /// The `drop` terminators that the walk reaches.
    #[serde(skip_serializing_if = "is_zero")]
    pub drops: usize,
    /// The arrows to an `unreachable` terminator.
    #[serde(skip_serializing_if = "is_zero")]
    pub unreachable: usize,
    /// The checks whose condition is a known value: they can never fail, so they are not points
    /// (design 61, A1).
    #[serde(skip_serializing_if = "is_zero")]
    pub folded_checks: usize,
    /// The branches on a known value: the walk follows the one arrow that the value selects.
    #[serde(skip_serializing_if = "is_zero")]
    pub folded_branches: usize,
}

fn is_zero<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

/// What a block gives to the graph.
#[derive(Clone)]
enum Raw {
    /// A block with no point: the next block.
    Pass(usize),
    /// A dead end that is not a point: `unreachable`, `resume`, `abort`.
    End,
    /// A point, with its out edges (the label and the target block).
    Point(Box<Point>, Vec<(String, Target)>),
}

/// The target of an out edge of a raw point.
#[derive(Clone, Copy)]
enum Target {
    Block(usize),
    /// The `panic` point of a check.
    Fail,
}

type Range = (i64, i64, i64);

/// The kind of the point of a suspension of a coroutine that is not in a construct (a `yield`
/// expression), and the label of its arrow to the code after the resume (R76.2-1).
const YIELD: &str = "yield";
const RESUME: &str = "resume";

/// Builds the graph of a body. `item` is the def of the body, for the HIR of its constructs.
///
/// [R76.2-1] A coroutine body (an `async fn`, an `async` block, a closure that the compiler
/// makes a coroutine, a `yield` body) has the graph of its MIR before the coroutine transform
/// (`config::source_body`), with the rules of each other body: an `.await` is one construct
/// point `await`, and a suspension that is in no construct is a point `yield` with the arrow
/// `resume`. Only with no such MIR, the record has the entry and the mark `co` (the MIR of the
/// driver is the state machine after the transform).
pub(crate) fn build(body: &Body, item: Option<rustc_public::DefId>) -> Graph {
    rustc_middle::ty::tls::with(|tcx| {
        let local = item.and_then(|item| rustc_public::rustc_internal::internal(tcx, item).as_local());
        match local.filter(|local| tcx.coroutine_kind(local.to_def_id()).is_some()) {
            Some(local) => match crate::config::source_body(tcx, local).and_then(|source| crate::guarded(|| source_form(source))) {
                Some((source, yields)) => build_with(tcx, &source, item, &yields, false),
                None => coroutine_entry(tcx, body),
            },
            None => build_with(tcx, body, item, &BTreeMap::new(), true),
        }
    })
}

/// The graph of a coroutine body with no MIR before the coroutine transform: only the entry,
/// for its place (a nested body pairs through the node of its place, R60.3-9), and the mark
/// `co`.
fn coroutine_entry(tcx: rustc_middle::ty::TyCtxt<'_>, body: &Body) -> Graph {
    let mut graph = Graph {
        co: true,
        ..Graph::default()
    };
    let mut entry = Point {
        k: "entry".into(),
        t: String::new(),
        m: None,
        r: None,
        c: None,
        x: Vec::new(),
        v: None,
        s: None,
    };
    if let Some((tokens, call)) = crate::guarded(|| body_place(tcx, body, &mut graph.f)) {
        entry.r = tokens;
        entry.c = call;
    }
    graph.p.push(entry);
    graph
}

/// The public form of the MIR of a coroutine body before the coroutine transform (R76.2-1),
/// and the block of each suspension with its resume block. The public form of the MIR has no
/// `Yield`, `FalseEdge`, `FalseUnwind`, or `CoroutineDrop`. A `FalseEdge` and a `FalseUnwind`
/// go to their real target (as the pass `CleanupPostBorrowck` does). A `Yield` goes to its
/// resume block, and the map keeps it. The path of the drop of a suspended coroutine starts at
/// the drop target of a `Yield`, which is no normal arrow, and ends in a `CoroutineDrop`: no
/// walk from the entry reaches it, and it is not in the graph (as a cleanup block).
fn source_form(source: &rustc_middle::mir::Body<'_>) -> (Body, BTreeMap<usize, usize>) {
    use rustc_middle::mir::TerminatorKind as Kind;
    let mut copy = source.clone();
    let mut yields = BTreeMap::new();
    for (index, block) in copy.basic_blocks_mut().iter_enumerated_mut() {
        let Some(terminator) = block.terminator.as_mut() else { continue };
        let kind = match &terminator.kind {
            Kind::FalseEdge { real_target, .. } | Kind::FalseUnwind { real_target, .. } => Kind::goto(*real_target),
            Kind::Yield { resume, .. } => {
                yields.insert(index.as_usize(), resume.as_usize());
                Kind::goto(*resume)
            }
            Kind::CoroutineDrop => Kind::Unreachable,
            _ => continue,
        };
        terminator.kind = kind;
    }
    // A block with no statement and a `Goto` (most come from a `FalseEdge` or a `FalseUnwind`)
    // is no part of the graph: an edge to it goes to the end of its chain, as the pass
    // `SimplifyCfg` does before the MIR of each other body. So the head of a loop is the first
    // block with code, as in each other body. A suspension keeps its block: it is a point.
    let next: Vec<Option<rustc_middle::mir::BasicBlock>> = copy
        .basic_blocks
        .iter_enumerated()
        .map(|(index, block)| match &block.terminator().kind {
            Kind::Goto { target, .. } if block.statements.is_empty() && !yields.contains_key(&index.as_usize()) => Some(*target),
            _ => None,
        })
        .collect();
    let end = |mut block: rustc_middle::mir::BasicBlock| {
        for _ in 0..next.len() {
            match next[block.as_usize()] {
                Some(target) => block = target,
                None => break,
            }
        }
        block
    };
    for block in copy.basic_blocks_mut().iter_mut() {
        block.terminator_mut().successors_mut(|target| *target = end(*target));
    }
    (rustc_public::rustc_internal::stable(&copy), yields)
}

/// The expansion of the outermost macro call of a span, if the macro is outside the workspace
/// (the standard library, a registry crate). `None` for a span with no macro, and for a macro of
/// the workspace (R60.2-1 keeps its rule).
fn foreign_macro(tcx: rustc_middle::ty::TyCtxt<'_>, span: Span) -> Option<(rustc_span::ExpnId, Span)> {
    let mut found = None;
    let mut current = span;
    while current.from_expansion() {
        let expn = current.ctxt().outer_expn();
        let data = current.ctxt().outer_expn_data();
        if matches!(data.kind, ExpnKind::Macro(..)) {
            found = Some((expn, data.call_site, data.macro_def_id));
        }
        if data.call_site == current {
            break;
        }
        current = data.call_site;
    }
    let (expn, call, def) = found?;
    let in_workspace = def.is_some_and(|def| crate::spans::range(tcx, tcx.def_span(def), &mut Vec::new()).is_some());
    (!in_workspace).then_some((expn, call.source_callsite()))
}

/// Merges the points of the expansion of one macro call from outside the workspace that lead
/// only to a panic of the same expansion into one `panic` point (design 60, R60.2-12). The point
/// has the text of the macro call (`panic!("too big")`, `assert!(x < 9)`) and the callees of its
/// parts. A point from the macro input (the tokens of the user) has no expansion of a macro, so
/// it stays a point: the branch `x < 9` of `assert!(x < 9)` has the arrow `false` to the panic
/// point `assert!(x < 9)`.
fn merge_macro_exits(
    tcx: rustc_middle::ty::TyCtxt<'_>,
    points: Vec<Point>,
    arrows: Vec<(u32, u32, String)>,
    files: &mut Vec<String>,
) -> (Vec<Point>, Vec<(u32, u32, String)>) {
    let groups: Vec<Option<(rustc_span::ExpnId, Span)>> = points
        .iter()
        .enumerate()
        .map(|(index, point)| {
            if index == 0 {
                None
            } else {
                point.s.and_then(|span| foreign_macro(tcx, span))
            }
        })
        .collect();
    if groups.iter().all(Option::is_none) {
        return (points, arrows);
    }
    let mut out: Vec<Vec<usize>> = vec![Vec::new(); points.len()];
    for (a, b, _) in &arrows {
        out[*a as usize].push(*b as usize);
    }
    // The points that lead only to a panic of the same expansion: a panic with no arrow, or a
    // point whose arrows all go to such points.
    let mut exit = vec![false; points.len()];
    loop {
        let mut changed = false;
        for index in 0..points.len() {
            let Some((expn, _)) = groups[index] else { continue };
            if exit[index] {
                continue;
            }
            let leads = if out[index].is_empty() {
                points[index].k == "panic"
            } else {
                out[index]
                    .iter()
                    .all(|to| exit[*to] && groups[*to].is_some_and(|(other, _)| other == expn))
            };
            if leads {
                exit[index] = true;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    // One point for each expansion: the place of its first member.
    let mut merged: HashMap<rustc_span::ExpnId, usize> = HashMap::new();
    let mut new_index: Vec<usize> = vec![0; points.len()];
    let mut kept: Vec<Point> = Vec::with_capacity(points.len());
    for (index, point) in points.iter().enumerate() {
        if let Some((expn, call)) = groups[index].filter(|_| exit[index]) {
            let id = *merged.entry(expn).or_insert_with(|| {
                let range = crate::spans::range(tcx, call, files).map(array);
                kept.push(Point {
                    k: "panic".into(),
                    t: snippet(tcx, call),
                    m: None,
                    r: range,
                    c: range,
                    x: Vec::new(),
                    v: None,
                    s: Some(call),
                });
                kept.len() - 1
            });
            if matches!(point.k.as_str(), "call" | "panic") {
                add_callee(&mut kept[id].x, point);
            } else {
                for text in &point.x {
                    if let Err(at) = kept[id].x.binary_search(text) {
                        kept[id].x.insert(at, text.clone());
                    }
                }
            }
            new_index[index] = id;
        } else {
            kept.push(point.clone());
            new_index[index] = kept.len() - 1;
        }
    }
    let mut moved: Vec<(u32, u32, String)> = Vec::with_capacity(arrows.len());
    for (a, b, label) in arrows {
        let (from, to) = (new_index[a as usize], new_index[b as usize]);
        // An arrow inside the merged point is not in the graph.
        if from == to && exit[a as usize] && exit[b as usize] {
            continue;
        }
        let arrow = (crate::cast::index_u32(from), crate::cast::index_u32(to), label);
        if !moved.contains(&arrow) {
            moved.push(arrow);
        }
    }
    (kept, moved)
}

/// Adds the callee of a call or a panic point to a list of callees: each text one time, in
/// order. The text of a call that the MIR does not resolve has its mark.
fn add_callee(list: &mut Vec<String>, point: &Point) {
    let mut texts: Vec<String> = point.x.clone();
    texts.push(match point.m {
        Some(mark) => format!("{} [{mark}]", point.t),
        None => point.t.clone(),
    });
    for text in texts {
        if let Err(at) = list.binary_search(&text) {
            list.insert(at, text);
        }
    }
}

/// [R100.6-1] The text of a drop point: `v: std::vec::Vec<u32>` for a variable with a name,
/// else the type of the place.
fn drop_text(tcx: rustc_middle::ty::TyCtxt<'_>, body: &Body, place: &rustc_public::mir::Place) -> String {
    // A type of a closure or a coroutine prints its span (`{async block@src/lib.rs:2:5: 2:15}`):
    // the text keeps the kind only, so a line that moves does not change the text.
    let ty = place
        .ty(body.locals())
        .map_or_default(|ty| format!("{}", rustc_public::rustc_internal::internal(tcx, ty)));
    let ty = no_spans(&ty);
    let name = body.var_debug_info.iter().find_map(|info| match &info.value {
        rustc_public::mir::VarDebugInfoContents::Place(found)
            if found.local == place.local && found.projection.is_empty() && place.projection.is_empty() && info.composite.is_none() =>
        {
            Some(info.name.clone())
        }
        _ => None,
    });
    match name {
        Some(name) => format!("{name}: {ty}"),
        None => ty,
    }
}

/// A type text with no span of a closure or a coroutine type (`{closure@src/lib.rs:3:9: 3:12}`
/// gives `{closure}`).
fn no_spans(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut skip = false;
    for c in text.chars() {
        match c {
            '@' => skip = true,
            '}' if skip => {
                skip = false;
                out.push(c);
            }
            _ if skip => {}
            _ => out.push(c),
        }
    }
    out
}

/// The text of a callee: the callee that the MIR calls (design 60, R60.2-11). The text has the
/// path and each generic argument of the call operand. If the MIR resolves the call to an impl
/// item, the text names the impl item (`<shop::Food as shop::Tax>::rate`); a provided method of a
/// trait has the mark `(trait default)`. A call that stays generic keeps the parameter
/// (`<T as shop::Tax>::rate`). A call that the MIR does not resolve gets the source text of the
/// operand and a mark.
pub(crate) fn callee_text<'tcx>(
    tcx: rustc_middle::ty::TyCtxt<'tcx>,
    typing: Option<rustc_middle::ty::TypingEnv<'tcx>>,
    body: &Body,
    func: &Operand,
    span: Span,
) -> (String, Option<&'static str>) {
    use rustc_public::ty::AssocContainer;
    let operand = || operand_text(&snippet(tcx, span));
    let Ok(ty) = func.ty(body.locals()) else {
        return (operand(), Some("pointer"));
    };
    match ty.kind() {
        TyKind::RigidTy(RigidTy::FnDef(def, args)) => {
            let trait_method = def.associated_item().is_some_and(|item| item.container == AssocContainer::Trait);
            if trait_method {
                let self_ty = args.0.first().and_then(|arg| match arg {
                    GenericArgKind::Type(ty) => Some(*ty),
                    _ => None,
                });
                let inner = |ty: rustc_public::ty::Ty| match ty.kind() {
                    TyKind::RigidTy(RigidTy::Ref(_, inner, _)) => inner,
                    _ => ty,
                };
                match self_ty.map(|ty| inner(ty).kind()) {
                    Some(TyKind::RigidTy(RigidTy::Closure(..))) => return (operand(), Some("closure")),
                    Some(TyKind::RigidTy(RigidTy::FnPtr(..))) => return (operand(), Some("pointer")),
                    Some(TyKind::RigidTy(RigidTy::Dynamic(..))) => return (operand(), Some("dyn")),
                    _ => {}
                }
            }
            let text = match rustc_public::rustc_internal::internal(tcx, ty).kind() {
                rustc_middle::ty::FnDef(def_id, args) => callee_path(tcx, typing, *def_id, args.skip_binder()),
                _ => def.name(),
            };
            // A path through an `extern crate` item names the crate (batch 5y, C4).
            (crate::reach::extern_crate_path(tcx, text), None)
        }
        _ => (operand(), Some("pointer")),
    }
}

/// The path of the callee that the MIR calls, with each generic argument (see `callee_text`).
fn callee_path<'tcx>(
    tcx: rustc_middle::ty::TyCtxt<'tcx>,
    typing: Option<rustc_middle::ty::TypingEnv<'tcx>>,
    def_id: rustc_span::def_id::DefId,
    args: rustc_middle::ty::GenericArgsRef<'tcx>,
) -> String {
    use rustc_middle::ty::TypeFoldable;
    let resolved = typing.and_then(|typing| {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            rustc_middle::ty::Instance::try_resolve(tcx, typing, def_id, args)
        }))
        .ok()?
        .ok()?
    });
    let (target, args, default) = match resolved {
        Some(instance) => {
            // The impl has no item of its own: the call goes to the provided method of the trait.
            let default = matches!(instance.def, rustc_middle::ty::InstanceKind::Item(_))
                && matches!(tcx.def_kind(tcx.parent(instance.def_id())), rustc_hir::def::DefKind::Trait);
            (instance.def_id(), instance.args, default)
        }
        None => (def_id, args, false),
    };
    let args = args.fold_with(&mut Named { tcx });
    let path = tcx.def_path_str_with_args(target, args);
    if default { format!("{path} (trait default)") } else { path }
}

/// A type folder that gives a closure type and a coroutine type the def path of its body
/// (`shop::total::{closure#0}`). The printer of the compiler shows the place of a closure in its
/// type, and a text with a place changes when the body moves.
struct Named<'tcx> {
    tcx: rustc_middle::ty::TyCtxt<'tcx>,
}

impl<'tcx> rustc_middle::ty::TypeFolder<rustc_middle::ty::TyCtxt<'tcx>> for Named<'tcx> {
    fn cx(&self) -> rustc_middle::ty::TyCtxt<'tcx> {
        self.tcx
    }

    fn fold_ty(&mut self, ty: rustc_middle::ty::Ty<'tcx>) -> rustc_middle::ty::Ty<'tcx> {
        use rustc_middle::ty::TypeSuperFoldable;
        match ty.kind() {
            rustc_middle::ty::Closure(def, _) | rustc_middle::ty::Coroutine(def, _) | rustc_middle::ty::CoroutineClosure(def, _) => {
                let name = rustc_span::Symbol::intern(&self.tcx.def_path_str(*def));
                rustc_middle::ty::Ty::new_param(self.tcx, u32::MAX / 2, name)
            }
            _ => ty.super_fold_with(self),
        }
    }
}

/// The source text of a call with its argument list removed: `add` for `add(2)`, `s.speak` for
/// `s.speak()`.
fn operand_text(text: &str) -> String {
    let text = text.trim();
    if text.ends_with(')') {
        let mut depth = 0i32;
        for (at, c) in text.char_indices().rev() {
            match c {
                ')' => depth += 1,
                '(' => {
                    depth -= 1;
                    if depth == 0 {
                        return flat(&text[..at]);
                    }
                }
                _ => {}
            }
        }
    }
    flat(text)
}

/// The text of a condition or of a scrutinee: the source text of the tokens in the workspace,
/// else of the outermost macro call. A `match` scrutinee has its keyword first in the span.
fn condition_text(tcx: rustc_middle::ty::TyCtxt<'_>, span: Span) -> String {
    let text = point_text(tcx, span, span);
    match text.strip_prefix("match ") {
        Some(rest) => rest.trim().to_string(),
        None => text,
    }
}

/// The text of a point: the source text of `head` if it is in a file of the workspace, else
/// the source text of the outermost macro call of `span`, else the text of `head`. A text from
/// the body of a macro definition in the workspace (`$v > 9`) has the text of the macro call
/// first (`guard!(v): $v > 9`): a changed macro input then changes the text.
fn point_text(tcx: rustc_middle::ty::TyCtxt<'_>, span: Span, head: Span) -> String {
    let mut files = Vec::new();
    let (_, call) = macro_call(span);
    let call = call
        .map(rustc_span::Span::source_callsite)
        .filter(|call| crate::spans::range(tcx, *call, &mut files).is_some());
    let in_workspace = crate::spans::range(tcx, head, &mut files).is_some();
    match call {
        Some(call) if in_workspace && !call.contains(head) => format!("{}: {}", snippet(tcx, call), source_text(tcx, head)),
        Some(call) if !in_workspace => snippet(tcx, call),
        _ => source_text(tcx, head),
    }
}

/// The text of a span for a point (R63.1-5): the text of the expanded code if the span is from
/// the expansion of a macro with a record (`a[0] + b` for `$x + $y`), else the source text. A
/// renamed metavariable of a definition then does not change the text, and a changed
/// definition or input does.
fn source_text(tcx: rustc_middle::ty::TyCtxt<'_>, span: Span) -> String {
    if span.from_expansion()
        && let Some(text) = crate::expand::text_of(span)
    {
        return text;
    }
    snippet(tcx, span)
}

/// The source text of a span on one line: each run of white space is one space.
fn snippet(tcx: rustc_middle::ty::TyCtxt<'_>, span: Span) -> String {
    flat(&tcx.sess.source_map().span_to_snippet(span).unwrap_or_default())
}

fn flat(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The outermost macro call of a span.
fn macro_call(span: Span) -> (Span, Option<Span>) {
    let mut call = None;
    let mut current = span;
    while current.from_expansion() {
        let data = current.ctxt().outer_expn_data();
        if matches!(data.kind, ExpnKind::Macro(..)) {
            call = Some(data.call_site);
        }
        if data.call_site == current {
            break;
        }
        current = data.call_site;
    }
    (span, call)
}

/// The two ranges of a span (design 40.1): its tokens, and its outermost macro call.
pub(crate) fn place(tcx: rustc_middle::ty::TyCtxt<'_>, span: Span, files: &mut Vec<String>) -> (Option<Range>, Option<Range>) {
    let tokens = crate::spans::range(tcx, span, files);
    let (_, call) = macro_call(span);
    let call = call.and_then(|call| crate::spans::range(tcx, call.source_callsite(), files));
    (tokens, call)
}

pub(crate) fn array(range: Range) -> [i64; 3] {
    [range.0, range.1, range.2]
}

/// The place of the entry: the span of the body.
fn body_place(tcx: rustc_middle::ty::TyCtxt<'_>, body: &Body, files: &mut Vec<String>) -> (Option<[i64; 3]>, Option<[i64; 3]>) {
    let span = rustc_public::rustc_internal::internal(tcx, body.span);
    let (tokens, call) = place(tcx, span, files);
    (tokens.map(array), call.map(array))
}

/// The span of the head of a construct: the span of its first raw point in block order.
fn head_span(
    tcx: rustc_middle::ty::TyCtxt<'_>,
    blocks: &[rustc_public::mir::BasicBlock],
    groups: &[Option<(rustc_span::ExpnId, Span, rustc_span::DesugaringKind)>],
    expn: rustc_span::ExpnId,
) -> Span {
    let first = groups.iter().position(|group| group.is_some_and(|(id, _, _)| id == expn)).unwrap_or(0);
    rustc_public::rustc_internal::internal(tcx, blocks[first].terminator.source_info.span)
}

/// The name of a construct from its desugaring kind.
fn construct_name(kind: rustc_span::DesugaringKind) -> &'static str {
    use rustc_span::DesugaringKind;
    match kind {
        DesugaringKind::QuestionMark => "try",
        DesugaringKind::ForLoop => "for",
        DesugaringKind::WhileLoop => "while",
        DesugaringKind::Await => "await",
        DesugaringKind::TryBlock => "try block",
        DesugaringKind::YeetExpr => "yeet",
        DesugaringKind::RangeExpr => "range",
        DesugaringKind::Async => "async",
        _ => "construct",
    }
}

/// The span of a back edge to a loop head: the terminator of a block that the walk reaches and
/// that goes to the head, with the largest span (the loop expression).
fn back_edge_span(
    tcx: rustc_middle::ty::TyCtxt<'_>,
    body: &Body,
    head: usize,
    state: &[u8],
    successors: &dyn Fn(usize) -> Vec<usize>,
) -> Option<Span> {
    let mut best: Option<Span> = None;
    for (index, block) in body.blocks.iter().enumerate() {
        if state[index] == 0 || !successors(index).contains(&head) || !matches!(block.terminator.kind, TerminatorKind::Goto { .. }) {
            continue;
        }
        let span = rustc_public::rustc_internal::internal(tcx, block.terminator.source_info.span);
        if span.is_dummy() {
            continue;
        }
        if best.is_none_or(|known| span.contains(known) && span != known) {
            best = Some(span);
        }
    }
    best
}

/// The keyword of a loop: `loop`, `while`, or a label with its keyword (`'outer: loop`).
fn loop_keyword(text: &str) -> String {
    let mut words = text.split_whitespace();
    match words.next() {
        Some(label) if label.starts_with('\'') && label.ends_with(':') => format!("{label} {}", words.next().unwrap_or("")),
        Some(word) => word.trim_end_matches('{').to_string(),
        None => String::new(),
    }
}

/// The name of an assert kind.
fn assert_kind(msg: &AssertMessage) -> &'static str {
    match msg {
        AssertMessage::BoundsCheck { .. } => "bounds",
        AssertMessage::Overflow(..) | AssertMessage::OverflowNeg(..) => "overflow",
        AssertMessage::DivisionByZero(..) => "division by zero",
        AssertMessage::RemainderByZero(..) => "remainder by zero",
        AssertMessage::ResumedAfterReturn(..) | AssertMessage::ResumedAfterPanic(..) | AssertMessage::ResumedAfterDrop(..) => "resume",
        AssertMessage::MisalignedPointerDereference { .. } => "alignment",
        AssertMessage::NullPointerDereference | AssertMessage::NullReferenceConstructed => "null pointer",
        AssertMessage::InvalidEnumConstruction(..) => "enum value",
    }
}

/// The text of the panic point of a check: its kind.
fn check_kind(text: &str) -> String {
    text.split(':').next().unwrap_or(text).to_string()
}

/// The labels of a switch: one for each value, and one for `otherwise`.
fn switch_labels(body: &Body, discr: &Operand, values: &[u128], discriminants: &HashMap<usize, Vec<(u128, String)>>) -> (Vec<String>, String) {
    let local = match discr {
        Operand::Copy(place) | Operand::Move(place) if place.projection.is_empty() => Some(place.local),
        _ => None,
    };
    if let Some(table) = local.and_then(|local| discriminants.get(&local)) {
        let name = |value: u128| {
            table
                .iter()
                .find(|(known, _)| *known == value)
                .map_or_else(|| value.to_string(), |(_, path)| path.clone())
        };
        let rest: Vec<&String> = table.iter().filter(|(known, _)| !values.contains(known)).map(|(_, path)| path).collect();
        let otherwise = if rest.len() == 1 { rest[0].clone() } else { "otherwise".to_string() };
        return (values.iter().map(|value| name(*value)).collect(), otherwise);
    }
    let ty = discr.ty(body.locals()).ok().map(|ty| ty.kind());
    match ty {
        Some(TyKind::RigidTy(RigidTy::Bool)) => {
            let label = |value: u128| if value == 0 { "false" } else { "true" }.to_string();
            let otherwise = if values == [0] {
                "true"
            } else if values == [1] {
                "false"
            } else {
                "otherwise"
            };
            (values.iter().map(|value| label(*value)).collect(), otherwise.to_string())
        }
        Some(TyKind::RigidTy(RigidTy::Int(int))) => {
            let bits = match int {
                IntTy::I8 => 8,
                IntTy::I16 => 16,
                IntTy::I32 => 32,
                IntTy::I64 | IntTy::Isize => 64,
                IntTy::I128 => 128,
            };
            let signed = |value: u128| -> String {
                let shift = 128 - bits;
                ((value << shift).cast_signed() >> shift).to_string()
            };
            (values.iter().map(|value| signed(*value)).collect(), "otherwise".into())
        }
        Some(TyKind::RigidTy(RigidTy::Char)) => (
            values
                .iter()
                .map(|value| {
                    u32::try_from(*value)
                        .ok()
                        .and_then(char::from_u32)
                        .map_or_else(|| value.to_string(), |c| format!("{c:?}"))
                })
                .collect(),
            "otherwise".into(),
        ),
        _ => (values.iter().map(std::string::ToString::to_string).collect(), "otherwise".into()),
    }
}

/// The variant table of each local that holds the discriminant of an enum.
fn discriminant_tables(body: &Body) -> HashMap<usize, Vec<(u128, String)>> {
    let mut found = HashMap::new();
    for block in &body.blocks {
        for statement in &block.statements {
            let StatementKind::Assign(place, Rvalue::Discriminant(source)) = &statement.kind else {
                continue;
            };
            if !place.projection.is_empty() {
                continue;
            }
            let Ok(ty) = source.ty(body.locals()) else { continue };
            if let TyKind::RigidTy(RigidTy::Adt(def, _)) = ty.kind()
                && def.kind() == AdtKind::Enum
            {
                found.insert(place.local, crate::print::discriminant_table(def));
            }
        }
    }
    found
}

/// The last segment of a path.
fn last_segment(path: &str) -> &str {
    path.rsplit("::").next().unwrap_or(path)
}

/// The role of each arm of each desugared `match` of a body, by the expansion of the `match`
/// and the name of the variant of the arm pattern: `exit` for an arm whose body is `return`,
/// `done` for an arm whose body is `break`, empty for each other arm. Also the text of each
/// `let` condition.
fn arm_roles(tcx: rustc_middle::ty::TyCtxt<'_>, local: rustc_span::def_id::LocalDefId) -> Hir {
    struct Arms<'tcx> {
        tcx: rustc_middle::ty::TyCtxt<'tcx>,
        typeck: &'tcx rustc_middle::ty::TypeckResults<'tcx>,
        out: HashMap<(rustc_span::ExpnId, String), &'static str>,
        lets: HashMap<Span, String>,
        parts: HashMap<rustc_span::ExpnId, rustc_span::ExpnId>,
    }
    /// R76.2-2: the expansions of the parts of one desugared construct. The walk goes through
    /// each node with a span of the desugaring kind of the construct, and stops at each other
    /// node: the code of the user (the operand of an `.await`, the body of a `for`), so that a
    /// construct in that code is a construct of its own.
    struct Parts {
        kind: rustc_span::DesugaringKind,
        found: Vec<rustc_span::ExpnId>,
    }
    impl Parts {
        fn take(&mut self, span: Span) -> bool {
            if span.desugaring_kind() != Some(self.kind) {
                return false;
            }
            let expn = span.ctxt().outer_expn();
            if !self.found.contains(&expn) {
                self.found.push(expn);
            }
            true
        }
    }
    impl<'tcx> rustc_hir::intravisit::Visitor<'tcx> for Parts {
        fn visit_expr(&mut self, expr: &'tcx rustc_hir::Expr<'tcx>) {
            if self.take(expr.span) {
                rustc_hir::intravisit::walk_expr(self, expr);
            }
        }
        fn visit_pat(&mut self, pat: &'tcx rustc_hir::Pat<'tcx>) {
            if self.take(pat.span) {
                rustc_hir::intravisit::walk_pat(self, pat);
            }
        }
        fn visit_stmt(&mut self, statement: &'tcx rustc_hir::Stmt<'tcx>) {
            if self.take(statement.span) {
                rustc_hir::intravisit::walk_stmt(self, statement);
            }
        }
        fn visit_block(&mut self, block: &'tcx rustc_hir::Block<'tcx>) {
            if self.take(block.span) {
                rustc_hir::intravisit::walk_block(self, block);
            }
        }
        fn visit_local(&mut self, local: &'tcx rustc_hir::LetStmt<'tcx>) {
            if self.take(local.span) {
                rustc_hir::intravisit::walk_local(self, local);
            }
        }
        fn visit_arm(&mut self, arm: &'tcx rustc_hir::Arm<'tcx>) {
            if self.take(arm.span) {
                rustc_hir::intravisit::walk_arm(self, arm);
            }
        }
    }
    impl Arms<'_> {
        fn variant(&self, pat: &rustc_hir::Pat<'_>) -> Option<String> {
            use rustc_hir::def::{DefKind, Res};
            let qpath = match &pat.kind {
                rustc_hir::PatKind::TupleStruct(qpath, ..) | rustc_hir::PatKind::Struct(qpath, ..) => qpath,
                rustc_hir::PatKind::Expr(expr) => match &expr.kind {
                    rustc_hir::PatExprKind::Path(qpath) => qpath,
                    rustc_hir::PatExprKind::Lit { .. } => return None,
                },
                rustc_hir::PatKind::Binding(_, _, _, Some(inner)) => return self.variant(inner),
                _ => return None,
            };
            let hir_id = match &pat.kind {
                rustc_hir::PatKind::Expr(expr) => expr.hir_id,
                _ => pat.hir_id,
            };
            match self.typeck.qpath_res(qpath, hir_id) {
                Res::Def(DefKind::Variant, def) => Some(self.tcx.item_name(def).to_string()),
                Res::Def(DefKind::Ctor(..), def) => Some(self.tcx.item_name(self.tcx.parent(def)).to_string()),
                _ => None,
            }
        }
    }
    impl<'tcx> rustc_hir::intravisit::Visitor<'tcx> for Arms<'tcx> {
        fn visit_expr(&mut self, expr: &'tcx rustc_hir::Expr<'tcx>) {
            // The key of a desugared `match` is the expansion of its scrutinee: the `match` of a
            // `?` has the span of the source expression.
            if let rustc_hir::ExprKind::Match(scrutinee, arms, source) = &expr.kind
                && *source != rustc_hir::MatchSource::Normal
                && let Some(kind) = scrutinee.span.desugaring_kind()
            {
                let expansion = scrutinee.span.ctxt().outer_expn();
                // R76.2-2: the first desugared `match` of a construct names its parts: each
                // expansion of the desugaring kind below it, to the code of the user.
                if !self.parts.contains_key(&expansion) {
                    let mut parts = Parts { kind, found: Vec::new() };
                    rustc_hir::intravisit::walk_expr(&mut parts, expr);
                    for part in parts.found {
                        self.parts.entry(part).or_insert(expansion);
                    }
                }
                for arm in *arms {
                    let role = match &arm.body.kind {
                        rustc_hir::ExprKind::Ret(_) => "exit",
                        rustc_hir::ExprKind::Break(..) => "done",
                        _ => "",
                    };
                    if let Some(name) = self.variant(arm.pat) {
                        self.out.insert((expansion, name), role);
                    }
                }
            }
            // The condition of an `if let` or a `while let`: the switch has the span of the
            // pattern, and the text is the full `let`.
            if let rustc_hir::ExprKind::Let(found) = &expr.kind {
                self.lets.insert(found.pat.span, snippet(self.tcx, found.span));
            }
            rustc_hir::intravisit::walk_expr(self, expr);
        }

        fn visit_local(&mut self, statement: &'tcx rustc_hir::LetStmt<'tcx>) {
            if statement.els.is_some()
                && let Some(init) = statement.init
            {
                self.lets
                    .insert(statement.pat.span, format!("let {}", snippet(self.tcx, statement.pat.span.to(init.span))));
            }
            rustc_hir::intravisit::walk_local(self, statement);
        }
    }
    let Some(body) = tcx.hir_maybe_body_owned_by(local) else {
        return Hir::default();
    };
    if !tcx.has_typeck_results(local) {
        return Hir::default();
    }
    let mut arms = Arms {
        tcx,
        typeck: tcx.typeck(local),
        out: HashMap::new(),
        lets: HashMap::new(),
        parts: HashMap::new(),
    };
    rustc_hir::intravisit::Visitor::visit_body(&mut arms, body);
    // The role of an arm has the key of the group of its construct.
    let roles = arms
        .out
        .into_iter()
        .map(|((expn, name), role)| ((arms.parts.get(&expn).copied().unwrap_or(expn), name), role))
        .collect();
    Hir {
        roles,
        lets: arms.lets,
        parts: arms.parts,
    }
}

/// The data of the HIR of a body for its graph.
#[derive(Default)]
struct Hir {
    /// The role of each arm of a desugared `match` (see `arm_roles`).
    roles: HashMap<(rustc_span::ExpnId, String), &'static str>,
    /// The text of each `let` condition, by the span of its pattern.
    lets: HashMap<Span, String>,
    /// R76.2-2: the group of each expansion of a part of a desugared construct: the expansion
    /// of the scrutinee of its first desugared `match`.
    parts: HashMap<rustc_span::ExpnId, rustc_span::ExpnId>,
}
