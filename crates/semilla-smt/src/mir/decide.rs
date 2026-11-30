//! The query of a check after the runs of the two sides: an input and a pair of paths with
//! different outcomes.

use std::fmt::Write as _;

use super::{
    Answer, BTreeMap, BTreeSet, CallList, Decls, Exit, IrTy, Lookup, PathOut, Paths, SeqE, Side, Solver, T, Ty, V, Verdict, bv_lit, call_order,
    flatten, lit_bool, method, outcome_differs, outcome_text, past_deadline, run_case, stop_cause, terms_of, value_text,
};

/// The runs of the two sides of a check and the inputs that they share.
pub(super) struct Decide<'d, L: Lookup> {
    pub(super) solver: &'d Solver,
    pub(super) old: &'d Side<'d, L>,
    pub(super) new: &'d Side<'d, L>,
    pub(super) inline_all: bool,
    pub(super) decls: &'d Decls,
    pub(super) a: &'d Paths,
    pub(super) b: &'d Paths,
    pub(super) slots: &'d [V],
    pub(super) types: &'d [Option<Ty>],
    pub(super) muts: &'d [usize],
}

/// The query text, its symbols, and the difference term of each pair of paths.
struct PairQuery {
    body: String,
    symbols: Vec<String>,
    /// The difference of the outcomes of the old path `[i]` and the new path `[j]`.
    differs: Vec<Vec<T>>,
}

impl<L: Lookup> Decide<'_, L> {
    /// The verdict of the check, and the callees that the two runs inlined.
    pub(super) fn decide(&self, queries: &mut usize) -> (Verdict, BTreeSet<String>) {
        let mut inlined = self.a.inlined.clone();
        inlined.extend(self.b.inlined.iter().cloned());
        let verdict = self.verdict(&inlined, queries);
        (verdict, inlined)
    }

    fn verdict(&self, inlined: &BTreeSet<String>, queries: &mut usize) -> Verdict {
        let query = self.pair_query();
        *queries += 1;
        let answer = match self.solver.check(&query.body, &query.symbols) {
            Ok((_, answer)) => answer,
            Err(error) => {
                return Verdict::NotDecided {
                    cause: format!("the solver failed: {error}"),
                };
            }
        };
        match answer {
            Answer::Unsat => {
                // The closure bodies that the check proved equivalent (design 66, part A).
                let method = if self.decls.links.is_empty() {
                    method(inlined)
                } else {
                    format!("{} and equivalent closure bodies {}", method(inlined), self.decls.links.join(", "))
                };
                Verdict::Equivalent { method }
            }
            // [R77.2-1] A query that the budget or the safety time limit stops stops the check.
            Answer::Unknown(reason) if crate::budget::is_stop(&reason) => Verdict::NotDecided { cause: reason },
            Answer::Unknown(reason) => Verdict::NotDecided {
                cause: format!("the solver gave no answer ({reason})"),
            },
            Answer::Sat(model) => self.sat_verdict(&query, model.into_iter().collect(), inlined, queries),
        }
    }

    /// The query: an input and a pair of paths with different outcomes.
    fn pair_query(&self) -> PairQuery {
        let (a, b, decls) = (self.a, self.b, self.decls);
        let mut defines = Vec::new();
        let mut pairs = Vec::new();
        for (at_a, x) in a.outs.iter().enumerate() {
            defines.push(format!("(define-fun |pa{at_a}| () Bool {})", x.pc.s));
        }
        for (at_b, y) in b.outs.iter().enumerate() {
            defines.push(format!("(define-fun |pb{at_b}| () Bool {})", y.pc.s));
        }
        let mut differs: Vec<Vec<T>> = Vec::new();
        for (at_a, x) in a.outs.iter().enumerate() {
            let mut row = Vec::new();
            for (at_b, y) in b.outs.iter().enumerate() {
                let d = outcome_differs(x, y);
                if lit_bool(&d) != Some(false) {
                    pairs.push(format!("(and |pa{at_a}| |pb{at_b}| {})", d.s));
                }
                row.push(d);
            }
            differs.push(row);
        }
        let mut body = String::new();
        for line in &decls.lines {
            body.push_str(line);
            body.push('\n');
        }
        for line in &defines {
            body.push_str(line);
            body.push('\n');
        }
        for line in &decls.assume {
            let _ = writeln!(body, "(assert {line})");
        }
        if decls.consts.len() > 1 {
            let _ = writeln!(body, "(assert (distinct {}))", decls.consts.join(" "));
        }
        let _ = writeln!(body, "(assert (or {} false))", pairs.join(" "));
        let mut symbols: Vec<String> = Vec::new();
        for (_, value, _) in &decls.inputs {
            terms_of(value, &mut symbols);
            // The target of a reference input.
            if let V::Ptr(loc) = value
                && let Some(target) = self.slots.get(loc.slot)
            {
                terms_of(target, &mut symbols);
            }
        }
        symbols.extend((0..a.outs.len()).map(|at_a| format!("|pa{at_a}|")));
        symbols.extend((0..b.outs.len()).map(|at_b| format!("|pb{at_b}|")));
        PairQuery { body, symbols, differs }
    }

    /// The verdict for a model of the query: a difference with its input, or no verdict.
    fn sat_verdict(&self, query: &PairQuery, model: BTreeMap<String, String>, inlined: &BTreeSet<String>, queries: &mut usize) -> Verdict {
        let model = match self.small_model(query, model, queries) {
            Ok(model) => model,
            Err(verdict) => return verdict,
        };
        let pick = |prefix: &str, count: usize| (0..count).find(|index| model.get(&format!("|{prefix}{index}|")).map(String::as_str) == Some("true"));
        let (Some(at_a), Some(at_b)) = (pick("pa", self.a.outs.len()), pick("pb", self.b.outs.len())) else {
            return Verdict::NotDecided {
                cause: "the model of the solver has no pair of paths".into(),
            };
        };
        let (x, y) = (&self.a.outs[at_a], &self.b.outs[at_b]);
        // The model is a real input only if the two path conditions and the difference use
        // only the modeled inputs.
        if !(x.pc.x && y.pc.x && query.differs[at_a][at_b].x) {
            return self.inexact_verdict(x, y, inlined);
        }
        let values = match self.outcome_values(query, &model, x, y, queries) {
            Ok(values) => values,
            Err(verdict) => return verdict,
        };
        self.different(x, y, &values)
    }

    /// A model with a small input if one exists (an input with small numbers is easier to
    /// read), or the stop of the check at its deadline.
    fn small_model(&self, query: &PairQuery, mut model: BTreeMap<String, String>, queries: &mut usize) -> Result<BTreeMap<String, String>, Verdict> {
        let decls = self.decls;
        // The numbers of the inputs, and of the target of each reference input.
        let targets: Vec<V> = decls
            .inputs
            .iter()
            .filter_map(|(_, value, _)| {
                if let V::Ptr(loc) = value {
                    self.slots.get(loc.slot).cloned()
                } else {
                    None
                }
            })
            .collect();
        let numbers: Vec<(String, u32)> = decls
            .inputs
            .iter()
            .map(|(_, value, _)| value)
            .chain(targets.iter())
            .flat_map(flatten)
            .filter_map(|(sort, term)| {
                let w: u32 = sort.strip_prefix("(_ BitVec ")?.trim_end_matches(')').parse().ok()?;
                (w > 8 && !term.s.ends_with(".d|")).then_some((term.s, w))
            })
            .collect();
        // A sequence input has at most `most` elements, each at most `bound` (design 64,
        // part C: a short list with small numbers is easier to read).
        let short = |most: usize, bound: u128| -> Vec<String> {
            let mut list = Vec::new();
            for (symbol, e) in &decls.seqs {
                list.push(format!("(<= (seq.len {symbol}) {most})"));
                if let SeqE::Bv(w) = e {
                    for index in 0..most {
                        list.push(format!(
                            "(=> (< {index} (seq.len {symbol})) (bvule (seq.nth {symbol} {index}) {}))",
                            bv_lit(bound, *w).s
                        ));
                    }
                }
            }
            list
        };
        let upto = |bound: u128, most: usize| -> Vec<String> {
            let mut list: Vec<String> = numbers
                .iter()
                .map(|(term, w)| format!("(bvule {term} {})", bv_lit(bound, *w).s))
                .collect();
            list.extend(short(most, bound));
            list
        };
        let mut tries = vec![upto(1, 2), upto(10, 3), upto(1000, 4)];
        if !decls.seqs.is_empty() {
            // The shortest sequences first.
            tries.insert(0, upto(1, 1));
            tries.insert(0, upto(1, 0));
        }
        let mut small: Vec<String> = numbers
            .iter()
            .map(|(term, w)| {
                format!(
                    "(or (bvule {term} {}) (bvuge {term} {}))",
                    bv_lit(1000, *w).s,
                    bv_lit(u128::MAX - 999, *w).s
                )
            })
            .collect();
        small.extend(short(4, 1000));
        tries.push(small.clone());
        if !small.is_empty() {
            // First the smallest numbers that are not negative (at most 1, 10, 1000), then
            // small numbers of each sign (Decided by Claude, 61.10: a small input is easier
            // to read).
            for list in &tries {
                if past_deadline() {
                    return Err(Verdict::NotDecided { cause: stop_cause().into() });
                }
                let narrow = format!("{}(assert (and {}))\n", query.body, list.join(" "));
                *queries += 1;
                if let Ok((_, Answer::Sat(found))) = self.solver.check(&narrow, &query.symbols) {
                    model = found.into_iter().collect();
                    break;
                }
            }
        }
        Ok(model)
    }

    /// The cause of a model that is not a real input: a change of the call order, or a
    /// difference that depends on a value that the check does not model.
    fn inexact_verdict(&self, x: &PathOut, y: &PathOut, inlined: &BTreeSet<String>) -> Verdict {
        // The same calls in a different order (design 61.12, C3).
        // The pair of the model first, then each pair of paths that return (the model can
        // select a pair of paths that stop at different calls).
        let returns = |paths: &[PathOut]| {
            paths
                .iter()
                .filter(|out| matches!(out.exit, Exit::Return(_)))
                .map(|out| out.calls.clone())
                .collect::<Vec<_>>()
        };
        let others = returns(&self.a.outs)
            .into_iter()
            .flat_map(|p| returns(&self.b.outs).into_iter().map(move |q| (p.clone(), q)));
        let names = |list: &[(String, String)]| list.iter().map(|(name, _)| (name.clone(), String::new())).collect::<Vec<_>>();
        let pairs: Vec<(CallList, CallList)> = std::iter::once((x.calls.clone(), y.calls.clone())).chain(others).collect();
        // The names first (two calls that read each other's write have other inputs on
        // the two sides), then the names with the inputs (one callee with other inputs).
        let by_name = pairs.iter().find_map(|(p, q)| call_order(&names(p), &names(q)));
        if let Some(moved) = by_name.or_else(|| pairs.iter().find_map(|(p, q)| call_order(p, q))) {
            return Verdict::NotDecided {
                cause: format!("the order of the calls changes: {}", moved.join(", ")),
            };
        }
        let base = "the difference depends on the result of a call or on a value that the check does not model";
        let cause = if self.inline_all {
            base.to_string()
        } else if inlined.is_empty() {
            format!("{base} (no callee inlined)")
        } else {
            format!("{base} (only the changed callees and the small helpers of the standard library inlined)")
        };
        Verdict::NotDecided { cause }
    }

    /// The values of the two outcomes: a second query with the inputs of the model.
    fn outcome_values(
        &self,
        query: &PairQuery,
        model: &BTreeMap<String, String>,
        x: &PathOut,
        y: &PathOut,
        queries: &mut usize,
    ) -> Result<BTreeMap<String, String>, Verdict> {
        let mut wanted = Vec::new();
        for out in [x, y] {
            if let Exit::Return(value) = &out.exit {
                terms_of(value, &mut wanted);
            }
            for value in &out.after {
                terms_of(value, &mut wanted);
            }
        }
        let mut fixed = String::new();
        for line in &self.decls.lines {
            fixed.push_str(line);
            fixed.push('\n');
        }
        // The assumptions fix the parts of an input that the model does not give (the length
        // of a sequence, design 64).
        for line in &self.decls.assume {
            let _ = writeln!(fixed, "(assert {line})");
        }
        for symbol in &query.symbols {
            // A value of an opaque sort (`Opaque!val!0`) has no text for an assertion.
            if let Some(value) = model.get(symbol)
                && symbol.starts_with("|in ")
                && !value.contains("!val!")
            {
                let _ = writeln!(fixed, "(assert (= {symbol} {value}))");
            }
        }
        let mut values = model.clone();
        if past_deadline() {
            return Err(Verdict::NotDecided { cause: stop_cause().into() });
        }
        if !wanted.is_empty() {
            // A name for each term: the solver gives the value of a name.
            let mut names = Vec::new();
            for (index, term) in wanted.iter().enumerate() {
                let sort_text = [x, y].iter().find_map(|out| {
                    let mut all: Vec<(String, T)> = out.after.iter().flat_map(flatten).collect();
                    if let Exit::Return(value) = &out.exit {
                        all.extend(flatten(value));
                    }
                    all.into_iter().find(|(_, found)| found.s == *term).map(|(sort_text, _)| sort_text)
                });
                let Some(sort_text) = sort_text else { continue };
                let _ = writeln!(fixed, "(define-fun |w{index}| () {sort_text} {term})");
                names.push((format!("|w{index}|"), term.clone()));
            }
            *queries += 1;
            let request: Vec<String> = names.iter().map(|(name, _)| name.clone()).collect();
            if let Ok((_, Answer::Sat(found))) = self.solver.check(&fixed, &request) {
                let found: BTreeMap<String, String> = found.into_iter().collect();
                for (name, term) in &names {
                    if let Some(value) = found.get(name) {
                        values.insert(term.clone(), value.clone());
                    }
                }
            }
        }
        Ok(values)
    }

    /// The verdict of a difference: the input, the outcome of each version, and the
    /// suggested test.
    fn different(&self, x: &PathOut, y: &PathOut, values: &BTreeMap<String, String>) -> Verdict {
        let (old, new, decls, slots, types, muts) = (self.old, self.new, self.decls, self.slots, self.types, self.muts);
        let ret_ty = Ty {
            ir: new.ir.clone(),
            id: new.ir.l[0],
        };
        // A reference input shows its target: `x = &5`.
        let shown = |value: &V, ty: &Ty| -> String {
            match (value, ty.get()) {
                (V::Ptr(loc), Some(IrTy::Ref(_, inner))) if loc.path.is_empty() => {
                    format!("&{}", value_text(&slots[loc.slot], Some(&ty.at(*inner)), values))
                }
                _ => value_text(value, Some(ty), values),
            }
        };
        let input = decls
            .inputs
            .iter()
            .map(|(name, value, ty)| format!("{name} = {}", shown(value, ty)))
            .collect::<Vec<_>>()
            .join(", ");
        let input = if input.is_empty() { "each input".to_string() } else { input };
        let mut_names: Vec<(String, Option<Ty>)> = muts
            .iter()
            .map(|slot| {
                (
                    decls
                        .mut_names
                        .iter()
                        .find(|(at, _)| at == slot)
                        .map_or_else(|| "*_".into(), |(_, name)| name.clone()),
                    types[*slot].clone(),
                )
            })
            .collect();
        let before = outcome_text(
            x,
            Some(&Ty {
                ir: old.ir.clone(),
                id: old.ir.l[0],
            }),
            values,
            y,
            &mut_names,
        );
        let after = outcome_text(y, Some(&ret_ty), values, x, &mut_names);
        let (before, after) = if before == after {
            (format!("{before} (a different effect or value behind a reference)"), after)
        } else {
            (before, after)
        };
        // [R75.1-1] The calls of the suggested test of the difference: the input as Rust
        // expressions, and the pattern of the outcome of each version.
        let run = run_case(
            decls,
            slots,
            types,
            muts,
            (
                x,
                &Ty {
                    ir: old.ir.clone(),
                    id: old.ir.l[0],
                },
            ),
            (y, &ret_ty),
            values,
        );
        Verdict::Different {
            input,
            before,
            after,
            run: Some(Box::new(run)),
        }
    }
}
