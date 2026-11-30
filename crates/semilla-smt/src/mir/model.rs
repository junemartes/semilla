//! The runs of one side of a check: from the entry of its body, from a state, and the runs of
//! a relation.

use std::collections::BTreeSet;

use super::{
    AFTER_PREFIX, BEFORE_PREFIX, Changes, Decls, Exit, IrTy, Loc, Lookup, LoopMode, Paths, RELATING, Relation, Run, Side, State, Step, Stop, T, Ty,
    USED, V, and, or, start_state,
};

/// The model of the runs of one side: the side, the facts of the step, and the inline mode.
#[derive(Clone, Copy)]
pub(super) struct Model<'m, L: Lookup> {
    pub(super) side: &'m Side<'m, L>,
    pub(super) step: &'m Step<'m, L>,
    pub(super) changed: Changed,
    pub(super) inline_all: bool,
}

/// The bodies that a run counts as changed. A changed callee must be inlined.
#[derive(Clone, Copy)]
pub(super) enum Changed {
    /// The bodies that the step changes.
    Step,
    /// The bodies that the step changes, and each body of the workspace of the side with no
    /// version prefix (in the run of a relation: each body of the intent crate). The run of a
    /// relation in this run has the same set.
    StepAndOwn,
}

impl<'m, L: Lookup> Model<'m, L> {
    /// The model of the runs of a check: the bodies that the step changes count as changed.
    pub(super) fn new(side: &'m Side<'m, L>, step: &'m Step<'m, L>, inline_all: bool) -> Self {
        Model {
            side,
            step,
            changed: Changed::Step,
            inline_all,
        }
    }
}

impl<L: Lookup> Run<'_, '_, L> {
    /// True if the run counts the body with this name as changed.
    pub(super) fn changes(&self, name: &str) -> bool {
        match self.changed {
            Changed::Step => self.step.changed.changed(name),
            Changed::StepAndOwn => {
                self.step.changed.changed(name)
                    || (!name.starts_with(BEFORE_PREFIX) && !name.starts_with(AFTER_PREFIX) && self.side.workspace.body(name).is_some())
            }
        }
    }
}

/// The start of a run from the entry of a body: the inputs, the shared slots and their types,
/// the slots of the `&mut` parameters, and the kind of the side.
pub(super) struct Start<'s> {
    pub(super) inputs: &'s [V],
    pub(super) slots: &'s [V],
    pub(super) types: &'s [Option<Ty>],
    pub(super) muts: &'s [usize],
    /// True for the old side.
    pub(super) old: bool,
}

impl<L: Lookup> Model<'_, L> {
    /// Runs the side from the entry of its body.
    pub(super) fn run_side(&self, decls: &mut Decls, start: &Start, mode: LoopMode) -> Paths {
        let state = start_state(self.side, start.inputs, start.slots, start.types);
        self.run_state(decls, state, start.muts, start.old, mode)
    }

    /// Runs the side from a state.
    pub(super) fn run_state(&self, decls: &mut Decls, state: State, muts: &[usize], old: bool, mode: LoopMode) -> Paths {
        let mut run = Run {
            side: self.side,
            step: self.step,
            changed: self.changed,
            inline_all: self.inline_all,
            decls,
            steps: 0,
            outs: Vec::new(),
            stops: Vec::new(),
            inlined: BTreeSet::new(),
            muts: muts.to_vec(),
            calls: 0,
            old,
            mode,
            dropped: 0,
        };
        run.run(state);
        Paths {
            outs: run.outs,
            stops: run.stops,
            inlined: run.inlined,
        }
    }

    /// [R80.1-1] The condition that a relation holds for an old value and a new value: a run of
    /// the form of the relation; the condition is true on each path that returns `true`. A path
    /// that returns `false`, panics, or aborts does not relate the values. The run has the model
    /// of a claim body in the same try (R80.1-6). A loop or another stop of a path gives no
    /// condition.
    pub(super) fn relation_run(
        &self,
        decls: &mut Decls,
        slots: &[V],
        types: &[Option<Ty>],
        relation: &Relation,
        (old_value, new_value): (V, V),
        from_old: bool,
    ) -> Result<T, Stop> {
        let name = relation.short().to_string();
        if RELATING.with(|cell| cell.borrow().contains(&relation.name)) {
            return Err(Stop(format!(
                "the relation `{name}` uses itself (a relation of a recursive type is outside the model of this batch)"
            )));
        }
        USED.with(|cell| {
            if !cell.borrow().contains(&relation.name) {
                cell.borrow_mut().push(relation.name.clone());
            }
        });
        let mut slots = slots.to_vec();
        let mut types = types.to_vec();
        let mut inputs = Vec::new();
        for (local, value) in [(1usize, old_value), (2, new_value)] {
            let Some(id) = relation.form.l.get(local) else {
                return Err(Stop(format!("the relation `{name}` has no two parameters")));
            };
            let ty = Ty {
                ir: relation.form.clone(),
                id: *id,
            };
            match ty.get() {
                Some(IrTy::Ref(_, inner)) => {
                    slots.push(value);
                    types.push(Some(ty.at(*inner)));
                    inputs.push(V::Ptr(Loc {
                        slot: slots.len() - 1,
                        path: Vec::new(),
                    }));
                }
                _ => inputs.push(value),
            }
        }
        let own = Side {
            ir: relation.form.clone(),
            workspace: self.side.workspace,
            std: self.side.std,
        };
        let state = start_state(&own, &inputs, &slots, &types);
        // [R80.1-6] The relation runs with the model of the check that uses it (a claim body in the
        // same try): its callees in the same inline mode. Each body of the intent crate (another
        // relation, a helper) is inlined, as a callee that the step changes.
        RELATING.with(|cell| cell.borrow_mut().push(relation.name.clone()));
        let model = Model {
            side: &own,
            step: self.step,
            changed: Changed::StepAndOwn,
            inline_all: self.inline_all,
        };
        let paths = model.run_state(decls, state, &[], from_old, LoopMode::Plain);
        RELATING.with(|cell| cell.borrow_mut().pop());
        if let Some((_, cause)) = paths.stops.first() {
            return Err(Stop(format!("the relation `{name}`: {cause}")));
        }
        let mut holds = Vec::new();
        for out in &paths.outs {
            match &out.exit {
                // [R80.1-6] As in a claim body, the effects of the calls of a relation are not a part
                // of its result: a call that the check does not inline is a value of its inputs.
                Exit::Return(V::Bool(value)) => holds.push(and(&[out.pc.clone(), value.clone()])),
                Exit::Panic { .. } | Exit::Abort => {}
                Exit::Return(_) => {
                    return Err(Stop(format!(
                        "the relation `{name}` does not return a `bool` value that the check models"
                    )));
                }
                Exit::Cut => return Err(Stop(format!("a loop in the relation `{name}`"))),
            }
        }
        Ok(or(&holds))
    }

    /// [R80.1-2] The condition that two values of the inputs or of the outcomes correspond (the
    /// rule of `same`), outside a run: a run state with the slots of the values.
    pub(super) fn relate_values(
        &self,
        decls: &mut Decls,
        slots: &[V],
        types: &[Option<Ty>],
        (x, tx): (&V, &Ty),
        (y, ty): (&V, &Ty),
        old: bool,
    ) -> Result<T, Stop> {
        let state = State {
            slots: slots.to_vec(),
            types: types.to_vec(),
            frames: Vec::new(),
            pc: Vec::new(),
            effects: Vec::new(),
            calls: Vec::new(),
            visits: Vec::new(),
            serial: 0,
            sets: Vec::new(),
            trace: Vec::new(),
        };
        let mut run = Run {
            side: self.side,
            step: self.step,
            changed: self.changed,
            inline_all: self.inline_all,
            decls,
            steps: 0,
            outs: Vec::new(),
            stops: Vec::new(),
            inlined: BTreeSet::new(),
            muts: Vec::new(),
            calls: 0,
            old,
            mode: LoopMode::Plain,
            dropped: 0,
        };
        run.relate(&state, x, tx, y, ty, 0)
    }
}
