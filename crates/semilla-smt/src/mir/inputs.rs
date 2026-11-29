//! The input values of a check: a free value of each type, with its declarations.

use super::{Decls, IrTy, Loc, SeqE, Sq, Stop, Ty, V, bv_lit, discriminants, sort_of_bv, t, tx};

/// A free input value of the type `ty` with the name `name`. A reference adds a slot for its
/// target; a `&mut` also adds the slot to `muts`.
pub(super) fn input(
    decls: &mut Decls,
    ty: &Ty,
    name: &str,
    slots: &mut Vec<V>,
    types: &mut Vec<Option<Ty>>,
    muts: &mut Vec<usize>,
    depth: usize,
) -> Result<V, Stop> {
    Inputs { decls, slots, types, muts }.value(ty, name, depth)
}

/// The declarations and the slots that the inputs add to.
struct Inputs<'a> {
    decls: &'a mut Decls,
    slots: &'a mut Vec<V>,
    types: &'a mut Vec<Option<Ty>>,
    muts: &'a mut Vec<usize>,
}

impl Inputs<'_> {
    /// A free value of the type `ty`.
    fn value(&mut self, ty: &Ty, name: &str, depth: usize) -> Result<V, Stop> {
        if depth > 6 {
            return Err(Stop("an input of a deep type".into()));
        }
        let symbol = format!("|in {name}|");
        Ok(match ty.get().cloned() {
            Some(IrTy::Bool) => {
                self.decls.declare(&symbol, format!("(declare-const {symbol} Bool)"));
                V::Bool(t(symbol))
            }
            Some(IrTy::Int(w, _)) => {
                self.decls.declare(&symbol, format!("(declare-const {symbol} {})", sort_of_bv(w)));
                V::Bv(t(symbol), w)
            }
            Some(IrTy::Char) => {
                self.decls.declare(&symbol, format!("(declare-const {symbol} {})", sort_of_bv(32)));
                self.decls.assume.push(format!(
                    "(or (bvult {symbol} #x0000d800) (and (bvuge {symbol} #x0000e000) (bvule {symbol} #x0010ffff)))"
                ));
                V::Bv(t(symbol), 32)
            }
            Some(IrTy::Unit) => V::Unit,
            Some(IrTy::Never) => return Err(Stop("an input of the type `!`".into())),
            Some(IrTy::Tuple(items)) => V::Tup(self.parts(ty, &items, name, depth)?),
            Some(IrTy::Adt { e: false, v, .. }) => V::Tup(self.parts(ty, &v.first().cloned().unwrap_or_default(), name, depth)?),
            Some(IrTy::Adt { e: true, v, d, dt, .. }) => self.variant(ty, (&v, &d, dt), name, depth)?,
            Some(IrTy::Ref(mutable, inner)) => self.reference(ty, (mutable, inner), name, depth)?,
            Some(IrTy::Opaque { .. }) => {
                self.decls.declare("Opq", "(declare-sort Opq 0)".into());
                self.decls.declare(&symbol, format!("(declare-const {symbol} Opq)"));
                V::Opq(tx(symbol, false))
            }
            // A closure (design 66, part A): each capture is an input, and the identity of the body
            // is one input of the two sides.
            Some(IrTy::Clo { v, .. }) => {
                let mut values = self.parts(ty, &v, name, depth)?;
                let body = format!("|in {name}.body|");
                self.decls.declare("Opq", "(declare-sort Opq 0)".into());
                self.decls.declare(&body, format!("(declare-const {body} Opq)"));
                values.push(V::Opq(tx(body, false)));
                V::Tup(values)
            }
            Some(IrTy::Seq { e, n, .. }) => self.seq(ty, (e, n), name, symbol)?,
            None => return Err(Stop("an input with no type".into())),
        })
    }

    /// A free value of each part type, in order, with the names `{prefix}.{index}`.
    fn parts(&mut self, ty: &Ty, items: &[u32], prefix: &str, depth: usize) -> Result<Vec<V>, Stop> {
        let mut values = Vec::new();
        for (index, item) in items.iter().enumerate() {
            values.push(self.value(&ty.at(*item), &format!("{prefix}.{index}"), depth + 1)?);
        }
        Ok(values)
    }

    /// A free value of an enum: a valid discriminant and the fields of each variant.
    fn variant(&mut self, ty: &Ty, (v, d, dt): (&[Vec<u32>], &[String], Option<u32>), name: &str, depth: usize) -> Result<V, Stop> {
        let (w, ds) = discriminants(&ty.ir, d, dt);
        let discr = format!("|in {name}.d|");
        self.decls.declare(&discr, format!("(declare-const {discr} {})", sort_of_bv(w)));
        let valid: Vec<String> = ds.iter().map(|value| format!("(= {discr} {})", bv_lit(*value, w).s)).collect();
        self.decls.assume.push(format!("(or {} false)", valid.join(" ")));
        let mut fields = Vec::new();
        for (vi, variant) in v.iter().enumerate() {
            fields.push(self.parts(ty, variant, &format!("{name}.{vi}"), depth)?);
        }
        Ok(V::Enum {
            d: t(discr),
            w,
            ds,
            f: fields,
        })
    }

    /// A free reference: a new slot with a free target value.
    fn reference(&mut self, ty: &Ty, (mutable, inner): (bool, u32), name: &str, depth: usize) -> Result<V, Stop> {
        let value = self.value(&ty.at(inner), &format!("*{name}"), depth + 1)?;
        self.slots.push(value);
        self.types.push(Some(ty.at(inner)));
        if mutable {
            self.muts.push(self.slots.len() - 1);
            self.decls.mut_names.push((self.slots.len() - 1, format!("*{name}")));
        }
        Ok(V::Ptr(Loc {
            slot: self.slots.len() - 1,
            path: Vec::new(),
        }))
    }

    /// A free sequence (design 64, part C): a `Vec` or a slice has at most `isize::MAX`
    /// elements; an array has its length.
    fn seq(&mut self, ty: &Ty, (e, n): (u32, Option<u64>), name: &str, symbol: String) -> Result<V, Stop> {
        let e = SeqE::of(&ty.at(e)).ok_or_else(|| Stop("an input of a sequence that the check does not model".into()))?;
        self.decls.declare(&symbol, format!("(declare-const {symbol} {})", e.sort()));
        let length = if let Some(n) = n {
            bv_lit(u128::from(n), 64)
        } else {
            let length = format!("|in {name}.len|");
            self.decls.declare(&length, format!("(declare-const {length} (_ BitVec 64))"));
            self.decls.assume.push(format!("(bvule {length} {})", bv_lit(i64::MAX as u128, 64).s));
            t(length)
        };
        self.decls.assume.push(format!("(= (seq.len {symbol}) (bv2nat {}))", length.s));
        self.decls.seqs.push((symbol.clone(), e));
        Ok(V::Seq(Sq { s: t(symbol), e, n: length }))
    }
}
