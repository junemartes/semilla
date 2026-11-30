//! The inputs and the solver query of one claim run.

use std::fmt::Write as _;

use super::{
    Answer, BTreeMap, BTreeSet, ClaimVerdict, Decls, Exit, Lookup, PathOut, Property, Solver, Stop, T, Ty, V, and, input, model_values,
    no_exact_cause, not, panic_text, terms_of, trace_case, vacuous, value_text,
};

/// A claim that the check cannot prove, with its cause.
pub(super) fn claimed(cause: String) -> ClaimVerdict {
    ClaimVerdict::Claimed { cause }
}

/// The parameters of a claim as inputs of the check.
pub(super) struct ClaimInputs {
    pub(super) slots: Vec<V>,
    pub(super) types: Vec<Option<Ty>>,
    pub(super) muts: Vec<usize>,
    pub(super) inputs: Vec<V>,
}

impl ClaimInputs {
    /// Declares one input for each parameter of the claim, in the order of the parameters.
    pub(super) fn declare<L: Lookup>(property: &Property<L>, decls: &mut Decls) -> Result<Self, String> {
        let mut out = Self {
            slots: Vec::new(),
            types: Vec::new(),
            muts: Vec::new(),
            inputs: Vec::new(),
        };
        for local in 1..=property.ir.a {
            let Some(id) = property.ir.l.get(local) else {
                return Err("the form of the claim has no type for a parameter".into());
            };
            let name = property.ir.n.get(local - 1).cloned().unwrap_or_else(|| format!("_{local}"));
            let ty = Ty {
                ir: property.ir.clone(),
                id: *id,
            };
            match input(decls, &ty, &name, &mut out.slots, &mut out.types, &mut out.muts, 0) {
                Ok(value) => {
                    decls.inputs.push((name, value.clone(), ty));
                    out.inputs.push(value);
                }
                Err(Stop(cause)) => return Err(cause),
            }
        }
        Ok(out)
    }
}

/// The solver query of a claim: an input and a path that returns `false`, panics, or aborts.
pub(super) struct ClaimQuery<'a> {
    pub(super) solver: &'a Solver,
    pub(super) decls: &'a Decls,
    pub(super) related: &'a [(String, T)],
    pub(super) slots: &'a [V],
    /// The paths of the claim that the query checks.
    pub(super) outs: Vec<&'a PathOut>,
    /// The failure condition of each path of `outs`, in the same order.
    pub(super) fails: Vec<T>,
}

impl<'a> ClaimQuery<'a> {
    /// The failure condition of each path, or the cause of a path that the check does not model.
    pub(super) fn fails_of(outs: &[&'a PathOut]) -> Result<Vec<T>, String> {
        outs.iter()
            .map(|out| match &out.exit {
                Exit::Return(V::Bool(value)) => Ok(and(&[out.pc.clone(), not(value)])),
                Exit::Return(_) => Err("the claim does not return a `bool` value that the check models".into()),
                Exit::Panic { .. } | Exit::Abort => Ok(out.pc.clone()),
                Exit::Cut => Err("a loop in the claim".into()),
            })
            .collect()
    }

    /// The declarations, the failure terms, and the assumptions of the query.
    fn body(&self) -> String {
        let mut body = String::new();
        for line in &self.decls.lines {
            body.push_str(line);
            body.push('\n');
        }
        for (index, fail) in self.fails.iter().enumerate() {
            let _ = writeln!(body, "(define-fun |f{index}| () Bool {})", fail.s);
        }
        for line in &self.decls.assume {
            let _ = writeln!(body, "(assert {line})");
        }
        if self.decls.consts.len() > 1 {
            let _ = writeln!(body, "(assert (distinct {}))", self.decls.consts.join(" "));
        }
        for (_, term) in self.related {
            let _ = writeln!(body, "(assert {})", term.s);
        }
        body
    }

    /// The symbols of the inputs (and of the targets of the pointer inputs), then `names`.
    fn symbols(&self, names: &[String]) -> Vec<String> {
        let mut symbols: Vec<String> = Vec::new();
        for (_, value, _) in &self.decls.inputs {
            terms_of(value, &mut symbols);
            if let V::Ptr(loc) = value
                && let Some(target) = self.slots.get(loc.slot)
            {
                terms_of(target, &mut symbols);
            }
        }
        symbols.extend(names.iter().cloned());
        symbols
    }

    /// Runs the query and gives the verdict of the claim.
    pub(super) fn verdict(&self, inlined: &BTreeSet<String>, queries: &mut usize) -> ClaimVerdict {
        let mut body = self.body();
        // [R80.1-5] A relation is a hint, never an assumption: a relation that holds for no pair of
        // the inputs makes each claim true, so such a claim proves nothing.
        if let Some(cause) = vacuous(self.solver, &body, self.related, queries) {
            return claimed(cause);
        }
        let names: Vec<String> = (0..self.fails.len()).map(|index| format!("|f{index}|")).collect();
        let _ = writeln!(body, "(assert (or {} false))", names.join(" "));
        let symbols = self.symbols(&names);
        *queries += 1;
        let answer = match self.solver.check(&body, &symbols) {
            Ok((_, answer)) => answer,
            Err(error) => return claimed(format!("the solver failed: {error}")),
        };
        match answer {
            Answer::Unsat => ClaimVerdict::Proved {
                method: if inlined.is_empty() {
                    "SMT".into()
                } else {
                    format!(
                        "SMT after inlining {}",
                        inlined.iter().map(|name| format!("`{name}`")).collect::<Vec<_>>().join(", ")
                    )
                },
            },
            Answer::Unknown(reason) => claimed(format!("the solver gave no answer ({reason})")),
            Answer::Sat(model) => self.false_verdict(&model.into_iter().collect(), &symbols, queries),
        }
    }

    /// The verdict for a model of the query: a false claim with its input, or no exact result.
    fn false_verdict(&self, model: &BTreeMap<String, String>, symbols: &[String], queries: &mut usize) -> ClaimVerdict {
        // [R61.4-2] The failed path must be exact: its condition and its failure use only
        // the inputs and the literals.
        let failed = self
            .outs
            .iter()
            .copied()
            .zip(&self.fails)
            .enumerate()
            .find(|(index, _)| model.get(&format!("|f{index}|")).map(String::as_str) == Some("true"));
        let no_exact = || no_exact_cause(self.decls);
        let Some((_, (out, fail))) = failed else { return claimed(no_exact()) };
        // [R80.1-3] The relation of the inputs must be exact too: else the input of the
        // model can be a pair that the relation does not hold for.
        if !fail.x || !out.pc.x || self.related.iter().any(|(_, term)| !term.x) {
            return claimed(no_exact());
        }
        let input = self
            .decls
            .inputs
            .iter()
            .map(|(name, value, ty)| format!("{name} = {}", value_text(value, Some(ty), model)))
            .collect::<Vec<_>>()
            .join(", ");
        let detail = match &out.exit {
            Exit::Panic { .. } => format!("the claim panics ({})", panic_text(&out.exit)),
            Exit::Abort => "the claim aborts".to_string(),
            _ => "the claim returns `false`".to_string(),
        };
        let list = trace_values(out);
        let values = model_values(self.solver, self.decls, self.related, symbols, model, &list, queries);
        let run = trace_case(out, &values).map(Box::new);
        ClaimVerdict::False { input, detail, run }
    }
}

/// [R82.3-1] The values of the calls of a version on the failed path, in order: the suggested test.
fn trace_values(out: &PathOut) -> Vec<V> {
    let mut list = Vec::new();
    for entry in &out.trace {
        for (value, _, target) in &entry.args {
            list.push(value.clone());
            list.extend(target.iter().cloned());
        }
        list.extend(entry.result.iter().cloned());
        list.extend(entry.after.iter().map(|(_, value)| value.clone()));
    }
    list
}
