//! The terminators of a block in a run of a body.

use std::sync::Arc;

use super::{
    Effect, Exit, Ir, IrCallee, IrOp, IrPlace, IrTermKind, IrTy, IrUnwind, Loc, Next, Outcome, PathOut, Run, State, Stop, T, Ty, V, and, bv_lit,
    eq_t, flatten, lit_bool, not, note_helper_stop, or, sym_name, tx,
};

impl Run<'_, '_> {
    pub(super) fn terminator(&mut self, state: &mut State, kind: &IrTermKind, optional: bool) -> Result<Next, Stop> {
        match kind {
            IrTermKind::Goto(target) => {
                self.jump(state, *target)?;
                Ok(Next::Continue)
            }
            IrTermKind::Sw(operand, arms, otherwise) => {
                let value = self.operand(state, operand)?;
                let conditions = Self::switch_conditions(&value, arms, *otherwise)?;
                let states = conditions
                    .into_iter()
                    .filter_map(|(condition, target)| self.switch_branch(state, condition, target))
                    .collect();
                Ok(Next::Fork(states))
            }
            IrTermKind::Ret => self.ret(state),
            IrTermKind::Unreach => Ok(Next::Done),
            IrTermKind::Assert(cond, expected, kind, target, unwind) => {
                let pass = self.assert_pass(state, cond, *expected, optional)?;
                self.assert_fork(state, pass, kind, *target, unwind)
            }
            IrTermKind::Call(callee, args, dest, target, unwind) => self.traced_call(state, callee, args, dest, *target, unwind),
            IrTermKind::Drop(place, target, ty, unwind) => self.drop_term(state, place, *target, ty, unwind),
            IrTermKind::U(cause) => Err(Stop(cause.clone())),
        }
    }

    /// The condition and the target of each arm of a switch on `value`, and last the condition
    /// of `otherwise`: no arm holds.
    fn switch_conditions(value: &V, arms: &[(String, usize)], otherwise: usize) -> Result<Vec<(T, usize)>, Stop> {
        let mut conditions: Vec<(T, usize)> = Vec::new();
        for (text, target) in arms {
            let arm: u128 = text.parse().map_err(|_| Stop("a switch arm with no value".into()))?;
            let condition = match value {
                V::Bool(term) => {
                    if arm == 1 {
                        term.clone()
                    } else {
                        not(term)
                    }
                }
                V::Bv(term, w) => eq_t(term, &bv_lit(arm, *w)),
                _ => return Err(Stop("a switch on a value that the check does not model".into())),
            };
            conditions.push((condition, *target));
        }
        let none = and(&conditions.iter().map(|(condition, _)| not(condition)).collect::<Vec<_>>());
        conditions.push((none, otherwise));
        Ok(conditions)
    }

    /// The state of one arm of a switch, or `None` for an arm that never holds. A jump that
    /// stops adds a stop where its path condition can hold.
    fn switch_branch(&mut self, state: &State, condition: T, target: usize) -> Option<State> {
        if lit_bool(&condition) == Some(false) {
            return None;
        }
        let mut next = state.clone();
        if lit_bool(&condition) != Some(true) {
            next.pc.push(condition);
        }
        match self.jump(&mut next, target) {
            Ok(()) => Some(next),
            Err(Stop(cause)) => {
                let pc = and(&next.pc);
                if lit_bool(&pc) != Some(false) {
                    note_helper_stop(&next);
                    self.stops.push((pc, cause));
                }
                None
            }
        }
    }

    /// The return of a frame: the end of the path in the outer frame, the value of a frame that
    /// catches a panic, or the write of the result in the caller.
    fn ret(&mut self, state: &mut State) -> Result<Next, Stop> {
        let frame = state.frames.pop().unwrap();
        let value = Self::read(
            state,
            &Loc {
                slot: frame.base,
                path: Vec::new(),
            },
        )?;
        match frame.ret {
            None => {
                let after = self.muts.iter().map(|slot| state.slots[*slot].clone()).collect();
                self.outs.push(PathOut {
                    pc: and(&state.pc),
                    effects: state.effects.clone(),
                    trace: state.trace.clone(),
                    calls: state.calls.clone(),
                    exit: Exit::Return(value),
                    after,
                    cut: None,
                });
                Ok(Next::Done)
            }
            Some(_) if frame.catch.is_some() => {
                let catch = frame.catch.clone().expect("a catch");
                self.caught(state, &catch, Outcome::Value(value))
            }
            Some((dest, target, _)) => {
                self.write(state, &dest, value.clone())?;
                // [R82.3-1] The return of an inlined call of the trace.
                if let Some(at) = state
                    .trace
                    .iter()
                    .rposition(|entry| entry.frame == Some(frame.id) && entry.result.is_none())
                {
                    Self::trace_complete(state, at, value);
                }
                self.jump(state, target)?;
                Ok(Next::Continue)
            }
        }
    }

    /// The condition that an assertion passes.
    fn assert_pass(&mut self, state: &mut State, cond: &IrOp, expected: bool, optional: bool) -> Result<T, Stop> {
        let value = self.operand(state, cond)?;
        let V::Bool(c) = value else {
            return Err(Stop("a check of a value that is not a `bool`".into()));
        };
        let mut pass = if expected { c.clone() } else { not(&c) };
        // [R69.1-2] An optional check whose state the driver does not know: it fails only
        // if the code generation keeps it, an unknown flag (never exact).
        if optional {
            let flag = self.flag("overflow checks of an upstream crate");
            pass = or(&[pass, not(&flag)]);
        }
        Ok(pass)
    }

    /// The paths of an assertion: a panic where `pass` can fail, and the jump to `target` where
    /// `pass` can hold.
    fn assert_fork(&mut self, state: &State, pass: T, kind: &str, target: usize, unwind: &IrUnwind) -> Result<Next, Stop> {
        let mut states = Vec::new();
        if lit_bool(&pass) != Some(true) {
            let mut failed = state.clone();
            failed.pc.push(not(&pass));
            self.panic(&mut failed, kind.to_string(), Vec::new(), unwind);
        }
        if lit_bool(&pass) != Some(false) {
            let mut next = state.clone();
            if lit_bool(&pass) != Some(true) {
                next.pc.push(pass);
            }
            self.jump(&mut next, target)?;
            states.push(next);
        }
        Ok(Next::Fork(states))
    }

    /// [R82.3-1] A call. A traced call of a version is complete when it returns: now for a
    /// call that the check does not inline, at the return of its frame else.
    fn traced_call(
        &mut self,
        state: &mut State,
        callee: &IrCallee,
        args: &[IrOp],
        dest: &IrPlace,
        target: Option<usize>,
        unwind: &IrUnwind,
    ) -> Result<Next, Stop> {
        let (depth, traced) = (state.frames.len(), state.trace.len());
        let mut next = self.call(state, callee, args, dest, target, unwind)?;
        match &mut next {
            Next::Continue => Self::trace_done(state, depth, traced),
            Next::Fork(states) => states.iter_mut().for_each(|next| Self::trace_done(next, depth, traced)),
            Next::Done => {}
        }
        Ok(next)
    }

    /// The drop of a place of the type `ty`. A sequence of scalars only frees its memory: the
    /// check does not model an allocation (design 64, part A).
    fn drop_term(&mut self, state: &mut State, place: &IrPlace, target: usize, ty: &str, unwind: &IrUnwind) -> Result<Next, Stop> {
        let loc = Self::loc(state, place)?;
        let value = Self::read(state, &loc)?;
        if !matches!(value, V::Seq(_)) {
            self.drop_call(state, value, ty, unwind)?;
        }
        self.write(state, &loc, V::Undef)?;
        self.jump(state, target)?;
        Ok(Next::Continue)
    }

    /// The call of the destructor of `value`: an effect, and a second path that panics.
    fn drop_call(&mut self, state: &mut State, value: V, ty: &str, unwind: &IrUnwind) -> Result<(), Stop> {
        let drops = Self::unwind_values(state, unwind)?;
        let mut args = vec![value];
        args.extend(drops);
        let name = format!("drop {}", (self.side.rename)(ty));
        state.calls.push((
            name.clone(),
            flatten(&args[0]).into_iter().map(|(_, term)| term.s).collect::<Vec<_>>().join(";"),
        ));
        let index = state.effects.len();
        state.effects.push(Effect {
            callee: name.clone(),
            args: args.clone(),
        });
        // A destructor can panic: a second path stops at the drop (R64.2-3), so a write
        // cannot move across it.
        let flat: Vec<T> = args.iter().flat_map(flatten).map(|(_, term)| term).collect();
        let sorts: Vec<String> = args.iter().flat_map(flatten).map(|(sort, _)| sort).collect();
        let condition = self.result_value(
            &Ty {
                ir: Arc::new(Ir {
                    t: vec![IrTy::Bool],
                    ..Ir::default()
                }),
                id: 0,
            },
            &format!("s_{}_{index}", sym_name(&name)),
            &flat,
            &sorts,
            0,
        )?;
        let V::Bool(condition) = condition else {
            return Err(Stop("a condition with no `bool` value".into()));
        };
        let mut stopped = state.clone();
        stopped.pc.push(condition.clone());
        self.panic(&mut stopped, format!("call `{name}`"), args, unwind);
        state.pc.push(tx(not(&condition).s, true));
        Ok(())
    }
}
