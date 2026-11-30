//! A call of a body of the workspace or of the standard library: the inline step, the free
//! behavior of a version, and the call that the check does not inline.

use std::ops::ControlFlow;

use super::{
    Arc, Effect, Frame, INTENT_MODEL, Ir, IrCallee, IrConst, IrOp, IrTy, IrUnwind, Loc, Lookup, MAX_DEPTH, Next, Run, State, Stop, T, Ty, V,
    contains_mut_ref_inside, flatten, free_callee, has_opaque, literal_text, not, short_type, skipped_helper, small_std, sym_name, trait_method, tx,
    type_name, without_closure_places,
};

/// The parts of one call terminator, with the values of its arguments.
pub(super) struct CallSite<'c> {
    pub(super) callee: &'c IrCallee,
    pub(super) args: &'c [IrOp],
    pub(super) values: Vec<V>,
    pub(super) dest_ty: Option<Ty>,
    pub(super) dest_loc: Loc,
    pub(super) target: Option<usize>,
    pub(super) unwind: &'c IrUnwind,
}

/// A call of a closure whose body the check inlines: the callee, the call mode of the body, the
/// values of the arguments, the type of the first argument, and the place of the result.
pub(super) struct ClosureCall<'c> {
    pub(super) callee: &'c IrCallee,
    pub(super) mode: u8,
    pub(super) values: Vec<V>,
    pub(super) first_ty: Option<Ty>,
    pub(super) dest_loc: Loc,
    pub(super) target: Option<usize>,
    pub(super) unwind: &'c IrUnwind,
}

/// A call that the check does not inline: the callee text, its inputs, and the key of its
/// uninterpreted functions.
struct OpaqueCall {
    renamed: String,
    /// The inputs of the call: each argument, and the value behind each reference in it.
    deep: Vec<V>,
    /// The effect of the call on the world, or `None` for a call that gives a value only.
    world: Option<String>,
    stops: bool,
    key: String,
    flat: Vec<T>,
    sorts: Vec<String>,
}

impl<L: Lookup> Run<'_, '_, L> {
    /// [R69.3-1] The message of a panic is a value of its literal pieces: two messages with
    /// other pieces are two different values, and one text gives one value. The call has no
    /// effect (a `const fn` with constant arguments).
    pub(super) fn message_call(&mut self, state: &mut State, args: &[IrOp], values: &[V], dest_loc: &Loc, target: usize) -> Result<Next, Stop> {
        let mut exact = true;
        let mut key = Vec::new();
        let mut pieces = Vec::new();
        for (arg, value) in args.iter().zip(values) {
            for (_, term) in flatten(value) {
                exact &= term.x;
                key.push(term.s);
            }
            if let IrOp::K(IrConst::O(text, ..)) = arg {
                pieces.push(literal_text(text).unwrap_or_else(|| "…".to_string()));
            }
        }
        let symbol = self.opaque_const(&format!("message {}", key.join(" ")));
        self.decls.messages.insert(symbol.clone(), pieces.join(""));
        self.write(state, dest_loc, V::Opq(tx(symbol, exact)))?;
        self.jump(state, target)?;
        Ok(Next::Continue)
    }

    /// A call of a body by its form: the free behavior of a version, the inline step, or a call
    /// that the check does not inline.
    pub(super) fn workspace_call(&mut self, state: &mut State, site: CallSite) -> Result<Next, Stop> {
        let callee = site.callee;
        // [R74.2-1] A call of a version of the item of a claim that the check gives a free
        // behavior: never inlined; its result, its stop, and its effect are free functions of its
        // inputs, other functions for each version.
        let free = callee.w.as_ref().is_some_and(|name| free_callee(name, self.old));
        // A generic callee has the form of its instance (in `std`, by the callee text): the
        // generic form does not know the type arguments.
        let instance_form = if callee.g { self.side.std.get(&callee.p).cloned() } else { None };
        let workspace_form = if callee.g {
            instance_form
        } else {
            callee.w.as_ref().and_then(|name| self.side.workspace.body(name))
        };
        let changed = !free && callee.w.as_ref().is_some_and(|name| self.changes(name));
        let std_form = if callee.w.is_none() && callee.k.is_none() && callee.m.is_none() {
            self.side.std.get(&callee.p).cloned()
        } else {
            None
        };
        if free && let Some(name) = &callee.w {
            let places = Self::free_places(state, &site);
            return self.free_call(state, name, &site, &places);
        }
        let form = if changed {
            workspace_form.clone()
        } else if self.inline_all {
            workspace_form.clone().or(std_form)
        } else {
            // The first try inlines a small helper of the standard library that the check
            // models fully (design 66, part C), unless its inlined body stopped an earlier run
            // of this check (R66.10-4).
            std_form.filter(|form| small_std(form) && !skipped_helper(&callee.p))
        };
        if let Some(form) = form
            && let Some((name, target)) = Self::inline_target(state, callee, &form, changed, site.target)?
        {
            self.push_frame(state, site, form, name, target, changed);
            return Ok(Next::Continue);
        }
        if changed {
            let name = callee.w.clone().unwrap_or_default();
            return Err(Stop(match workspace_form {
                // [R77.3-2] The cause names the reason: no MIR form of the body in this tree.
                None => format!(
                    "the callee `{name}` changes in the step, and this tree has no MIR form of it (no record of the body in this unit, or a record with no form), so the check cannot inline it"
                ),
                Some(_) => format!("the callee `{name}` changes in the step and never returns"),
            }));
        }
        // A call of a trait method that the MIR does not resolve: an impl of the method can
        // change in the step.
        if matches!(callee.m.as_deref(), Some("param" | "dyn"))
            && let Some(method) = trait_method(&callee.p)
            && let Some(name) = self
                .step
                .changed_names
                .iter()
                .find(|name| trait_method(name).is_some_and(|other| other == method))
        {
            return Err(Stop(format!("the impl `{name}` of the trait method changes in the step")));
        }
        self.opaque_call(state, &site)
    }

    /// [R82.1-1] The free behavior writes a free value through each `&mut` argument: a proof
    /// that needs the write of the version depends on the version.
    fn free_places(state: &State, site: &CallSite) -> Vec<(Loc, Ty)> {
        let mut places = Vec::new();
        for (arg, value) in site.args.iter().zip(&site.values) {
            let ty = match arg {
                IrOp::C(place) | IrOp::M(place) => Self::place_ty(state, place),
                IrOp::K(_) | IrOp::R(_) => None,
            };
            if let (V::Ptr(loc), Some(ty)) = (value, ty)
                && let Some(IrTy::Ref(true, inner)) = ty.get()
            {
                places.push((loc.clone(), ty.at(*inner)));
            }
        }
        places
    }

    /// The name and the return block of a form that the inline step inlines, `None` for a form
    /// that it does not inline, or the stop of a form that it cannot inline.
    fn inline_target(state: &State, callee: &IrCallee, form: &Ir, changed: bool, target: Option<usize>) -> Result<Option<(String, usize)>, Stop> {
        let name = callee.w.clone().unwrap_or_else(|| callee.p.clone());
        if let Some(cause) = &form.u {
            return Err(Stop(format!("the callee `{name}` has no form ({cause})")));
        }
        if state.frames.len() > MAX_DEPTH {
            if changed {
                return Err(Stop(format!("the callee `{name}` changes in the step, and the inline step is too deep")));
            }
            return Ok(None);
        }
        if state.frames.iter().any(|frame| frame.name == name) {
            return Err(Stop(format!("a recursive callee `{name}`")));
        }
        Ok(target.map(|target| (name, target)))
    }

    /// Inlines a form: new slots for its locals, the arguments in its parameter slots, and a
    /// new frame that returns to `target`.
    fn push_frame(&mut self, state: &mut State, site: CallSite, form: Arc<Ir>, name: String, target: usize, changed: bool) {
        self.inlined.insert(name.clone());
        let base = state.slots.len();
        for ty in &form.l {
            state.slots.push(V::Undef);
            state.types.push(Some(Ty { ir: form.clone(), id: *ty }));
        }
        for (index, value) in site.values.into_iter().enumerate() {
            if let Some(slot) = state.slots.get_mut(base + 1 + index) {
                *slot = value;
            }
        }
        state.serial += 1;
        state.visits.push((state.serial, 0));
        let helper = !changed && !self.inline_all;
        state.frames.push(Frame {
            ir: form,
            base,
            block: 0,
            stmt: 0,
            ret: Some((site.dest_loc, target, site.unwind.clone())),
            name,
            id: state.serial,
            helper,
            catch: None,
        });
    }

    /// A call that the check does not inline: an effect, or a value (design 64, parts A and B).
    fn opaque_call(&mut self, state: &mut State, site: &CallSite) -> Result<Next, Stop> {
        // A reference inside an argument value: the callee can write through it, unless the
        // summary has no effect on the world. The driver gives the world to each argument with
        // a `&mut` reference inside its value and to each argument with interior mutability,
        // so a call with no such effect only reads through these references (design 66, part
        // A: a closure that captures by shared reference).
        if site.values.iter().any(contains_mut_ref_inside) && site.callee.e.as_ref().is_none_or(|summary| summary.w.is_some()) {
            return Err(Stop("a reference inside an argument of a call".into()));
        }
        let (renamed, deep) = match self.call_inputs(state, site)? {
            ControlFlow::Break(next) => return Ok(next),
            ControlFlow::Continue(found) => found,
        };
        let call = self.opaque_key(state, site, renamed, deep)?;
        let writes = Self::mut_writes(state, site);
        if call.world.is_some() || !writes.is_empty() || call.stops {
            // The key: the direct values of the arguments (a value behind a reference can be
            // the write of an earlier call, so it differs in another order).
            state.calls.push((
                call.renamed.clone(),
                site.values.iter().flat_map(flatten).map(|(_, term)| term.s).collect::<Vec<_>>().join(";"),
            ));
        }
        if call.stops && site.target.is_some() {
            self.stop_path(state, &call, site.unwind)?;
        }
        self.write_places(state, &call, writes)?;
        match site.target {
            None => {
                let mut probe = state.clone();
                if call.world.is_some() {
                    probe.effects.pop();
                }
                self.panic(&mut probe, format!("call `{}`", call.renamed), call.deep, site.unwind);
                Ok(Next::Done)
            }
            Some(target) => {
                let result = match &site.dest_ty {
                    Some(ty) => self.result_value(ty, &format!("r_{}", call.key), &call.flat, &call.sorts, 0)?,
                    None => return Err(Stop("a call result with no type".into())),
                };
                self.write(state, &site.dest_loc, result)?;
                self.jump(state, target)?;
                Ok(Next::Continue)
            }
        }
    }

    /// The callee text and the inputs of a call (the read set), or the result of a call
    /// through a pointer to a closure of the body.
    fn call_inputs(&mut self, state: &mut State, site: &CallSite) -> Result<ControlFlow<Next, (String, Vec<V>)>, Stop> {
        let callee = site.callee;
        let mut renamed = self.side.workspace.rename(&callee.p);
        // The inputs of the call: each argument, and the value behind each reference in it
        // (the read set of the call).
        let mut deep: Vec<V> = site.values.clone();
        // A call through a function pointer (design 66, part A): the pointer is an input. A
        // pointer to a closure of the body: the check inlines the closure.
        if let Some(pointer) = &callee.f {
            let pointer = self.operand(state, pointer)?;
            if let Some(found) = self.pointer_closure(state, &pointer, &site.values, &site.dest_loc, site.target, site.unwind)? {
                return Ok(ControlFlow::Break(found));
            }
            deep.insert(0, pointer);
        }
        for value in &site.values {
            Self::behind(state, value, &mut deep, 0)?;
        }
        // The closure types in the generic arguments of the callee (design 66, part A): the
        // identity of each body is an input of the call, so the name of the callee does not
        // need to name them. Two closures with other bodies give other inputs.
        renamed = without_closure_places(&renamed);
        let mut keys = callee.q.clone();
        keys.sort_by_key(|(_, name)| std::cmp::Reverse(name.len()));
        for (key, name) in &keys {
            let identity = self.closure_identity(key, name, key != name);
            deep.push(V::Opq(identity));
            renamed = renamed.replace(&self.side.workspace.rename(name), "{closure}");
        }
        Ok(ControlFlow::Continue((renamed, deep)))
    }

    /// The effect of a call on the world (in the order of the effects of the path) and the key
    /// of the uninterpreted functions of the call.
    fn opaque_key(&mut self, state: &mut State, site: &CallSite, renamed: String, deep: Vec<V>) -> Result<OpaqueCall, Stop> {
        let world = match &site.callee.e {
            Some(summary) => summary.w.clone(),
            None => Some("no effect summary".to_string()),
        };
        let stops = site.callee.e.as_ref().is_none_or(|summary| summary.p);
        let index = state.effects.len();
        let mut effect_args = deep.clone();
        let key = if world.is_some() {
            // An effect on the world: the k-th effect of the two sides has a result that is a
            // function of the callee, of k, and of the inputs. The two sides must make the same
            // calls of this kind in the same order.
            let drops = Self::unwind_values(state, site.unwind)?;
            effect_args.extend(drops);
            state.effects.push(Effect {
                callee: renamed.clone(),
                args: effect_args.clone(),
            });
            format!("{}_{index}", sym_name(&renamed))
        } else {
            // A value: an uninterpreted function of the callee and of its inputs, the same on
            // the two sides and at each place of the call (R64.2-1).
            format!("{}_v", sym_name(&renamed))
        };
        self.calls += 1;
        let flat: Vec<T> = effect_args.iter().flat_map(flatten).map(|(_, term)| term).collect();
        let sorts: Vec<String> = effect_args.iter().flat_map(flatten).map(|(sort, _)| sort).collect();
        Ok(OpaqueCall {
            renamed,
            deep,
            world,
            stops,
            key,
            flat,
            sorts,
        })
    }

    /// The places that the call writes: the target of each `&mut` argument (R64.3-2).
    fn mut_writes(state: &State, site: &CallSite) -> Vec<(usize, Ty, Loc)> {
        let mut writes: Vec<(usize, Ty, Loc)> = Vec::new();
        for (position, arg) in site.args.iter().enumerate() {
            let Some(arg_ty) = (match arg {
                IrOp::C(place) | IrOp::M(place) => Self::place_ty(state, place),
                IrOp::K(_) | IrOp::R(_) => None,
            }) else {
                continue;
            };
            let Some(IrTy::Ref(true, inner)) = arg_ty.get().cloned() else { continue };
            let Some(V::Ptr(target_loc)) = site.values.get(position).cloned() else {
                continue;
            };
            writes.push((position, arg_ty.at(inner), target_loc));
        }
        writes
    }

    /// A call that can stop (a panic, a loop, an exit): a second path stops at the call. Its
    /// condition and its payload are functions of the inputs (and of the history of the
    /// effects on the world for such a call). A write of an earlier call is visible at the
    /// stop, so a call that can stop has an order with each call that writes (R64.2-3).
    fn stop_path(&mut self, state: &mut State, call: &OpaqueCall, unwind: &IrUnwind) -> Result<(), Stop> {
        let condition = self.result_value(
            &Ty {
                ir: Arc::new(Ir {
                    t: vec![IrTy::Bool],
                    ..Ir::default()
                }),
                id: 0,
            },
            &format!("s_{}", call.key),
            &call.flat,
            &call.sorts,
            0,
        )?;
        let V::Bool(condition) = condition else {
            return Err(Stop("a condition with no `bool` value".into()));
        };
        let mut stopped = state.clone();
        stopped.pc.push(condition.clone());
        self.panic(&mut stopped, format!("call `{}`", call.renamed), call.deep.clone(), unwind);
        // The path on which the call returns keeps the reading of design 61.4: a model of
        // it is exact if its other parts are exact. The path that stops is never exact (the
        // check does not know if the callee stops for this input).
        state.pc.push(tx(not(&condition).s, true));
        Ok(())
    }

    /// Writes a result value of the call through each `&mut` argument.
    fn write_places(&mut self, state: &mut State, call: &OpaqueCall, writes: Vec<(usize, Ty, Loc)>) -> Result<(), Stop> {
        for (position, inner_ty, target_loc) in writes {
            // [R82.2-3] A writer of a type that the check does not model: the place gets a value
            // with no meaning (a free function of the call), and the claim names the write.
            if INTENT_MODEL.with(std::cell::Cell::get) && has_opaque(&inner_ty, 0) {
                let text = format!(
                    "`{}` writes a place of the type `{}`",
                    call.renamed,
                    short_type(&type_name(Some(&inner_ty)))
                );
                if !self.decls.unmodeled.contains(&text) {
                    self.decls.unmodeled.push(text);
                }
            }
            let new = self.result_value(&inner_ty, &format!("w{position}_{}", call.key), &call.flat, &call.sorts, 0)?;
            self.write(state, &target_loc, new)?;
        }
        Ok(())
    }
}
