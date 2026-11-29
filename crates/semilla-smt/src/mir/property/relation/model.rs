//! The verdict of a relation check for a model of its query: the exact input, the outcomes,
//! and the counterexample for a suggested test.

use super::super::super::claim::ClaimVerdict;
use super::super::{BTreeMap, IrTy, PathOut, Ty, V, no_exact_cause, outcome_text, outcome_values, record_name, run_case, value_text};
use super::{Lookup, Once, Query};

impl<L: Lookup> Once<'_, '_, L> {
    /// The verdict for a model of the query: `False` with an exact input and the outcomes, or
    /// `Claimed` when the input is not exact.
    pub(super) fn false_result(&self, query: &Query<'_>, model: &BTreeMap<String, String>, queries: &mut usize) -> ClaimVerdict {
        let pick = |prefix: &str, count: usize| (0..count).find(|index| model.get(&format!("|{prefix}{index}|")).map(String::as_str) == Some("true"));
        let (Some(at_a), Some(at_b)) = (pick("pa", query.a.outs.len()), pick("pb", query.b.outs.len())) else {
            return ClaimVerdict::Claimed {
                cause: no_exact_cause(&self.decls),
            };
        };
        let (x, y) = (&query.a.outs[at_a], &query.b.outs[at_b]);
        // [R61.4-2] An exact input only: the two paths, the difference, and the relations of
        // the inputs use only the inputs and the literals.
        if !(x.pc.x && y.pc.x && query.differs[at_a][at_b].x && query.related.iter().all(|(_, term)| term.x)) {
            return ClaimVerdict::Claimed {
                cause: no_exact_cause(&self.decls),
            };
        }
        let input = self.input_text(model);
        let values = outcome_values(self.rel.solver, &self.decls, query.related, query.symbols, model, [x, y], queries);
        let before = outcome_text(x, Some(&self.rb), &values, y, &self.mut_names(&self.old_muts));
        let after = outcome_text(y, Some(&self.ra), &values, x, &self.mut_names(&self.new_muts));
        let run = self.counterexample(x, y, &values);
        ClaimVerdict::False {
            input,
            detail: format!("the outcomes do not correspond: before {before}, after {after}"),
            run: Some(Box::new(run)),
        }
    }

    /// The text of the inputs of a model (`a = 1, b = &2`), or `each input`.
    fn input_text(&self, model: &BTreeMap<String, String>) -> String {
        let shown = |value: &V, ty: &Ty| -> String {
            match (value, ty.get()) {
                (V::Ptr(loc), Some(IrTy::Ref(_, inner))) if loc.path.is_empty() => {
                    format!("&{}", value_text(&self.slots[loc.slot], Some(&ty.at(*inner)), model))
                }
                _ => value_text(value, Some(ty), model),
            }
        };
        let input = self
            .decls
            .inputs
            .iter()
            .map(|(name, value, ty)| format!("{name} = {}", shown(value, ty)))
            .collect::<Vec<_>>()
            .join(", ");
        if input.is_empty() { "each input".to_string() } else { input }
    }

    /// [R82.1-4] The name of each place without the mark of its version (`*self`), with the
    /// type of the place of that side.
    fn mut_names(&self, list: &[usize]) -> Vec<(String, Option<Ty>)> {
        list.iter()
            .map(|slot| {
                (
                    self.decls.mut_names.iter().find(|(at, _)| at == slot).map_or_else(
                        || "*_".into(),
                        |(_, name)| name.trim_end_matches("_before").trim_end_matches("_after").to_string(),
                    ),
                    self.types[*slot].clone(),
                )
            })
            .collect()
    }

    /// [R75.1-3] The counterexample for a suggested test: the call of each version with its own
    /// inputs (an input of a type that changes has two values).
    fn counterexample(&self, x: &PathOut, y: &PathOut, values: &BTreeMap<String, String>) -> semilla_core::run::RunCase {
        let (old_case, new_case) = (self.side_case("_after", x, y, values), self.side_case("_before", x, y, values));
        let mut calls = Vec::new();
        for (case, side, name) in [
            (&old_case, semilla_core::run::RunSide::Before, &self.rel.names.0),
            (&new_case, semilla_core::run::RunSide::After, &self.rel.names.1),
        ] {
            if let Some(call) = case.calls.iter().find(|call| call.side == side) {
                let mut call = call.clone();
                call.name = record_name(name).1.to_string();
                calls.push(call);
            }
        }
        semilla_core::run::RunCase {
            calls,
            blind: old_case.blind.or(new_case.blind),
            sequence: false,
        }
    }

    /// The case of one version: the inputs without the ones of the other version (`drop`), with
    /// the names without the mark of the version.
    fn side_case(&self, drop: &str, x: &PathOut, y: &PathOut, values: &BTreeMap<String, String>) -> semilla_core::run::RunCase {
        let mut own = self.decls.clone();
        own.inputs.retain(|(name, ..)| !name.ends_with(drop));
        for (name, ..) in &mut own.inputs {
            if let Some(plain) = name.strip_suffix(if drop == "_after" { "_before" } else { "_after" }) {
                *name = plain.to_string();
            }
        }
        run_case(
            &own,
            &self.slots,
            &self.types,
            if drop == "_after" { &self.old_muts } else { &self.new_muts },
            (x, &self.rb),
            (y, &self.ra),
            values,
        )
    }
}
