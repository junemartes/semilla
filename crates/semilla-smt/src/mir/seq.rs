//! The operations of the sequence model of `Vec` and slices (design 64, part C), with their
//! panics. A `Vec` and the slice of its elements are one sequence: `deref` gives the same
//! place.

use super::{
    ALLOCATION_LIMIT, IrTy, IrUnwind, Loc, Lookup, Next, Run, SeqE, Sq, State, Step2, Stop, T, Ty, V, app, bv_lit, discriminants, ite, not, seq_eq,
    tx,
};

/// A call of a sequence operation: the name of its model, its arguments, and the type of its
/// destination.
pub(super) struct SeqOp<'a> {
    pub(super) model: &'a str,
    pub(super) args: &'a [V],
    pub(super) dest_ty: Option<&'a Ty>,
}

/// The parts of a sequence operation: its result, its panic checks (the condition, the kind,
/// and the arguments of the panic), and the new value of a sequence place.
struct SeqEffect {
    result: V,
    checks: Vec<(T, String, Vec<V>)>,
    write: Option<(Loc, V)>,
}

impl SeqEffect {
    /// An operation with only a result.
    fn value(result: V) -> Self {
        SeqEffect {
            result,
            checks: Vec::new(),
            write: None,
        }
    }

    /// An operation that gives `result` and writes `value` to the sequence place `loc`.
    fn writes(loc: Loc, value: V, result: V) -> Self {
        SeqEffect {
            result,
            checks: Vec::new(),
            write: Some((loc, value)),
        }
    }

    /// The same operation with one more panic check.
    fn check(mut self, condition: T, kind: &str, args: Vec<V>) -> Self {
        self.checks.push((condition, kind.into(), args));
        self
    }
}

impl<L: Lookup> Run<'_, '_, L> {
    /// An operation of the sequence model, with its panics.
    pub(super) fn seq_call(&mut self, state: &mut State, op: &SeqOp, dest: &Loc, target: Option<usize>, unwind: &IrUnwind) -> Result<Next, Stop> {
        let Some(target) = target else {
            return Err(Stop(format!("the sequence operation `{}` never returns", op.model)));
        };
        let effect = self.seq_effect(state, op)?;
        for (condition, kind, panic_args) in effect.checks {
            let mut failed = state.clone();
            failed.pc.push(condition.clone());
            self.panic(&mut failed, kind, panic_args, unwind);
            state.pc.push(not(&condition));
        }
        if let Some((loc, value)) = effect.write {
            self.write(state, &loc, value)?;
        }
        self.write(state, dest, effect.result)?;
        self.jump(state, target)?;
        Ok(Next::Continue)
    }

    /// The parts of the operation `op`.
    fn seq_effect(&mut self, state: &mut State, op: &SeqOp) -> Result<SeqEffect, Stop> {
        if let Some(effect) = op.read(state)? {
            return Ok(effect);
        }
        if let Some(effect) = op.change(state)? {
            return Ok(effect);
        }
        match op.model {
            "vec_new" => Ok(SeqEffect::value(V::Seq(Sq::empty(op.elem_of_dest()?)))),
            "vec_with_capacity" => self.with_capacity(state, op),
            _ => Err(Stop(format!("the sequence operation `{}` that the check does not model", op.model))),
        }
    }

    /// `Vec::with_capacity`: an empty sequence, a panic for a capacity overflow, and an abort
    /// for a large allocation.
    fn with_capacity(&mut self, state: &mut State, op: &SeqOp) -> Result<SeqEffect, Stop> {
        let e = op.elem_of_dest()?;
        let size = match e {
            SeqE::Bv(w) => u128::from(w.div_ceil(8)),
            SeqE::Bool => 1,
        };
        let most = (i64::MAX as u128) / size;
        let overflow = app("bvugt", &[&op.number(0)?, &bv_lit(most, 64)]);
        // [R75.2-3] The model has no allocator, and an allocation of a size that a
        // machine can lack can fail: the process aborts (`handle_alloc_error`). So a
        // capacity of `ALLOCATION_LIMIT` bytes or more (up to the capacity overflow) has
        // a path that aborts and that is never exact, and no path that returns.
        let large = app(
            "and",
            &[
                &app("bvuge", &[&op.number(0)?, &bv_lit(ALLOCATION_LIMIT.div_ceil(size), 64)]),
                &app("bvule", &[&op.number(0)?, &bv_lit(most, 64)]),
            ],
        );
        let mut failed = state.clone();
        failed.pc.push(tx(large.s.clone(), false));
        self.abort(&failed);
        state.pc.push(not(&large));
        Ok(SeqEffect::value(V::Seq(Sq::empty(e))).check(overflow, "capacity overflow", Vec::new()))
    }
}

impl SeqOp<'_> {
    fn no_value(&self) -> Stop {
        Stop(format!(
            "the sequence operation `{}` on a value that the check does not model",
            self.model
        ))
    }

    /// The place of the reference argument at `at`, and the sequence behind it.
    fn behind(&self, state: &State, at: usize) -> Result<(Loc, Sq), Stop> {
        let Some(V::Ptr(loc)) = self.args.get(at) else {
            return Err(self.no_value());
        };
        match state.read(loc)? {
            V::Seq(sq) => Ok((loc.clone(), sq)),
            _ => Err(self.no_value()),
        }
    }

    /// The `usize` argument at `at`.
    fn number(&self, at: usize) -> Result<T, Stop> {
        match self.args.get(at) {
            Some(V::Bv(term, 64)) => Ok(term.clone()),
            _ => Err(self.no_value()),
        }
    }

    /// The argument at `at`.
    fn arg(&self, at: usize) -> Result<&V, Stop> {
        self.args.get(at).ok_or_else(|| self.no_value())
    }

    /// The element type of a sequence destination.
    fn elem_of_dest(&self) -> Result<SeqE, Stop> {
        match self.dest_ty.and_then(|ty| ty.get().cloned().map(|found| (ty, found))) {
            Some((ty, IrTy::Seq { e, .. })) => SeqE::of(&ty.at(e)).ok_or_else(|| self.no_value()),
            _ => Err(self.no_value()),
        }
    }

    /// An `Option` of the destination type: `Some(value)` if `some` holds, else `None`.
    fn option(&self, some: &T, value: V) -> Result<V, Stop> {
        let Some(ty) = self.dest_ty else { return Err(self.no_value()) };
        let Some(IrTy::Adt { e: true, v, vn, d, dt, .. }) = ty.get() else {
            return Err(self.no_value());
        };
        let (w, ds) = discriminants(&ty.ir, d, *dt);
        let index = |name: &str| vn.iter().position(|found| found == name);
        let (Some(none), Some(yes)) = (index("None"), index("Some")) else {
            return Err(self.no_value());
        };
        let mut fields: Vec<Vec<V>> = v.iter().map(|fields| vec![V::Undef; fields.len()]).collect();
        fields[yes] = vec![value];
        let d = ite(some, &bv_lit(ds[yes], w), &bv_lit(ds[none], w));
        Ok(V::Enum { d, w, ds, f: fields })
    }

    /// An operation that reads a sequence and changes no place. `None` for each other operation.
    fn read(&self, state: &State) -> Result<Option<SeqEffect>, Stop> {
        Ok(Some(match self.model {
            "vec_len" | "slice_len" => SeqEffect::value(V::Bv(self.behind(state, 0)?.1.n, 64)),
            "vec_is_empty" => SeqEffect::value(V::Bool(self.behind(state, 0)?.1.is_empty())),
            // [R80.1-6] `==` and `!=` of two `Vec`s of one scalar type: the equality of the two
            // sequences (their lengths and their elements).
            "vec_eq" | "vec_ne" => {
                let ((_, a), (_, b)) = (self.behind(state, 0)?, self.behind(state, 1)?);
                if a.e != b.e {
                    return Err(self.no_value());
                }
                let equal = seq_eq(&a, &b);
                SeqEffect::value(V::Bool(if self.model == "vec_eq" { equal } else { not(&equal) }))
            }
            "vec_deref" => {
                self.behind(state, 0)?;
                SeqEffect::value(self.args[0].clone())
            }
            "vec_index" => {
                let (loc, sq) = self.behind(state, 0)?;
                let i = self.number(1)?;
                SeqEffect::value(with_elem(&loc, i.clone())).check(not(&sq.has(&i)), "bounds", Vec::new())
            }
            "slice_get" => {
                let (loc, sq) = self.behind(state, 0)?;
                let i = self.number(1)?;
                SeqEffect::value(self.option(&sq.has(&i), with_elem(&loc, i))?)
            }
            _ => return Ok(None),
        }))
    }

    /// An operation that writes a new value to a sequence place. `None` for each other
    /// operation.
    fn change(&self, state: &State) -> Result<Option<SeqEffect>, Stop> {
        let one = bv_lit(1, 64);
        Ok(Some(match self.model {
            "vec_push" => {
                let (loc, sq) = self.behind(state, 0)?;
                let x = sq.e.term(self.arg(1)?)?;
                SeqEffect::writes(loc, V::Seq(sq.then(&Sq::unit(sq.e, &x))), V::Unit)
            }
            "vec_pop" => {
                let (loc, sq) = self.behind(state, 0)?;
                let some = not(&sq.is_empty());
                let last = app("bvsub", &[&sq.n, &one]);
                let rest = V::Seq(Sq::choose(&some, &sq.prefix(&last), &sq));
                SeqEffect::writes(loc, rest, self.option(&some, sq.at(&last))?)
            }
            "vec_clear" => {
                let (loc, sq) = self.behind(state, 0)?;
                SeqEffect::writes(loc, V::Seq(Sq::empty(sq.e)), V::Unit)
            }
            "vec_truncate" => {
                let (loc, sq) = self.behind(state, 0)?;
                let k = self.number(1)?;
                SeqEffect::writes(loc, V::Seq(Sq::choose(&sq.has(&k), &sq.prefix(&k), &sq)), V::Unit)
            }
            "vec_insert" => {
                let (loc, sq) = self.behind(state, 0)?;
                let i = self.number(1)?;
                let x = sq.e.term(self.arg(2)?)?;
                let index_args = vec![V::Bv(i.clone(), 64), V::Bv(sq.n.clone(), 64)];
                let new = V::Seq(sq.prefix(&i).then(&Sq::unit(sq.e, &x)).then(&sq.suffix(&i)));
                SeqEffect::writes(loc, new, V::Unit).check(app("bvugt", &[&i, &sq.n]), "insertion index", index_args)
            }
            "vec_remove" => {
                let (loc, sq) = self.behind(state, 0)?;
                let i = self.number(1)?;
                let index_args = vec![V::Bv(i.clone(), 64), V::Bv(sq.n.clone(), 64)];
                let after = app("bvadd", &[&i, &one]);
                let new = V::Seq(sq.prefix(&i).then(&sq.suffix(&after)));
                SeqEffect::writes(loc, new, sq.at(&i)).check(not(&sq.has(&i)), "removal index", index_args)
            }
            "vec_extend_from_slice" => {
                let (loc, sq) = self.behind(state, 0)?;
                let (_, more) = self.behind(state, 1)?;
                if sq.e != more.e {
                    return Err(self.no_value());
                }
                SeqEffect::writes(loc, V::Seq(sq.then(&more)), V::Unit)
            }
            "slice_swap" => {
                let (loc, sq) = self.behind(state, 0)?;
                let (a, b) = (self.number(1)?, self.number(2)?);
                let (x, y) = (sq.e.term(&sq.at(&a))?, sq.e.term(&sq.at(&b))?);
                SeqEffect::writes(loc, V::Seq(sq.update(&a, &y).update(&b, &x)), V::Unit)
                    .check(not(&sq.has(&a)), "bounds", Vec::new())
                    .check(not(&sq.has(&b)), "bounds", Vec::new())
            }
            _ => return Ok(None),
        }))
    }
}

/// A reference to the element at `index` of the sequence place `loc`.
fn with_elem(loc: &Loc, index: T) -> V {
    let mut found = loc.clone();
    found.path.push(Step2::Elem(index));
    V::Ptr(found)
}
