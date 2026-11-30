//! The values of the compound expressions of a claim: an index, an `if`, a reference, a
//! tuple, an array, and a cast.

use semilla_intent::{Expr, Type};

use super::{Branches, Eval, Fail, Lookup, Out, World, fail, int_of, ty_text};
use crate::mir::{IrTy, Loc, SeqE, Sq, Stop, Ty, V, bv_lit, cast, not, same_type};

impl<L: Lookup> Eval<'_, '_, L> {
    /// The element of a sequence at an index, and a panic for an index out of bounds.
    pub(super) fn index_value(&mut self, e: &Expr, base: &Expr, index: &Expr, world: World) -> Result<Branches, Fail> {
        let branches = self.eval(base, world, None)?;
        self.bind(branches, |ev, world, base_value| {
            let usize_ty = ev.usize_ty();
            let branches = ev.eval(index, world, Some(&usize_ty))?;
            let base_value = base_value.clone();
            ev.bind(branches, |_ev, world, at| {
                let (world, seq) = Self::deref_all(world, base_value.clone());
                let (V::Seq(sq), Some(IrTy::Seq { e: elem, .. })) = (&seq.v, seq.ty.get().cloned()) else {
                    return Err(fail(
                        &e.place,
                        format!(
                            "an index needs a sequence (a `Vec`, a slice, or an array of scalars), not `{}`",
                            ty_text(&seq.ty)
                        ),
                    ));
                };
                let V::Bv(i, 64) = &at.v else {
                    return Err(fail(&e.place, format!("an index must be a `usize`, not `{}`", ty_text(&at.ty))));
                };
                let inside = sq.has(i);
                let mut out = Vec::new();
                if let Some(next) = World::with(&world, &not(&inside)) {
                    out.push((
                        next,
                        Out::Panic {
                            kind: "index out of bounds".into(),
                            args: Vec::new(),
                            msg: None,
                            at: e.text.clone(),
                        },
                    ));
                }
                if let Some(next) = World::with(&world, &inside) {
                    out.push((next, Out::val(sq.at(i), seq.ty.at(elem), seq.ver)));
                }
                Ok(out)
            })
        })
    }

    /// The branches of an `if`: the `then` branch, and the `else` branch or a unit value.
    pub(super) fn if_value(
        &mut self,
        condition: &Expr,
        then: &Expr,
        other: Option<&Expr>,
        world: World,
        want: Option<&Ty>,
    ) -> Result<Branches, Fail> {
        let bool_ty = self.bool_ty();
        let branches = self.eval(condition, world, Some(&bool_ty))?;
        self.bind(branches, |ev, world, value| {
            let V::Bool(c) = &value.v else {
                return Err(fail(
                    &condition.place,
                    format!("the condition of `if` must be a `bool`, not `{}`", ty_text(&value.ty)),
                ));
            };
            let mut out = Vec::new();
            if let Some(next) = World::with(&world, c) {
                out.extend(ev.eval(then, next, want)?);
            }
            if let Some(next) = World::with(&world, &not(c)) {
                if let Some(other) = other {
                    out.extend(ev.eval(other, next, want)?);
                } else {
                    let unit = ev.add(IrTy::Unit);
                    out.push((next, Out::val(V::Unit, unit, None)));
                }
            }
            Ok(out)
        })
    }

    /// A shared reference: the value goes into a new slot of the world.
    pub(super) fn ref_value(&mut self, inner: &Expr, world: World, want: Option<&Ty>) -> Result<Branches, Fail> {
        let inner_want = want.and_then(|want| match want.get() {
            Some(IrTy::Ref(_, id)) => Some(want.at(*id)),
            _ => None,
        });
        let branches = self.eval(inner, world, inner_want.as_ref())?;
        self.bind(branches, |ev, mut world, value| {
            world.slots.push(value.v.clone());
            world.types.push(Some(value.ty.clone()));
            let ty = match (&inner_want, want) {
                (Some(inner), Some(want)) if same_type(inner, &value.ty, 0, &|text: &str| text.to_string()) => want.clone(),
                _ => ev.ref_to(&value.ty),
            };
            let target = world.slots.len() - 1;
            Ok(vec![(
                world,
                Out::val(
                    V::Ptr(Loc {
                        slot: target,
                        path: Vec::new(),
                    }),
                    ty,
                    value.ver,
                ),
            )])
        })
    }

    /// A tuple of the values of the items, or a unit value for no item.
    pub(super) fn tuple_value(&mut self, items: &[Expr], world: World, want: Option<&Ty>) -> Result<Branches, Fail> {
        let wants: Vec<Option<Ty>> = match want.and_then(|want| want.get().cloned()) {
            Some(IrTy::Tuple(ids)) if ids.len() == items.len() => ids.iter().map(|id| want.map(|want| want.at(*id))).collect(),
            _ => vec![None; items.len()],
        };
        if items.is_empty() {
            let unit = self.add(IrTy::Unit);
            return Ok(vec![(world, Out::val(V::Unit, unit, None))]);
        }
        self.sequence(items, &wants, world, &mut |ev, world, values| {
            let ids: Vec<u32> = values.iter().map(|value| ev.import(&value.ty)).collect();
            let ver = values.iter().find_map(|value| value.ver);
            let ty = ev.add(IrTy::Tuple(ids));
            Ok(vec![(
                world,
                Out::val(V::Tup(values.into_iter().map(|value| value.v).collect()), ty, ver),
            )])
        })
    }

    /// A sequence of the values of the items: the wanted sequence type, else an array.
    pub(super) fn array_value(&mut self, e: &Expr, items: &[Expr], world: World, want: Option<&Ty>) -> Result<Branches, Fail> {
        let elem_want = want.and_then(|want| match want.get() {
            Some(IrTy::Seq { e, .. }) => Some(want.at(*e)),
            _ => None,
        });
        let wants = vec![elem_want.clone(); items.len()];
        let want = want.cloned();
        self.sequence(items, &wants, world, &mut |ev, world, values| {
            let elem = match values.first() {
                Some(first) => first.ty.clone(),
                None => elem_want
                    .clone()
                    .ok_or_else(|| Fail::Claimed(format!("an empty array with no known type (`{}`)", e.text)))?,
            };
            let Some(kind) = SeqE::of(&elem) else {
                return Err(Fail::Claimed(format!(
                    "an array of `{}`: the model has sequences of integers, `char`, and `bool` only",
                    ty_text(&elem)
                )));
            };
            let mut seq = Sq::empty(kind);
            for value in &values {
                let term = kind.term(&value.v).map_err(|Stop(cause)| Fail::Claimed(cause))?;
                seq = seq.then(&Sq::unit(kind, &term));
            }
            seq.n = bv_lit(values.len() as u128, 64);
            // The type: the wanted sequence type (a slice or a `Vec`), else an array.
            let ty = match &want {
                Some(want) if matches!(want.get(), Some(IrTy::Seq { .. })) => want.clone(),
                _ => {
                    let e_id = ev.import(&elem);
                    ev.add(IrTy::Seq {
                        e: e_id,
                        n: Some(values.len() as u64),
                        k: "a".into(),
                    })
                }
            };
            Ok(vec![(world, Out::val(V::Seq(seq), ty, None))])
        })
    }

    /// The value of an `as` cast to the target type.
    pub(super) fn cast_value(&mut self, e: &Expr, inner: &Expr, ty: &Type, world: World) -> Result<Branches, Fail> {
        let (target, _) = self.resolve_type(ty)?;
        let branches = self.eval(inner, world, None)?;
        self.bind(branches, |_, world, value| {
            let from_signed = int_of(&value.ty).is_some_and(|(_, s)| s);
            let found = cast(value.v.clone(), target.get(), from_signed).map_err(|Stop(cause)| Fail::Claimed(format!("{cause} (`{}`)", e.text)))?;
            Ok(vec![(world, Out::val(found, target.clone(), None))])
        })
    }
}
