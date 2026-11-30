//! The parts of the check of a claim: its inputs, its failed paths, the solver query, and the
//! text of a false claim.

use std::fmt::Write as _;

use semilla_intent::{Claim, Expr};

use super::{Branches, ClaimVerdict, Eval, Fail, Lookup, NO_EXACT, Out, Shown, Val, World, fail, ty_text};
use crate::mir::{
    Answer, BTreeMap, Exit, IrTy, SeqE, Solver, Stop, T, Ty, V, and, bv_lit, flatten, input, lit_bool, lit_bv, not, terms_of, value_text,
};

/// The query of the failed paths of a claim: one failure term `|fN|` for each path.
pub(super) struct FailQuery<'q> {
    pub(super) solver: &'q Solver,
    pub(super) text: String,
    pub(super) symbols: Vec<String>,
    /// The failure condition, the world, and the outcome of each failed path.
    pub(super) fails: Vec<(T, World, Out)>,
}

impl FailQuery<'_> {
    /// The first failed path that the model makes true.
    pub(super) fn pick(&self, model: &BTreeMap<String, String>) -> Option<usize> {
        (0..self.fails.len()).find(|index| model.get(&format!("|f{index}|")).map(String::as_str) == Some("true"))
    }
}

impl<L: Lookup> Eval<'_, '_, L> {
    /// The bodies that the claim calls first: their forms have the types of the claim.
    pub(super) fn note_reads(&mut self, body: &Expr) {
        let mut calls = Vec::new();
        semilla_intent::calls_of(body, &mut calls);
        for (version, name) in calls {
            if self.tree(version).workspace.body(&name).is_some() {
                self.reads.insert((version, name));
            }
        }
    }

    /// The world of the claim: one input for each parameter, in the order of the parameters.
    pub(super) fn claim_world(&mut self, claim: &Claim) -> Result<World, Fail> {
        let mut world = World::default();
        let mut muts = Vec::new();
        for (name, ty, place) in &claim.func.params {
            let (ty, ver) = self.resolve_type(ty).map_err(|error| match error {
                Fail::Error(mut error) => {
                    if error.place.line == 0 {
                        error.place = place.clone();
                    }
                    Fail::Error(error)
                }
                other @ Fail::Claimed(_) => other,
            })?;
            let value = input(&mut self.decls, &ty, name, &mut world.slots, &mut world.types, &mut muts, 0)
                .map_err(|Stop(cause)| Fail::Claimed(format!("the parameter `{name}`: {cause}")))?;
            self.decls.inputs.push((name.clone(), value.clone(), ty.clone()));
            world.env.push((name.clone(), Val { v: value, ty, ver }));
        }
        Ok(world)
    }

    /// The branches of the body on which the claim fails: a `false` value, a panic, or an abort.
    pub(super) fn failed_paths(body: &Expr, branches: Branches) -> Result<Vec<(T, World, Out)>, Fail> {
        let mut fails: Vec<(T, World, Out)> = Vec::new();
        for (world, out) in branches {
            match &out {
                Out::Val(value) => {
                    let V::Bool(term) = &value.v else {
                        return Err(fail(
                            &body.place,
                            format!(
                                "the body of a claim must be a `bool` expression; it has the type `{}`",
                                ty_text(&value.ty)
                            ),
                        ));
                    };
                    let failed = and(&[and(&world.pc), not(term)]);
                    if lit_bool(&failed) != Some(false) {
                        fails.push((failed, world, out));
                    }
                }
                Out::Panic { .. } | Out::Abort(_) => {
                    let failed = and(&world.pc);
                    if lit_bool(&failed) != Some(false) {
                        fails.push((failed, world, out));
                    }
                }
            }
        }
        Ok(fails)
    }

    /// The query text and its symbols: the declarations, a failure term for each path, the
    /// assumptions, and the assertion that one path fails.
    pub(super) fn fail_query<'q>(&self, solver: &'q Solver, fails: Vec<(T, World, Out)>) -> FailQuery<'q> {
        let mut text = String::new();
        for line in &self.decls.lines {
            text.push_str(line);
            text.push('\n');
        }
        for (index, (failed, _, _)) in fails.iter().enumerate() {
            let _ = writeln!(text, "(define-fun |f{index}| () Bool {})", failed.s);
        }
        for line in &self.decls.assume {
            let _ = writeln!(text, "(assert {line})");
        }
        if self.decls.consts.len() > 1 {
            let _ = writeln!(text, "(assert (distinct {}))", self.decls.consts.join(" "));
        }
        let _ = writeln!(
            text,
            "(assert (or {} false))",
            (0..fails.len()).map(|index| format!("|f{index}|")).collect::<Vec<_>>().join(" ")
        );
        let mut symbols: Vec<String> = Vec::new();
        for (_, value, _) in &self.decls.inputs {
            terms_of(value, &mut symbols);
        }
        for slot in self
            .decls
            .inputs
            .iter()
            .filter_map(|(_, value, _)| if let V::Ptr(loc) = value { Some(loc.slot) } else { None })
        {
            if let Some(found) = fails.first().and_then(|(_, world, _)| world.slots.get(slot)) {
                terms_of(found, &mut symbols);
            }
        }
        symbols.extend((0..fails.len()).map(|index| format!("|f{index}|")));
        FailQuery {
            solver,
            text,
            symbols,
            fails,
        }
    }

    /// [R67.3-2] A false claim needs an exact model (design 61.4). An exact failed path can
    /// exist next to an inexact one: the query then asks for an exact path only.
    pub(super) fn exact_model(
        query: &FailQuery,
        index: usize,
        model: BTreeMap<String, String>,
        queries: &mut usize,
    ) -> Result<(usize, BTreeMap<String, String>), Fail> {
        if query.fails[index].0.x {
            return Ok((index, model));
        }
        let fails = &query.fails;
        let exact: Vec<usize> = (0..fails.len()).filter(|index| fails[*index].0.x).collect();
        let mut found = None;
        if !exact.is_empty() {
            let mut only = query.text.clone();
            let _ = writeln!(
                only,
                "(assert (or {} false))",
                exact.iter().map(|index| format!("|f{index}|")).collect::<Vec<_>>().join(" ")
            );
            *queries += 1;
            if let Ok((_, Answer::Sat(other))) = query.solver.check(&only, &query.symbols) {
                let other: BTreeMap<String, String> = other.into_iter().collect();
                if let Some(at) = query.pick(&other).filter(|at| fails[*at].0.x) {
                    found = Some((at, other));
                }
            }
        }
        found.ok_or_else(|| Fail::Claimed(NO_EXACT.into()))
    }

    /// A model with a small input if one exists: the bounds on the numbers and on the
    /// sequences grow step by step.
    pub(super) fn small_model(
        &self,
        query: &FailQuery,
        index: usize,
        mut model: BTreeMap<String, String>,
        queries: &mut usize,
    ) -> BTreeMap<String, String> {
        let numbers: Vec<(String, u32)> = self
            .decls
            .inputs
            .iter()
            .flat_map(|(_, value, _)| flatten(value))
            .filter_map(|(sort, term)| {
                let w: u32 = sort.strip_prefix("(_ BitVec ")?.trim_end_matches(')').parse().ok()?;
                (w > 8 && !term.s.ends_with(".d|")).then_some((term.s, w))
            })
            .collect();
        let short = |most: usize, bound: u128| -> Vec<String> {
            let mut list = Vec::new();
            for (symbol, e) in &self.decls.seqs {
                list.push(format!("(<= (seq.len {symbol}) {most})"));
                if let SeqE::Bv(w) = e {
                    for at in 0..most {
                        list.push(format!(
                            "(=> (< {at} (seq.len {symbol})) (bvule (seq.nth {symbol} {at}) {}))",
                            bv_lit(bound, *w).s
                        ));
                    }
                }
            }
            list
        };
        let selected = format!("(assert |f{index}|)\n");
        for (bound, most) in [(1u128, 0usize), (1, 2), (10, 3), (1000, 4)] {
            if numbers.is_empty() && self.decls.seqs.is_empty() {
                break;
            }
            let mut list: Vec<String> = numbers
                .iter()
                .map(|(term, w)| format!("(bvule {term} {})", bv_lit(bound, *w).s))
                .collect();
            list.extend(short(most, bound));
            let narrow = format!("{}{selected}(assert (and {} true))\n", query.text, list.join(" "));
            *queries += 1;
            if let Ok((_, Answer::Sat(found))) = query.solver.check(&narrow, &query.symbols) {
                model = found.into_iter().collect();
                break;
            }
        }
        model
    }

    /// The values of the model, and the values of the calls on the failed path with the inputs
    /// of the model; also the values of their arguments for the suggested test (R75.1-3).
    pub(super) fn call_values(
        &self,
        query: &FailQuery,
        world: &World,
        model: &BTreeMap<String, String>,
        queries: &mut usize,
    ) -> BTreeMap<String, String> {
        let mut wanted: Vec<(String, String)> = Vec::new();
        let mut parts: Vec<V> = Vec::new();
        for (_, shown) in &world.shown {
            if let Shown::Value(value, _) = shown {
                parts.push(value.clone());
            }
        }
        for call in &world.runs {
            for arg in &call.args {
                parts.push(arg.v.clone());
                if let V::Ptr(loc) = &arg.v
                    && let Some(target) = world.slots.get(loc.slot)
                {
                    parts.push(target.clone());
                }
            }
        }
        for value in &parts {
            for (sort, term) in flatten(value) {
                if lit_bv(&term).is_none() && lit_bool(&term).is_none() && !wanted.iter().any(|(_, known)| *known == term.s) {
                    wanted.push((sort, term.s));
                }
            }
        }
        let mut values = model.clone();
        if !wanted.is_empty() {
            let mut fixed = String::new();
            for line in &self.decls.lines {
                fixed.push_str(line);
                fixed.push('\n');
            }
            for line in &self.decls.assume {
                let _ = writeln!(fixed, "(assert {line})");
            }
            for symbol in &query.symbols {
                if let Some(value) = model.get(symbol)
                    && symbol.starts_with("|in ")
                    && !value.contains("!val!")
                {
                    let _ = writeln!(fixed, "(assert (= {symbol} {value}))");
                }
            }
            let mut request = Vec::new();
            for (at, (sort, term)) in wanted.iter().enumerate() {
                let _ = writeln!(fixed, "(define-fun |w{at}| () {sort} {term})");
                request.push(format!("|w{at}|"));
            }
            *queries += 1;
            if let Ok((_, Answer::Sat(found))) = query.solver.check(&fixed, &request) {
                let found: BTreeMap<String, String> = found.into_iter().collect();
                for (at, (_, term)) in wanted.iter().enumerate() {
                    if let Some(value) = found.get(&format!("|w{at}|")) {
                        values.insert(term.clone(), value.clone());
                    }
                }
            }
        }
        values
    }

    /// The verdict of a false claim: its input, the outcome of the failed path with the values
    /// of its calls, and the suggested test.
    pub(super) fn false_claim(&self, world: &World, out: &Out, values: &BTreeMap<String, String>) -> ClaimVerdict {
        let shown_input = |value: &V, ty: &Ty| -> String {
            match (value, ty.get()) {
                (V::Ptr(loc), Some(IrTy::Ref(_, inner))) if loc.path.is_empty() => format!(
                    "&{}",
                    world
                        .slots
                        .get(loc.slot)
                        .map_or_else(|| "?".into(), |target| value_text(target, Some(&ty.at(*inner)), values))
                ),
                _ => value_text(value, Some(ty), values),
            }
        };
        let input = self
            .decls
            .inputs
            .iter()
            .map(|(name, value, ty)| format!("{name} = {}", shown_input(value, ty)))
            .collect::<Vec<_>>()
            .join(", ");
        let input = if input.is_empty() { "the input of the claim".to_string() } else { input };
        let mut parts: Vec<String> = world
            .shown
            .iter()
            .map(|(call, shown)| match shown {
                Shown::Value(value, ty) => format!("`{call}` returns {}", value_text(value, Some(ty), values)),
                Shown::Text(text) => format!("`{call}` {text}"),
            })
            .collect();
        parts.dedup();
        let head = match out {
            Out::Val(_) => "the body is false".to_string(),
            Out::Panic { kind, msg, at, .. } => format!(
                "`{at}` panics ({}) outside `panics`",
                crate::mir::panic_text(&Exit::Panic {
                    kind: kind.clone(),
                    args: Vec::new(),
                    msg: msg.clone()
                })
            ),
            Out::Abort(at) => format!("`{at}` aborts"),
        };
        let detail = if parts.is_empty() {
            head
        } else {
            format!("{head}: {}", parts.join("; "))
        };
        let run = self.run_case(world, values);
        ClaimVerdict::False { input, detail, run }
    }
}
