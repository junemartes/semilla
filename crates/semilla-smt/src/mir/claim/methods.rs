//! The method calls of a claim: the modeled methods of the prelude, and the methods of a type of
//! a version.

use std::ops::ControlFlow;

use semilla_intent::{Expr, Version};

use super::{Branches, Eval, Fail, Lookup, Out, Val, World, candidate_text, fail, std_path, ty_text, variant_kind};
use crate::mir::{Arc, Ir, IrTy, Loc, T, Ty, V, bv_lit, eq_t, not};

/// A function that a claim calls: its version, its record name, and its form.
#[derive(Clone, Copy)]
pub(super) struct Called<'c> {
    pub(super) version: Version,
    pub(super) name: &'c str,
    pub(super) form: &'c Arc<Ir>,
}

impl<L: Lookup> Eval<'_, '_, L> {
    pub(super) fn method(&mut self, e: &Expr, receiver: &Val, name: &str, args: &[Expr], world: World) -> Result<Branches, Fail> {
        let (world, value) = Self::deref_all(world, receiver.clone());
        // The methods of the modeled types of the prelude.
        let modeled = semilla_intent::prelude::METHODS.iter().any(|(known, _)| *known == name);
        let world = if modeled && args.is_empty() {
            match self.prelude_method(e, &value, name, world) {
                ControlFlow::Break(out) => return Ok(out),
                ControlFlow::Continue(world) => world,
            }
        } else {
            world
        };
        // A method of a type of a version: `TYPE::name` of that version.
        if let Some(IrTy::Adt { n, .. } | IrTy::Opaque { n, .. }) = value.ty.get().cloned()
            && !std_path(&value.ty)
        {
            return self.version_method(e, world, &value, &n, name, args);
        }
        if modeled {
            return Err(fail(
                &e.place,
                format!(
                    "the method `{name}` needs a receiver of the types {}, not `{}`",
                    semilla_intent::prelude::METHODS
                        .iter()
                        .find(|(known, _)| *known == name)
                        .map_or("", |(_, types)| *types),
                    ty_text(&value.ty)
                ),
            ));
        }
        Err(Fail::Claimed(format!(
            "the method `{name}` of `{}` is outside the model of this batch",
            ty_text(&value.ty)
        )))
    }

    /// A modeled method of the prelude with no arguments: `len` and `is_empty` of a sequence,
    /// and the tests and `unwrap` of an `Option` or a `Result`. `Continue` gives the world back
    /// for each other method.
    fn prelude_method(&mut self, e: &Expr, value: &Val, name: &str, world: World) -> ControlFlow<Branches, World> {
        if let (V::Seq(sq), "len" | "is_empty") = (&value.v, name) {
            return ControlFlow::Break(vec![if name == "len" {
                let ty = self.usize_ty();
                (world, Out::val(V::Bv(sq.n.clone(), 64), ty, None))
            } else {
                let ty = self.bool_ty();
                (world, Out::val(V::Bool(sq.is_empty()), ty, None))
            }]);
        }
        let (Some(kind), V::Enum { d, w, ds, f }) = (variant_kind(&value.ty), &value.v) else {
            return ControlFlow::Continue(world);
        };
        let good = usize::from(kind == "Option");
        let is_good = eq_t(d, &bv_lit(ds.get(good).copied().unwrap_or(good as u128), *w));
        let bool_ty = self.bool_ty();
        match name {
            "is_some" | "is_ok" if (name == "is_some") == (kind == "Option") => {
                ControlFlow::Break(vec![(world, Out::val(V::Bool(is_good), bool_ty, None))])
            }
            "is_none" | "is_err" if (name == "is_none") == (kind == "Option") => {
                ControlFlow::Break(vec![(world, Out::val(V::Bool(not(&is_good)), bool_ty, None))])
            }
            "unwrap" => ControlFlow::Break(Self::unwrap_branches(e, &world, value, kind, &f[good][0], &is_good)),
            _ => ControlFlow::Continue(world),
        }
    }

    /// The branches of `unwrap` on an `Option` or a `Result` of the kind `kind`: a panic where
    /// the good variant does not hold, and its field `field` where it holds.
    fn unwrap_branches(e: &Expr, world: &World, value: &Val, kind: &str, field: &V, is_good: &T) -> Branches {
        let good = usize::from(kind == "Option");
        let Some(IrTy::Adt { v, .. }) = value.ty.get() else { unreachable!() };
        let field_ty = value.ty.at(v[good][0]);
        let mut out = Vec::new();
        if let Some(next) = World::with(world, &not(is_good)) {
            out.push((
                next,
                Out::Panic {
                    kind: format!("`unwrap` on {}", if kind == "Option" { "`None`" } else { "`Err`" }),
                    args: Vec::new(),
                    msg: None,
                    at: e.text.clone(),
                },
            ));
        }
        if let Some(next) = World::with(world, is_good) {
            out.push((next, Out::val(field.clone(), field_ty, value.ver)));
        }
        out
    }

    /// The call of the method `name` of the type `n` of a version, with the receiver `value`.
    fn version_method(&mut self, e: &Expr, world: World, value: &Val, n: &str, name: &str, args: &[Expr]) -> Result<Branches, Fail> {
        let version = value.ver.unwrap_or(Version::After);
        let method = self.find_method(e, version, n, name)?;
        let Some(form) = self.tree(version).workspace.body(&method) else {
            return Err(Fail::Claimed(format!(
                "the method `{method}` has no MIR form in the {} version (no record of the body in this unit, or a record with no form), so the check cannot run it",
                version.word()
            )));
        };
        let first = form.l.get(1).map(|id| Ty { ir: form.clone(), id: *id });
        let mut world = world;
        let receiver_value = Self::method_receiver(&method, first.as_ref(), &mut world, value)?;
        let called = Called {
            version,
            name: &method,
            form: &form,
        };
        self.call_form(e, world, &called, &[receiver_value], args)
    }

    /// The record name of the method `name` of the type `n` in the tree of `version`.
    fn find_method(&self, e: &Expr, version: Version, n: &str, name: &str) -> Result<String, Fail> {
        let tree = self.tree(version);
        let base = n.split('<').next().unwrap_or(n).to_string();
        let inherent = format!("{base}::{name}");
        // The record name of the method, also a loose one (R67.2-4): `Type::<T>::name`,
        // `m::<impl Type>::name`, or `<Type as Trait>::name`.
        let found = match semilla_intent::loose_match(&inherent, tree.names.iter()) {
            Ok(found) => found,
            Err(list) => {
                return Err(fail(
                    &e.place,
                    format!(
                        "`{}::{inherent}` names two or more methods; call one of them with its path: {}",
                        version.prefix(),
                        semilla_intent::quoted_list(&list)
                    ),
                ));
            }
        };
        found.ok_or_else(|| {
            let methods: Vec<String> = tree
                .names
                .iter()
                .filter(|known| known.starts_with(&format!("{base}::")) || known.starts_with(&format!("<{base} as ")))
                .cloned()
                .collect();
            fail(
                &e.place,
                format!(
                    "`{}::{base}::{name}`: the {} `{base}` has no method `{name}`{}",
                    version.prefix(),
                    version.word(),
                    candidate_text(&semilla_intent::candidates(&inherent, &methods, 6))
                ),
            )
        })
    }

    /// The receiver argument of `method` with the first parameter type `first`: a shared
    /// reference to a new slot with `value`, or `value` itself. A `&mut self` stops the check.
    fn method_receiver(method: &str, first: Option<&Ty>, world: &mut World, value: &Val) -> Result<Val, Fail> {
        match first.and_then(Ty::get) {
            Some(IrTy::Ref(true, _)) => Err(Fail::Claimed(format!(
                "the method `{method}` takes `&mut self`: the claims of this batch read values only"
            ))),
            Some(IrTy::Ref(false, _)) => {
                world.slots.push(value.v.clone());
                world.types.push(Some(value.ty.clone()));
                Ok(Val {
                    v: V::Ptr(Loc {
                        slot: world.slots.len() - 1,
                        path: Vec::new(),
                    }),
                    ty: first.cloned().unwrap(),
                    ver: value.ver,
                })
            }
            _ => Ok(value.clone()),
        }
    }
}
