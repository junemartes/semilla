//! [R80.1-4] One run of the two bodies of a relation check on corresponding inputs, and the
//! query.

use std::fmt::Write as _;

mod model;

use super::super::claim::ClaimVerdict;
use super::free::FreeValues;
use super::{
    Answer, Arc, BTreeSet, Decls, Exit, Ir, Lookup, LoopMode, Model, PathOut, Paths, Related, Side, Start, Stop, T, Ty, V, flatten, input, lit_bool,
    method, not, or, outcome_differs, points_into, same_type, sym_name, t, terms_of, vacuous,
};

/// The parameters of the two versions: the input values of each version, the parameters whose
/// type changes, and the `&mut` places of these parameters.
#[derive(Default)]
struct Params {
    old_inputs: Vec<V>,
    new_inputs: Vec<V>,
    /// Each parameter whose type changes: its name, and the value and the type of each version.
    pairs: Vec<(String, V, Ty, V, Ty)>,
    /// [R82.1-4] The `&mut` places of a parameter whose type changes: one place of each version.
    /// The old side writes its place only and the new side its place only, so each side has its
    /// own list of `&mut` places (the k-th place of the two lists is one parameter).
    old_only: Vec<usize>,
    new_only: Vec<usize>,
}

/// One run of a relation check while it grows: the declarations, the memory of the inputs, and
/// the `&mut` places of each version.
struct Once<'r, 'a, L: Lookup> {
    rel: &'r Related<'a, L>,
    inline_all: bool,
    decls: Decls,
    slots: Vec<V>,
    types: Vec<Option<Ty>>,
    /// Each `&mut` place of the inputs.
    muts: Vec<usize>,
    /// The `&mut` places of the old version and of the new version.
    old_muts: Vec<usize>,
    new_muts: Vec<usize>,
    /// The positions of the places of two versions in the two lists, with their two types.
    mut_pairs: Vec<(usize, usize, usize)>,
    /// The result types of the old version and of the new version.
    rb: Ty,
    ra: Ty,
}

/// The paths of the two versions and the terms of the query.
struct Query<'q> {
    a: &'q Paths,
    b: &'q Paths,
    /// The term that the outcomes of each pair of paths do not correspond.
    differs: &'q [Vec<T>],
    related: &'q [(String, T)],
    symbols: &'q [String],
}

impl<L: Lookup> Related<'_, L> {
    /// [R80.1-4] One run of the two bodies on corresponding inputs, and the query. `free`: the
    /// side whose outcome is a free function of its inputs (true: the old side), for the rule
    /// R80.1-5.
    pub(super) fn once(&self, inline_all: bool, free: Option<bool>, queries: &mut usize) -> (ClaimVerdict, BTreeSet<String>) {
        let claimed = |cause: String| (ClaimVerdict::Claimed { cause }, BTreeSet::new());
        let (fo, fnew) = (self.old.ir.clone(), self.new.ir.clone());
        if fo.a != fnew.a || fo.l.len() <= fo.a || fnew.l.len() <= fnew.a {
            return claimed("the count of the parameters changes: an empty `#[same]` claim pairs each parameter with the parameter at its place; a property claim states the new parameters".into());
        }
        let mut once = Once::new(self, inline_all, &fo, &fnew);
        let params = match once.params(&fo, &fnew) {
            Ok(params) => params,
            Err(cause) => return claimed(cause),
        };
        once.set_mut_lists(&params);
        // [R80.1-3] The inputs of two types: each pair that their relation holds for.
        let related = match once.relate_pairs(&params.pairs) {
            Ok(related) => related,
            Err(cause) => return claimed(cause),
        };
        let free_out = match free.map(|is_old| once.free_outcome(is_old, &params)) {
            Some(Ok(paths)) => Some(paths),
            Some(Err(cause)) => return claimed(cause),
            None => None,
        };
        let (a, b) = once.run_sides(free, free_out.as_ref(), &params);
        let mut inlined = a.inlined.clone();
        inlined.extend(b.inlined.iter().cloned());
        if let Some((_, cause)) = a.stops.first().or(b.stops.first()) {
            return (ClaimVerdict::Claimed { cause: cause.clone() }, inlined);
        }
        if let Some(cause) = crate::budget::stop() {
            return (ClaimVerdict::Claimed { cause: cause.into() }, inlined);
        }
        once.decide(&a, &b, &related, inlined, queries)
    }
}

impl<'r, 'a, L: Lookup> Once<'r, 'a, L> {
    /// The model of the runs of one side of the relation check.
    fn model(&self, side: &'a Side<'a, L>) -> Model<'a, L> {
        Model::new(side, self.rel.step, self.inline_all)
    }

    fn new(rel: &'r Related<'a, L>, inline_all: bool, fo: &Arc<Ir>, fnew: &Arc<Ir>) -> Once<'r, 'a, L> {
        Once {
            rel,
            inline_all,
            decls: Decls::default(),
            slots: Vec::new(),
            types: Vec::new(),
            muts: Vec::new(),
            old_muts: Vec::new(),
            new_muts: Vec::new(),
            mut_pairs: Vec::new(),
            rb: Ty { ir: fo.clone(), id: fo.l[0] },
            ra: Ty {
                ir: fnew.clone(),
                id: fnew.l[0],
            },
        }
    }

    /// The input values of the parameters of the two versions.
    fn params(&mut self, fo: &Arc<Ir>, fnew: &Arc<Ir>) -> Result<Params, String> {
        let mut params = Params::default();
        for local in 1..=fo.a {
            self.param(fo, fnew, local, &mut params)?;
        }
        Ok(params)
    }

    /// The input values of one parameter: one value for a parameter whose type stays, and one
    /// value of each version for a parameter whose type changes.
    fn param(&mut self, fo: &Arc<Ir>, fnew: &Arc<Ir>, local: usize, params: &mut Params) -> Result<(), String> {
        let (tb, ta) = (
            Ty {
                ir: fo.clone(),
                id: fo.l[local],
            },
            Ty {
                ir: fnew.clone(),
                id: fnew.l[local],
            },
        );
        let name = fnew.n.get(local - 1).cloned().unwrap_or_else(|| format!("_{local}"));
        if same_type(&tb, &ta, 0, &|text: &str| self.rel.old.workspace.rename(text)) {
            let value = input(&mut self.decls, &ta, &name, &mut self.slots, &mut self.types, &mut self.muts, 0).map_err(|Stop(cause)| cause)?;
            self.decls.inputs.push((name, value.clone(), ta));
            params.old_inputs.push(value.clone());
            params.new_inputs.push(value);
            return Ok(());
        }
        let (vb, va) = match (
            self.side_input(&tb, format!("{name}_before"), &mut params.old_only),
            self.side_input(&ta, format!("{name}_after"), &mut params.new_only),
        ) {
            (Ok(vb), Ok(va)) => (vb, va),
            (Err(Stop(cause)), _) | (_, Err(Stop(cause))) => return Err(cause),
        };
        if params.old_only.len() != params.new_only.len() {
            return Err(format!("the parameter `{name}` has another count of `&mut` places in the two versions"));
        }
        params.old_inputs.push(vb.clone());
        params.new_inputs.push(va.clone());
        params.pairs.push((name, vb, tb, va, ta));
        Ok(())
    }

    /// The input value of one version of a parameter whose type changes. Its `&mut` places go
    /// to `only`.
    fn side_input(&mut self, ty: &Ty, text: String, only: &mut Vec<usize>) -> Result<V, Stop> {
        let start = self.muts.len();
        let value = input(&mut self.decls, ty, &text, &mut self.slots, &mut self.types, &mut self.muts, 0)?;
        only.extend(self.muts[start..].iter().copied());
        self.decls.inputs.push((text, value.clone(), ty.clone()));
        Ok(value)
    }

    /// Sets the `&mut` places of each version and the pairs of places of the parameters whose
    /// type changes.
    fn set_mut_lists(&mut self, params: &Params) {
        self.old_muts = self.muts.iter().copied().filter(|slot| !params.new_only.contains(slot)).collect();
        self.new_muts = self.muts.iter().copied().filter(|slot| !params.old_only.contains(slot)).collect();
        self.mut_pairs = params
            .old_only
            .iter()
            .zip(&params.new_only)
            .filter_map(|(b, a)| Some((self.old_muts.iter().position(|slot| slot == b)?, *b, *a)))
            .collect();
    }

    /// The relation term of each parameter whose type changes.
    fn relate_pairs(&mut self, pairs: &[(String, V, Ty, V, Ty)]) -> Result<Vec<(String, T)>, String> {
        pairs
            .iter()
            .map(|(name, vb, tb, va, ta)| {
                match self
                    .model(self.rel.old)
                    .relate_values(&mut self.decls, &self.slots, &self.types, (vb, tb), (va, ta), true)
                {
                    Ok(term) => Ok((format!("of the parameter `{name}`"), term)),
                    Err(Stop(cause)) => Err(format!("the parameter `{name}`: {cause}")),
                }
            })
            .collect()
    }

    /// [R80.1-5] A free outcome of one version: its result and the value behind each `&mut`
    /// parameter are free functions of its inputs (a reference: a new place with a free value).
    /// It has no effect: a free effect differs from each outcome of the other version, so the
    /// test would pass for a check that uses no result of the version.
    fn free_outcome(&mut self, is_old: bool, params: &Params) -> Result<Paths, String> {
        let inputs = if is_old { &params.old_inputs } else { &params.new_inputs };
        let mut deep: Vec<V> = inputs.clone();
        for value in inputs {
            if let V::Ptr(loc) = value
                && let Some(target) = self.slots.get(loc.slot)
            {
                deep.push(target.clone());
            }
        }
        let (name, ret) = if is_old {
            (&self.rel.names.0, &self.rb)
        } else {
            (&self.rel.names.1, &self.ra)
        };
        let flat: Vec<T> = deep.iter().flat_map(flatten).map(|(_, term)| term).collect();
        let sorts: Vec<String> = deep.iter().flat_map(flatten).map(|(sort, _)| sort).collect();
        let key = format!("free_{}_{}", if is_old { "before" } else { "after" }, sym_name(name));
        let value = FreeValues {
            decls: &mut self.decls,
            args: &flat,
            sorts: &sorts,
            slots: &mut self.slots,
            types: &mut self.types,
        }
        .value(ret, &format!("r_{key}"), 0)
        .map_err(|Stop(cause)| cause)?;
        let list = if is_old { self.old_muts.clone() } else { self.new_muts.clone() };
        let after = list
            .iter()
            .enumerate()
            .map(|(index, slot)| {
                let Some(ty) = self.types.get(*slot).cloned().flatten() else {
                    return Err("a `&mut` parameter with no type".to_string());
                };
                FreeValues {
                    decls: &mut self.decls,
                    args: &flat,
                    sorts: &sorts,
                    slots: &mut self.slots,
                    types: &mut self.types,
                }
                .value(&ty, &format!("m{index}_{key}"), 0)
                .map_err(|Stop(cause)| cause)
            })
            .collect::<Result<Vec<_>, String>>()?;
        Ok(Paths {
            outs: vec![PathOut {
                pc: t("true"),
                effects: Vec::new(),
                trace: Vec::new(),
                calls: Vec::new(),
                exit: Exit::Return(value),
                after,
                cut: None,
            }],
            stops: Vec::new(),
            inlined: BTreeSet::new(),
        })
    }

    /// The paths of the old version and of the new version: the free outcome for the free
    /// side, and a run of the body for each other side.
    fn run_sides(&mut self, free: Option<bool>, free_out: Option<&Paths>, params: &Params) -> (Paths, Paths) {
        let rel = self.rel;
        let a = match (free, free_out) {
            (Some(true), Some(found)) => Paths {
                outs: found.outs.clone(),
                stops: Vec::new(),
                inlined: BTreeSet::new(),
            },
            _ => self.model(rel.old).run_side(
                &mut self.decls,
                &Start {
                    inputs: &params.old_inputs,
                    slots: &self.slots,
                    types: &self.types,
                    muts: &self.old_muts,
                    old: true,
                },
                LoopMode::Plain,
            ),
        };
        let b = match (free, free_out) {
            (Some(false), Some(found)) => Paths {
                outs: found.outs.clone(),
                stops: Vec::new(),
                inlined: BTreeSet::new(),
            },
            _ => self.model(rel.new).run_side(
                &mut self.decls,
                &Start {
                    inputs: &params.new_inputs,
                    slots: &self.slots,
                    types: &self.types,
                    muts: &self.new_muts,
                    old: false,
                },
                LoopMode::Plain,
            ),
        };
        (a, b)
    }

    /// The query of the pairs of paths whose outcomes do not correspond, and its verdict.
    fn decide(
        mut self,
        a: &Paths,
        b: &Paths,
        related: &[(String, T)],
        inlined: BTreeSet<String>,
        queries: &mut usize,
    ) -> (ClaimVerdict, BTreeSet<String>) {
        let same_result = same_type(&self.rb, &self.ra, 0, &|text: &str| self.rel.old.workspace.rename(text));
        let mut defines = Vec::new();
        for (at_a, x) in a.outs.iter().enumerate() {
            defines.push(format!("(define-fun |pa{at_a}| () Bool {})", x.pc.s));
        }
        for (at_b, y) in b.outs.iter().enumerate() {
            defines.push(format!("(define-fun |pb{at_b}| () Bool {})", y.pc.s));
        }
        let (differs, alternatives) = match self.differences(a, b, same_result) {
            Ok(found) => found,
            Err(cause) => return (ClaimVerdict::Claimed { cause }, inlined),
        };
        let body = match self.query_body(&defines, related, &alternatives, queries) {
            Ok(body) => body,
            Err(cause) => return (ClaimVerdict::Claimed { cause }, inlined),
        };
        let symbols = self.symbols(a, b);
        *queries += 1;
        let answer = match self.rel.solver.check(&body, &symbols) {
            Ok((_, answer)) => answer,
            Err(error) => {
                return (
                    ClaimVerdict::Claimed {
                        cause: format!("the solver failed: {error}"),
                    },
                    inlined,
                );
            }
        };
        match answer {
            Answer::Unsat => (ClaimVerdict::Proved { method: method(&inlined) }, inlined),
            Answer::Unknown(reason) if crate::budget::is_stop(&reason) => (ClaimVerdict::Claimed { cause: reason }, inlined),
            Answer::Unknown(reason) => (
                ClaimVerdict::Claimed {
                    cause: format!("the solver gave no answer ({reason})"),
                },
                inlined,
            ),
            Answer::Sat(model) => {
                let query = Query {
                    a,
                    b,
                    differs: &differs,
                    related,
                    symbols: &symbols,
                };
                (self.false_result(&query, &model.into_iter().collect(), queries), inlined)
            }
        }
    }

    /// The term of each pair of paths whose outcomes do not correspond, by the path of the old
    /// version and the path of the new version, and the alternatives of the query.
    fn differences(&mut self, a: &Paths, b: &Paths, same_result: bool) -> Result<(Vec<Vec<T>>, Vec<String>), String> {
        let mut alternatives = Vec::new();
        let differs = a
            .outs
            .iter()
            .enumerate()
            .map(|(at_a, x)| {
                b.outs
                    .iter()
                    .enumerate()
                    .map(|(at_b, y)| {
                        let d = self.pair_differs(x, y, same_result)?;
                        if lit_bool(&d) != Some(false) {
                            alternatives.push(format!("(and |pa{at_a}| |pb{at_b}| {})", d.s));
                        }
                        Ok(d)
                    })
                    .collect::<Result<Vec<_>, String>>()
            })
            .collect::<Result<Vec<_>, String>>()?;
        Ok((differs, alternatives))
    }

    /// The term that the outcomes of a path of the old version and a path of the new version do
    /// not correspond.
    fn pair_differs(&mut self, x: &PathOut, y: &PathOut, same_result: bool) -> Result<T, String> {
        let (mut xs, mut ys) = (x.clone(), y.clone());
        let places = self.mut_places(x, y, &mut xs, &mut ys)?;
        let d = match (&x.exit, &y.exit) {
            (Exit::Return(vx), Exit::Return(vy)) if !same_result => {
                if points_into(vx, &self.muts) || points_into(vy, &self.muts) {
                    return Err("a result that refers to a `&mut` parameter, with a relation (the pointer memory of batch 13e)".into());
                }
                xs.exit = Exit::Return(V::Unit);
                ys.exit = Exit::Return(V::Unit);
                let rest = outcome_differs(&xs, &ys);
                match self
                    .model(self.rel.old)
                    .relate_values(&mut self.decls, &self.slots, &self.types, (vx, &self.rb), (vy, &self.ra), true)
                {
                    Ok(holds) => or(&[rest, not(&holds), or(&places)]),
                    Err(Stop(cause)) => return Err(format!("the result: {cause}")),
                }
            }
            _ => or(&[outcome_differs(&xs, &ys), or(&places)]),
        };
        Ok(d)
    }

    /// [R82.1-4] The places of a parameter whose type changes are related after the call (on
    /// each exit: the values behind the `&mut` parameters are a part of a panic too); each other
    /// place keeps the rule of the equivalence check (equal values). Returns the term that each
    /// related place does not correspond, and sets these places to `()` in `xs` and `ys`.
    fn mut_places(&mut self, x: &PathOut, y: &PathOut, xs: &mut PathOut, ys: &mut PathOut) -> Result<Vec<T>, String> {
        let mut places = Vec::new();
        for (position, slot_b, slot_a) in &self.mut_pairs {
            let (Some(vx), Some(vy)) = (x.after.get(*position), y.after.get(*position)) else {
                continue;
            };
            let (Some(Some(tx)), Some(Some(ty))) = (self.types.get(*slot_b), self.types.get(*slot_a)) else {
                continue;
            };
            match self
                .model(self.rel.old)
                .relate_values(&mut self.decls, &self.slots, &self.types, (vx, tx), (vy, ty), true)
            {
                Ok(holds) => places.push(not(&holds)),
                Err(Stop(cause)) => {
                    return Err(format!(
                        "the place `{}` after the call: {cause}",
                        self.decls
                            .mut_names
                            .iter()
                            .find(|(at, _)| at == slot_b)
                            .map_or("*_", |(_, name)| name.as_str())
                    ));
                }
            }
            xs.after[*position] = V::Unit;
            ys.after[*position] = V::Unit;
        }
        Ok(places)
    }

    /// The text of the query: the declarations, the assumptions, the relations, and the
    /// alternatives. Returns the cause when the relations are vacuous.
    fn query_body(&self, defines: &[String], related: &[(String, T)], alternatives: &[String], queries: &mut usize) -> Result<String, String> {
        let mut body = String::new();
        for line in self.decls.lines.iter().chain(defines) {
            body.push_str(line);
            body.push('\n');
        }
        for line in &self.decls.assume {
            let _ = writeln!(body, "(assert {line})");
        }
        if self.decls.consts.len() > 1 {
            let _ = writeln!(body, "(assert (distinct {}))", self.decls.consts.join(" "));
        }
        for (_, term) in related {
            let _ = writeln!(body, "(assert {})", term.s);
        }
        if let Some(cause) = vacuous(self.rel.solver, &body, related, queries) {
            return Err(cause);
        }
        let _ = writeln!(body, "(assert (or {} false))", alternatives.join(" "));
        Ok(body)
    }

    /// The symbols of the model: the terms of each input and of the place behind it, and the
    /// path conditions.
    fn symbols(&self, a: &Paths, b: &Paths) -> Vec<String> {
        let mut symbols: Vec<String> = Vec::new();
        for (_, value, _) in &self.decls.inputs {
            terms_of(value, &mut symbols);
            if let V::Ptr(loc) = value
                && let Some(target) = self.slots.get(loc.slot)
            {
                terms_of(target, &mut symbols);
            }
        }
        symbols.extend((0..a.outs.len()).map(|at_a| format!("|pa{at_a}|")));
        symbols.extend((0..b.outs.len()).map(|at_b| format!("|pb{at_b}|")));
        symbols
    }
}
