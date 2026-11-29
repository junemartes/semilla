//! The check of a claim as MIR (design 78, part D).
//!
//! Rustc compiles the claim function of the intent crate, and the driver writes its form, as
//! the form of each body of a tree. The check runs that form on symbolic inputs with the machine
//! of the equivalence check:
//!
//! - [R78.4-1] a call `before::PATH(…)` runs the body of the old tree, and `after::PATH(…)` the
//!   body of the new tree: the record names, so each callee of an inlined body stays in its tree;
//!   a callee that the step changes is inlined (R67.3-5); one function that the step does not
//!   change is one function in the two trees;
//! - [R78.4-2] a function of the prelude has the meaning of its definition (`same`), or the
//!   claim is "claimed" with the cause;
//! - [R78.4-4] the claim is proved only if no path of the form returns `false`, panics, or
//!   aborts, for any input (an `unsat` answer); it is false only with an exact input (R61.4-2);
//!   each stop of a path makes it "claimed" with the cause;
//! - [R78.4-5] a proof of a claim on an item must depend on each version of the item (R69.4-1
//!   and R74.2-1): the claim calls the two versions, and it is not true for a free result of one
//!   version.

use std::cell::RefCell;
use std::fmt::Write as _;

use super::claim::ClaimVerdict;
use query::{ClaimInputs, ClaimQuery, claimed};
use trace::trace_case;

mod query;
mod relation;
mod trace;
use super::{
    Answer, Arc, BTreeMap, BTreeSet, CLAIM_RUN, Decls, Exit, Instant, Ir, IrTermKind, IrTy, Loc, PathOut, Paths, Side, Solver, Step, Stop, T,
    TraceCall, Ty, V, and, bv_lit, call_value, discriminants, fits, flatten, input, lit_bool, method, not, or, outcome_differs, outcome_text,
    panic_text, pattern, relate_values, relation_run, relations, run_case, run_side, rust_expr, same_type, sym_name, t, terms_of, value_key,
    value_text, with_free, with_intent_model,
};

/// One tree for the check of a claim MIR.
pub struct Version<'a> {
    /// The form of a body of the tree by its record name (`shop::parse`).
    pub workspace: &'a dyn Fn(&str) -> Option<Arc<Ir>>,
    /// The forms of the small callees of the standard library and of the instances, by the
    /// callee text of the tree.
    pub std: &'a BTreeMap<String, Arc<Ir>>,
    /// True if the step changes the body with this record name.
    pub changed: &'a dyn Fn(&str) -> bool,
}

/// One claim function of the intent crate.
pub struct Property<'a> {
    /// The form of the claim function.
    pub ir: Arc<Ir>,
    /// The forms of the other bodies of the intent crate (closures, relations), by record name.
    pub own: &'a dyn Fn(&str) -> Option<Arc<Ir>>,
    /// The item of the claim: its record name in the old tree and in the new tree.
    pub item: (Option<String>, Option<String>),
    /// The forms of the small callees of the standard library of the claim (its own records).
    pub std: &'a BTreeMap<String, Arc<Ir>>,
}

/// The result of the check of one claim MIR.
#[derive(Clone, Debug)]
pub struct PropertyCheck {
    pub verdict: ClaimVerdict,
    /// The bodies of the trees that the claim calls (`before::shop::parse`).
    pub reads: Vec<String>,
    /// [R78.4-9] The bodies that a proof uses (R77.1-1): `before::NAME` and `after::NAME`.
    pub depends: Vec<String>,
    pub queries: usize,
    pub millis: u128,
    /// The solver steps of the check (R77.2-1).
    pub steps: u64,
}

/// The cause of a claim that can fail only for an input that the model does not give exactly.
pub const NO_EXACT: &str =
    "the claim can fail for an input that depends on the result of a call or on a value that the check does not model (no exact input)";

const BEFORE: &str = "before::";
const AFTER: &str = "after::";

/// A copy of a form of a tree whose callees have the prefix of the tree (`before::shop::g`).
fn prefixed(ir: &Ir, prefix: &str) -> Ir {
    let mut ir = ir.clone();
    for block in &mut ir.b {
        if let IrTermKind::Call(callee, ..) = &mut block.t.k {
            if let Some(name) = &mut callee.w {
                *name = format!("{prefix}{name}");
            }
            // An instance of a generic function of the tree has its form under its callee text.
            if callee.g {
                callee.p = format!("{prefix}{}", callee.p);
            }
            for (_, name) in &mut callee.q {
                *name = format!("{prefix}{name}");
            }
        }
    }
    ir
}

/// The record name of a callee text: no version prefix, no generic arguments.
fn record_name(text: &str) -> (&str, &str) {
    let (version, rest) = if let Some(rest) = text.strip_prefix(BEFORE) {
        (BEFORE, rest)
    } else if let Some(rest) = text.strip_prefix(AFTER) {
        (AFTER, rest)
    } else {
        ("", text)
    };
    (version, rest.split("::<").next().unwrap_or(rest))
}

/// The callees of the trees that a form and the forms of its own bodies call directly.
fn direct_calls(ir: &Ir, own: &dyn Fn(&str) -> Option<Arc<Ir>>, out: &mut BTreeSet<String>, depth: usize) {
    for block in &ir.b {
        if let IrTermKind::Call(callee, ..) = &block.t.k {
            let Some(name) = &callee.w else { continue };
            if name.starts_with(BEFORE) || name.starts_with(AFTER) {
                out.insert(record_name(name).0.to_string() + record_name(name).1);
            } else if depth < 4
                && let Some(form) = own(name)
            {
                direct_calls(&form, own, out, depth + 1);
            }
            // [R78.4-6] A closure that a call takes (a prelude function runs it).
            for (_, closure) in &callee.q {
                if depth < 4
                    && let Some(form) = own(closure)
                {
                    direct_calls(&form, own, out, depth + 1);
                }
            }
        }
    }
}

/// [R78.4-4] Checks one claim MIR against the two trees, in a budget of solver steps (R77.2-1:
/// no time decides a result).
pub fn check_property(solver: &Solver, property: &Property, old: &Version, new: &Version, budget: Option<crate::budget::Budget>) -> PropertyCheck {
    let (mut checked, steps) = crate::budget::with(budget, || with_intent_model(|| check_in(solver, property, old, new)));
    checked.steps = steps;
    checked
}

fn check_in(solver: &Solver, property: &Property, old: &Version, new: &Version) -> PropertyCheck {
    let started = Instant::now();
    let mut queries = 0;
    let mut reads = BTreeSet::new();
    direct_calls(&property.ir, property.own, &mut reads, 0);
    let attempt = |inline_all: bool, free: Option<String>, queries: &mut usize| match free {
        Some(name) => with_free(false, &name, || run_claim(solver, property, old, new, inline_all, queries)),
        None => run_claim(solver, property, old, new, inline_all, queries),
    };
    let (mut verdict, mut inlined) = attempt(false, None, &mut queries);
    let mut inline_all = false;
    // [R67.3-1] The second try inlines each callee with a form.
    if matches!(&verdict, ClaimVerdict::Claimed { cause } if !crate::budget::is_stop(cause)) {
        let second = attempt(true, None, &mut queries);
        if !matches!(second.0, ClaimVerdict::Claimed { .. }) {
            (verdict, inlined) = second;
            inline_all = true;
        }
    }
    // [R78.4-5] The dependence rules of a proof (R69.4-1, then R74.2-1).
    let versions = [(BEFORE, &property.item.0), (AFTER, &property.item.1)];
    if let ClaimVerdict::Proved { method } = verdict.clone() {
        let missing: Vec<String> = versions
            .iter()
            .filter(|(prefix, name)| name.as_ref().is_none_or(|name| !reads.contains(&format!("{prefix}{name}"))))
            .map(|(prefix, name)| format!("`{prefix}{}`", name.as_deref().unwrap_or("ITEM")))
            .collect();
        if missing.is_empty() {
            for (prefix, name) in versions {
                let Some(name) = name else { continue };
                let (found, _) = attempt(inline_all, Some(format!("{prefix}{name}")), &mut queries);
                let cause = match found {
                    ClaimVerdict::False { .. } => continue,
                    ClaimVerdict::Claimed { cause } if cause.starts_with(NO_EXACT) => continue,
                    ClaimVerdict::Proved { .. } => format!(
                        "the claim is true for any result of `{prefix}{name}`: it stays proved when each call of that version returns a free value with a free effect (the body alone is true by {method})"
                    ),
                    ClaimVerdict::Claimed { cause } => format!("the check that the claim depends on `{prefix}{name}` gives no result: {cause}"),
                };
                verdict = ClaimVerdict::Claimed { cause };
                break;
            }
        } else {
            verdict = ClaimVerdict::Claimed {
                cause: format!(
                    "the claim does not call {}: a proof of a claim on an item needs the two versions of the item (the body alone is true by {method})",
                    missing.join(" and ")
                ),
            };
        }
    }
    // [R78.4-9] The dependence set of a proof (R77.1-1 in the MIR form): the two versions of the
    // item, and each other changed body of a tree that the proof inlines and whose free result
    // makes the claim fail. A body whose check gives no answer is not in the set.
    let mut depends: Vec<String> = Vec::new();
    if matches!(verdict, ClaimVerdict::Proved { .. }) {
        for (prefix, name) in versions {
            if let Some(name) = name {
                depends.push(format!("{prefix}{name}"));
            }
        }
        let mut candidates: Vec<String> = inlined
            .iter()
            .filter(|name| match record_name(name) {
                (BEFORE, rest) => (old.changed)(rest),
                (AFTER, rest) => (new.changed)(rest),
                _ => false,
            })
            .map(|name| format!("{}{}", record_name(name).0, record_name(name).1))
            .filter(|name| !depends.contains(name))
            .collect();
        // Each name, the old version first (the order of R77.1-1).
        candidates.sort_by_key(|name| (record_name(name).1.to_string(), record_name(name).0 != BEFORE));
        for name in candidates.into_iter().take(MAX_DEPENDENCE) {
            let (found, _) = attempt(inline_all, Some(name.clone()), &mut queries);
            let uses = match &found {
                ClaimVerdict::False { .. } => true,
                ClaimVerdict::Claimed { cause } => cause.starts_with(NO_EXACT),
                ClaimVerdict::Proved { .. } => false,
            };
            if uses && !depends.contains(&name) {
                depends.push(name);
            }
        }
    }
    PropertyCheck {
        verdict,
        reads: reads.into_iter().collect(),
        depends,
        queries,
        millis: started.elapsed().as_millis(),
        steps: 0,
    }
}

/// The most bodies that the dependence check of one proof tries (other than the item).
const MAX_DEPENDENCE: usize = 16;

/// One run of the claim form and the solver query.
fn run_claim(
    solver: &Solver,
    property: &Property,
    old: &Version,
    new: &Version,
    inline_all: bool,
    queries: &mut usize,
) -> (ClaimVerdict, BTreeSet<String>) {
    let mut inlined = BTreeSet::new();
    let verdict = run_claim_in(solver, property, old, new, inline_all, queries, &mut inlined);
    (verdict, inlined)
}

fn run_claim_in(
    solver: &Solver,
    property: &Property,
    old: &Version,
    new: &Version,
    inline_all: bool,
    queries: &mut usize,
    inlined: &mut BTreeSet<String>,
) -> ClaimVerdict {
    if let Some(cause) = &property.ir.u {
        return claimed(format!("Semilla has no form of the claim ({cause})"));
    }
    // The forms of the trees with the prefixes, made one time each.
    let cache: RefCell<BTreeMap<String, Option<Arc<Ir>>>> = RefCell::new(BTreeMap::new());
    let workspace = |name: &str| -> Option<Arc<Ir>> {
        if let Some(found) = cache.borrow().get(name) {
            return found.clone();
        }
        let form = match record_name(name) {
            (BEFORE, rest) => (old.workspace)(rest).map(|ir| Arc::new(prefixed(&ir, BEFORE))),
            (AFTER, rest) => (new.workspace)(rest).map(|ir| Arc::new(prefixed(&ir, AFTER))),
            _ => (property.own)(name),
        };
        cache.borrow_mut().insert(name.to_string(), form.clone());
        form
    };
    let std = prefixed_std(property.std, old, new);
    let changed = |name: &str| match record_name(name) {
        (BEFORE, rest) => (old.changed)(rest),
        (AFTER, rest) => (new.changed)(rest),
        _ => false,
    };
    // One function that the step does not change is one function in the two trees.
    let rename = |text: &str| -> String {
        match record_name(text) {
            (BEFORE, rest) if !(old.changed)(rest) => text[BEFORE.len()..].to_string(),
            (AFTER, rest) if !(new.changed)(rest) => text[AFTER.len()..].to_string(),
            _ => text.to_string(),
        }
    };
    let side = Side {
        ir: property.ir.clone(),
        workspace: &workspace,
        std: &std,
        rename: &rename,
    };
    let step = Step {
        changed: &changed,
        changed_names: &[],
    };
    let mut decls = Decls::default();
    let ClaimInputs { slots, types, muts, inputs } = match ClaimInputs::declare(property, &mut decls) {
        Ok(declared) => declared,
        Err(cause) => return claimed(cause),
    };
    let outer = CLAIM_RUN.with(|cell| cell.replace(true));
    // [R80.1-3] The inputs of the two types of a relation: the claim is about each pair of them
    // that the relation holds for (the k-th old value with the k-th new value).
    let related = match related_inputs(&side, &step, inline_all, &mut decls, &slots, &types) {
        Ok(related) => related,
        Err(Stop(cause)) => {
            CLAIM_RUN.with(|cell| cell.set(outer));
            return claimed(cause);
        }
    };
    let paths = run_side(&side, &step, inline_all, &mut decls, &inputs, &slots, &types, &muts, false);
    CLAIM_RUN.with(|cell| cell.set(outer));
    inlined.extend(paths.inlined.iter().cloned());
    if let Some((_, cause)) = paths.stops.first() {
        return claimed(cause.clone());
    }
    if let Some(cause) = crate::budget::stop() {
        return claimed(cause.into());
    }
    // [R78.4-7] A drop of a value of the claim is not a panic of the claim (as in the model of
    // 10r1, which has no drops): the engine forks an inexact panic for each drop of a value with
    // a destructor. A destructor that panics is outside the model.
    let outs: Vec<&PathOut> = paths
        .outs
        .iter()
        .filter(|out| !matches!(&out.exit, Exit::Panic { kind, .. } if kind.starts_with("call `drop ")))
        .collect();
    let fails = match ClaimQuery::fails_of(&outs) {
        Ok(fails) => fails,
        Err(cause) => return claimed(cause),
    };
    let query = ClaimQuery {
        solver,
        decls: &decls,
        related: &related,
        slots: &slots,
        outs,
        fails,
    };
    query.verdict(&paths.inlined, queries)
}

/// [R82.2-3] The cause of a check that can fail only for an input that is not exact. It names
/// each write through `&mut` of a place of a type that the check does not model (a writer of the
/// standard library: `String`, `fmt::Formatter`): the std spec library (batch 13f) gives these
/// writes their meaning.
fn no_exact_cause(decls: &Decls) -> String {
    if decls.unmodeled.is_empty() {
        return NO_EXACT.to_string();
    }
    let shown: Vec<&str> = decls.unmodeled.iter().take(3).map(String::as_str).collect();
    format!(
        "{NO_EXACT}; a write through `&mut` has no meaning in the model: {}: the check does not model a part of these types (the std spec library of batch 13f gives a meaning to the types of the standard library)",
        shown.join(", ")
    )
}

/// [R82.3-1] The pattern of a value for an assertion of a sequence: a struct whose fields the
/// model does not fix is `_` (a struct pattern with only `_` fields matches each value, so
/// it asserts nothing); an enum keeps its variant.
fn fixed_pattern(value: &V, ty: Option<&Ty>, model: &BTreeMap<String, String>) -> semilla_core::run::Pat {
    use semilla_core::run::Pat;
    let found = pattern(value, ty, model, true);
    let is_struct = matches!(ty.and_then(|ty| ty.get()), Some(IrTy::Adt { e: false, .. }));
    match &found {
        Pat::Struct { fields, .. } if is_struct && fields.iter().all(|(_, pat)| *pat == Pat::Any) => Pat::Any,
        Pat::TupleStruct { items, .. } if is_struct && items.iter().all(|pat| *pat == Pat::Any) => Pat::Any,
        _ => found,
    }
}

/// [R82.3-1] A text with no facade prefix (`before::`, `after::`) at the start of a path.
fn unversioned(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    loop {
        let next = [BEFORE, AFTER]
            .iter()
            .filter_map(|prefix| rest.find(prefix).map(|at| (at, prefix.len())))
            .min();
        let Some((at, len)) = next else { break };
        let start = rest[..at].chars().last().is_none_or(|c| !(c.is_alphanumeric() || c == '_' || c == ':'));
        out.push_str(&rest[..at]);
        if !start {
            out.push_str(&rest[at..at + len]);
        }
        rest = &rest[at + len..];
    }
    out.push_str(rest);
    out
}

/// [R82.3-1] [`unversioned`] for each path of a pattern.
fn unversioned_pat(pat: &mut semilla_core::run::Pat) {
    use semilla_core::run::Pat;
    match pat {
        Pat::Any | Pat::Lit(_) => {}
        Pat::Tuple(items) | Pat::Slice(items) => items.iter_mut().for_each(unversioned_pat),
        Pat::Struct { path, fields } => {
            *path = unversioned(path);
            for (_, pat) in fields.iter_mut() {
                unversioned_pat(pat);
            }
        }
        Pat::TupleStruct { path, items } => {
            *path = unversioned(path);
            items.iter_mut().for_each(unversioned_pat);
        }
        Pat::Unit(path) => *path = unversioned(path),
    }
}

/// [R80.1-3] The condition of the relation of each pair of inputs of a claim: for each relation,
/// the k-th input of its old type (or a reference to it) and the k-th input of its new type.
/// Each item: the text of the pair and the condition.
fn related_inputs(
    side: &Side,
    step: &Step,
    inline_all: bool,
    decls: &mut Decls,
    slots: &[V],
    types: &[Option<Ty>],
) -> Result<Vec<(String, T)>, Stop> {
    let mut related = Vec::new();
    let inputs = decls.inputs.clone();
    // The value of an input, or the target of a reference input, with its type.
    let target = |value: &V, ty: &Ty| -> Option<(V, Ty)> {
        match ty.get()? {
            IrTy::Ref(_, inner) => match value {
                V::Ptr(loc) if loc.path.is_empty() => Some((slots.get(loc.slot)?.clone(), ty.at(*inner))),
                _ => None,
            },
            _ => Some((value.clone(), ty.clone())),
        }
    };
    for relation in relations().iter() {
        let Some((old_ty, new_ty)) = relation.types() else { continue };
        if fits(&old_ty, &new_ty, 0) {
            continue;
        }
        let of = |wanted: &Ty| -> Vec<(String, V)> {
            inputs
                .iter()
                .filter_map(|(name, value, ty)| {
                    target(value, ty)
                        .filter(|(_, ty)| fits(wanted, ty, 0))
                        .map(|(value, _)| (name.clone(), value))
                })
                .collect()
        };
        let (olds, news) = (of(&old_ty), of(&new_ty));
        for ((old_name, old_value), (new_name, new_value)) in olds.into_iter().zip(news) {
            let term = relation_run(side, step, inline_all, decls, slots, types, relation, old_value, new_value, true)?;
            related.push((format!("`{}({old_name}, {new_name})`", relation.short()), term));
        }
    }
    Ok(related)
}

/// [R80.1-5] The cause of a claim whose relations hold for no pair of its inputs (an `unsat`
/// answer for the declarations, the assumptions, and the relations alone). `None`: no relation,
/// or a pair exists, or the solver gives no answer.
fn vacuous(solver: &Solver, body: &str, related: &[(String, T)], queries: &mut usize) -> Option<String> {
    if related.is_empty() {
        return None;
    }
    *queries += 1;
    match solver.check(&format!("{body}(assert true)\n"), &[]) {
        Ok((_, Answer::Unsat)) => Some(format!(
            "vacuous: the relation {} holds for no pair of the inputs, so the claim proves nothing (a relation is a hint, never an assumption)",
            related.iter().map(|(text, _)| text.as_str()).collect::<Vec<_>>().join(" and ")
        )),
        _ => None,
    }
}

/// [R80.1-4] The check of an empty `#[same]` claim on one item whose parameter types or result
/// type differ in the two versions, with the relations of the intent files (`with_relations`).
/// For each pair of inputs that correspond (one input for a parameter of one type; an old value
/// and a new value that the relation of the two types holds for), the two outcomes must
/// correspond: the same exit and kind of panic, the same effects, equal results of one type, and
/// related results of two types. The check runs the two bodies as a claim MIR runs them
/// (R78.4-1: each callee in its tree). [R82.1-4] A `&mut` parameter of a type that changes is a
/// place of each version: the related places before the call must give related places after
/// it. [R80.1-5] The proof must depend on each version: a check that stays true for a
/// free result of one version is "claimed".
pub fn check_related(
    solver: &Solver,
    (old_item, new_item): (&str, &str),
    own: &dyn Fn(&str) -> Option<Arc<Ir>>,
    own_std: &BTreeMap<String, Arc<Ir>>,
    old: &Version,
    new: &Version,
    budget: Option<crate::budget::Budget>,
) -> PropertyCheck {
    let (mut checked, steps) = crate::budget::with(budget, || {
        with_intent_model(|| related_in(solver, (old_item, new_item), own, own_std, old, new))
    });
    checked.steps = steps;
    checked
}

fn related_in(
    solver: &Solver,
    (old_item, new_item): (&str, &str),
    own: &dyn Fn(&str) -> Option<Arc<Ir>>,
    own_std: &BTreeMap<String, Arc<Ir>>,
    old: &Version,
    new: &Version,
) -> PropertyCheck {
    let started = Instant::now();
    let reads = vec![format!("{BEFORE}{old_item}"), format!("{AFTER}{new_item}")];
    let done = |verdict: ClaimVerdict, depends: Vec<String>, queries: usize| PropertyCheck {
        verdict,
        reads: reads.clone(),
        depends,
        queries,
        millis: started.elapsed().as_millis(),
        steps: 0,
    };
    let (old_ir, new_ir) = match item_forms((old_item, new_item), old, new) {
        Ok(forms) => forms,
        Err(cause) => return done(ClaimVerdict::Claimed { cause }, Vec::new(), 0),
    };
    // The forms of the trees with the prefixes (the rules of `run_claim_in`).
    let cache: RefCell<BTreeMap<String, Option<Arc<Ir>>>> = RefCell::new(BTreeMap::new());
    let workspace = |name: &str| -> Option<Arc<Ir>> {
        if let Some(found) = cache.borrow().get(name) {
            return found.clone();
        }
        let form = match record_name(name) {
            (BEFORE, rest) => (old.workspace)(rest).map(|ir| Arc::new(prefixed(&ir, BEFORE))),
            (AFTER, rest) => (new.workspace)(rest).map(|ir| Arc::new(prefixed(&ir, AFTER))),
            _ => own(name),
        };
        cache.borrow_mut().insert(name.to_string(), form.clone());
        form
    };
    let std = prefixed_std(own_std, old, new);
    let changed = |name: &str| match record_name(name) {
        (BEFORE, rest) => (old.changed)(rest),
        (AFTER, rest) => (new.changed)(rest),
        _ => false,
    };
    let rename = |text: &str| -> String {
        match record_name(text) {
            (BEFORE, rest) if !(old.changed)(rest) => text[BEFORE.len()..].to_string(),
            (AFTER, rest) if !(new.changed)(rest) => text[AFTER.len()..].to_string(),
            _ => text.to_string(),
        }
    };
    let old_side = Side {
        ir: Arc::new(prefixed(&old_ir, BEFORE)),
        workspace: &workspace,
        std: &std,
        rename: &rename,
    };
    let new_side = Side {
        ir: Arc::new(prefixed(&new_ir, AFTER)),
        workspace: &workspace,
        std: &std,
        rename: &rename,
    };
    let step = Step {
        changed: &changed,
        changed_names: &[],
    };
    let names = (format!("{BEFORE}{old_item}"), format!("{AFTER}{new_item}"));
    let mut queries = 0;
    let related = Related {
        solver,
        old: &old_side,
        new: &new_side,
        step: &step,
        names: &names,
    };
    let verdict = related.verdict(&mut queries);
    let depends = if matches!(verdict, ClaimVerdict::Proved { .. }) {
        vec![names.0.clone(), names.1.clone()]
    } else {
        Vec::new()
    };
    done(verdict, depends, queries)
}

/// The forms of the two items, or the cause why Semilla has no form of one of them.
fn item_forms((old_item, new_item): (&str, &str), old: &Version, new: &Version) -> Result<(Arc<Ir>, Arc<Ir>), String> {
    let (Some(old_ir), Some(new_ir)) = ((old.workspace)(old_item), (new.workspace)(new_item)) else {
        return Err("the item has no form in each version".into());
    };
    for ir in [&old_ir, &new_ir] {
        if let Some(cause) = &ir.u {
            return Err(format!("Semilla has no form of the item ({cause})"));
        }
    }
    Ok((old_ir, new_ir))
}

/// The small callees of the standard library: the own forms, then the forms of each version
/// with its prefix, and the forms of each version without a prefix where no form is there.
fn prefixed_std(own_std: &BTreeMap<String, Arc<Ir>>, old: &Version, new: &Version) -> BTreeMap<String, Arc<Ir>> {
    let mut std: BTreeMap<String, Arc<Ir>> = own_std.clone();
    for (prefix, version) in [(BEFORE, old), (AFTER, new)] {
        for (key, form) in version.std {
            std.insert(format!("{prefix}{key}"), Arc::new(prefixed(form, prefix)));
            std.entry(key.clone()).or_insert_with(|| form.clone());
        }
    }
    std
}

/// The two sides of a relation check, the step, and the names of the two items.
struct Related<'a> {
    solver: &'a Solver,
    old: &'a Side<'a>,
    new: &'a Side<'a>,
    step: &'a Step<'a>,
    names: &'a (String, String),
}

impl Related<'_> {
    /// The verdict of the relation: the first try, the second try, and the check for a free
    /// result of each version.
    fn verdict(&self, queries: &mut usize) -> ClaimVerdict {
        let (mut verdict, _) = self.once(false, None, queries);
        let mut inline_all = false;
        // [R67.3-1] The second try inlines each callee with a form.
        if matches!(&verdict, ClaimVerdict::Claimed { cause } if !crate::budget::is_stop(cause)) {
            let second = self.once(true, None, queries);
            if !matches!(second.0, ClaimVerdict::Claimed { .. }) {
                verdict = second.0;
                inline_all = true;
            }
        }
        // [R80.1-5] A relation never makes a proof by itself: the proof must fail for a free result
        // of each version.
        if let ClaimVerdict::Proved { method } = verdict.clone()
            && let Some(cause) = self.free_result_cause(&method, inline_all, queries)
        {
            verdict = ClaimVerdict::Claimed { cause };
        }
        verdict
    }

    /// The cause why a proof by `method` does not hold: the check is also true, or gives no
    /// result, for a free result of one version. `None` if the proof holds.
    fn free_result_cause(&self, method: &str, inline_all: bool, queries: &mut usize) -> Option<String> {
        for (old_side_free, name) in [(true, &self.names.0), (false, &self.names.1)] {
            let (found, _) = self.once(inline_all, Some(old_side_free), queries);
            let cause = match found {
                ClaimVerdict::False { .. } => continue,
                ClaimVerdict::Claimed { cause } if cause.starts_with(NO_EXACT) => continue,
                ClaimVerdict::Proved { .. } => format!(
                    "the check is true for any result of `{name}`: the relations alone make it true, and a relation is a hint, never an assumption (the check alone is true by {method})"
                ),
                ClaimVerdict::Claimed { cause } => format!("the check that the proof depends on `{name}` gives no result: {cause}"),
            };
            return Some(cause);
        }
        None
    }
}

/// True if a value has a reference to one of the slots.
fn points_into(value: &V, slots: &[usize]) -> bool {
    match value {
        V::Ptr(loc) => slots.contains(&loc.slot),
        V::Tup(items) => items.iter().any(|item| points_into(item, slots)),
        V::Enum { f, .. } => f.iter().flatten().any(|item| points_into(item, slots)),
        _ => false,
    }
}

/// The values of the terms of two outcomes for the inputs of a model (a second query with the
/// inputs fixed), for the text of a false result.
fn outcome_values(
    solver: &Solver,
    decls: &Decls,
    related: &[(String, T)],
    symbols: &[String],
    model: &BTreeMap<String, String>,
    outs: [&PathOut; 2],
    queries: &mut usize,
) -> BTreeMap<String, String> {
    let mut list = Vec::new();
    for out in outs {
        if let Exit::Return(value) = &out.exit {
            list.push(value.clone());
        }
        list.extend(out.after.iter().cloned());
    }
    model_values(solver, decls, related, symbols, model, &list, queries)
}

/// The values of the terms of a list of values for the inputs of a model (a second query with
/// the inputs fixed).
fn model_values(
    solver: &Solver,
    decls: &Decls,
    related: &[(String, T)],
    symbols: &[String],
    model: &BTreeMap<String, String>,
    list: &[V],
    queries: &mut usize,
) -> BTreeMap<String, String> {
    let mut values = model.clone();
    let mut wanted = Vec::new();
    for value in list {
        terms_of(value, &mut wanted);
    }
    if wanted.is_empty() {
        return values;
    }
    let mut fixed = String::new();
    for line in &decls.lines {
        fixed.push_str(line);
        fixed.push('\n');
    }
    for line in &decls.assume {
        let _ = writeln!(fixed, "(assert {line})");
    }
    for (_, term) in related {
        let _ = writeln!(fixed, "(assert {})", term.s);
    }
    for symbol in symbols {
        if let Some(value) = model.get(symbol)
            && symbol.starts_with("|in ")
            && !value.contains("!val!")
        {
            let _ = writeln!(fixed, "(assert (= {symbol} {value}))");
        }
    }
    let mut names = Vec::new();
    for (index, term) in wanted.iter().enumerate() {
        let sort = list.iter().flat_map(flatten).find(|(_, found)| found.s == *term).map(|(sort, _)| sort);
        let Some(sort) = sort else { continue };
        let _ = writeln!(fixed, "(define-fun |w{index}| () {sort} {term})");
        names.push((format!("|w{index}|"), term.clone()));
    }
    *queries += 1;
    let request: Vec<String> = names.iter().map(|(name, _)| name.clone()).collect();
    if let Ok((_, Answer::Sat(found))) = solver.check(&fixed, &request) {
        let found: BTreeMap<String, String> = found.into_iter().collect();
        for (name, term) in &names {
            if let Some(value) = found.get(name) {
                values.insert(term.clone(), value.clone());
            }
        }
    }
    values
}

/// [R80.1-5] A free value of a type for the free outcome of a version: a free function of the
/// inputs (as `call_value`), and a reference is a new place with a free value (a returned
/// reference of a free outcome refers to a value that no input gives).
#[allow(clippy::too_many_arguments)]
fn free_value(
    decls: &mut Decls,
    ty: &Ty,
    name: &str,
    args: &[T],
    sorts: &[String],
    slots: &mut Vec<V>,
    types: &mut Vec<Option<Ty>>,
    depth: usize,
) -> Result<V, Stop> {
    if depth > 6 {
        return Err(Stop("a free result of a deep type".into()));
    }
    Ok(match ty.get().cloned() {
        Some(IrTy::Ref(_, inner)) => {
            let target = free_value(decls, &ty.at(inner), &format!("{name}t"), args, sorts, slots, types, depth + 1)?;
            slots.push(target);
            types.push(Some(ty.at(inner)));
            V::Ptr(Loc {
                slot: slots.len() - 1,
                path: Vec::new(),
            })
        }
        Some(IrTy::Tuple(items)) => {
            let mut values = Vec::new();
            for (index, item) in items.iter().enumerate() {
                values.push(free_value(
                    decls,
                    &ty.at(*item),
                    &format!("{name}f{index}"),
                    args,
                    sorts,
                    slots,
                    types,
                    depth + 1,
                )?);
            }
            V::Tup(values)
        }
        Some(IrTy::Adt { e: false, v, .. }) => {
            let mut values = Vec::new();
            for (index, item) in v.first().cloned().unwrap_or_default().iter().enumerate() {
                values.push(free_value(
                    decls,
                    &ty.at(*item),
                    &format!("{name}f{index}"),
                    args,
                    sorts,
                    slots,
                    types,
                    depth + 1,
                )?);
            }
            V::Tup(values)
        }
        Some(IrTy::Adt { e: true, v, d, dt, .. }) => {
            let (w, ds) = discriminants(&ty.ir, &d, dt);
            let discriminant = Ty {
                ir: Arc::new(Ir {
                    t: vec![IrTy::Int(w, false)],
                    ..Ir::default()
                }),
                id: 0,
            };
            let V::Bv(discr, _) = call_value(decls, &discriminant, &format!("{name}d"), args, sorts, 0)? else {
                return Err(Stop("a free discriminant".into()));
            };
            let valid: Vec<String> = ds.iter().map(|value| format!("(= {} {})", discr.s, bv_lit(*value, w).s)).collect();
            if !valid.is_empty() {
                decls.assume.push(format!("(or {} false)", valid.join(" ")));
            }
            let mut fields = Vec::new();
            for (vi, variant) in v.iter().enumerate() {
                let mut values = Vec::new();
                for (index, item) in variant.iter().enumerate() {
                    values.push(free_value(
                        decls,
                        &ty.at(*item),
                        &format!("{name}v{vi}f{index}"),
                        args,
                        sorts,
                        slots,
                        types,
                        depth + 1,
                    )?);
                }
                fields.push(values);
            }
            V::Enum { d: discr, w, ds, f: fields }
        }
        _ => call_value(decls, ty, name, args, sorts, 0)?,
    })
}
