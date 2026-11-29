//! The value of a call: each part is an uninterpreted function of the call arguments.

use super::{Decls, IrTy, SeqE, Sq, Stop, T, Ty, V, bv_lit, discriminants, sort_of_bv, tx};

/// A value of a type that is a function of the call (its name and its arguments). [R74.2-1]: also
/// the free value of a call of a version of the item of a claim.
pub(super) fn call_value(decls: &mut Decls, ty: &Ty, name: &str, args: &[T], sorts: &[String], depth: usize) -> Result<V, Stop> {
    Calls { decls, args, sorts }.value(ty, name, depth)
}

/// The declarations that a call value adds to, and the arguments and sorts of the call.
struct Calls<'a> {
    decls: &'a mut Decls,
    args: &'a [T],
    sorts: &'a [String],
}

impl Calls<'_> {
    /// A value of the type `ty` with the name `name`.
    fn value(&mut self, ty: &Ty, name: &str, depth: usize) -> Result<V, Stop> {
        if depth > 6 {
            return Err(Stop("a call result of a deep type".into()));
        }
        Ok(match ty.get().cloned() {
            Some(IrTy::Bool) => V::Bool(self.apply(name, "Bool")),
            Some(IrTy::Int(w, _)) => V::Bv(self.apply(name, &sort_of_bv(w)), w),
            Some(IrTy::Char) => V::Bv(self.apply(name, &sort_of_bv(32)), 32),
            Some(IrTy::Unit) => V::Unit,
            Some(IrTy::Never) => V::Undef,
            Some(IrTy::Tuple(items)) => V::Tup(self.fields(ty, &items, name, depth)?),
            Some(IrTy::Adt { e: false, v, .. }) => V::Tup(self.fields(ty, &v.first().cloned().unwrap_or_default(), name, depth)?),
            Some(IrTy::Adt { e: true, v, d, dt, .. }) => self.enum_value(ty, &v, &d, dt, name, depth)?,
            Some(IrTy::Ref(_, inner)) => return Err(self.reference_stop(ty, inner, name, depth)),
            Some(IrTy::Opaque { .. }) => {
                self.decls.declare("Opq", "(declare-sort Opq 0)".into());
                V::Opq(self.apply(name, "Opq"))
            }
            // A closure that a call gives (design 66, part A): each capture and the identity of
            // the body are functions of the call.
            Some(IrTy::Clo { v, .. }) => {
                let mut values = self.fields(ty, &v, name, depth)?;
                self.decls.declare("Opq", "(declare-sort Opq 0)".into());
                values.push(V::Opq(self.apply(&format!("{name}b"), "Opq")));
                V::Tup(values)
            }
            Some(IrTy::Seq { e, n: fixed, .. }) => self.seq_value(ty, e, fixed, name)?,
            None => return Err(Stop("a call result with no type".into())),
        })
    }

    /// The application of the function `{name}_{sort}` of the call sorts to the call arguments.
    /// The symbol keeps only the ASCII letters and digits of the sort.
    fn apply(&mut self, name: &str, sort: &str) -> T {
        let symbol = format!("{name}_{}", sort.chars().filter(char::is_ascii_alphanumeric).collect::<String>());
        let signature = self.sorts.join(" ");
        self.decls
            .declare(&format!("{symbol}|{signature}"), format!("(declare-fun |{symbol}| ({signature}) {sort})"));
        if self.args.is_empty() {
            tx(format!("|{symbol}|"), false)
        } else {
            tx(
                format!(
                    "(|{symbol}| {})",
                    self.args.iter().map(|arg| arg.s.as_str()).collect::<Vec<_>>().join(" ")
                ),
                false,
            )
        }
    }

    /// The values of the fields `items` of `ty`, with the names `{prefix}f{index}`.
    fn fields(&mut self, ty: &Ty, items: &[u32], prefix: &str, depth: usize) -> Result<Vec<V>, Stop> {
        let mut values = Vec::new();
        for (index, item) in items.iter().enumerate() {
            values.push(self.value(&ty.at(*item), &format!("{prefix}f{index}"), depth + 1)?);
        }
        Ok(values)
    }

    /// The value of an enum: a discriminant with one of the valid values, and the fields of
    /// each variant.
    fn enum_value(&mut self, ty: &Ty, variants: &[Vec<u32>], d: &[String], dt: Option<u32>, name: &str, depth: usize) -> Result<V, Stop> {
        let (w, ds) = discriminants(&ty.ir, d, dt);
        let discr = self.apply(name, &sort_of_bv(w));
        let valid: Vec<String> = ds.iter().map(|value| format!("(= {} {})", discr.s, bv_lit(*value, w).s)).collect();
        if !valid.is_empty() {
            self.decls.assume.push(format!("(or {} false)", valid.join(" ")));
        }
        let mut fields = Vec::new();
        for (vi, variant) in variants.iter().enumerate() {
            fields.push(self.fields(ty, variant, &format!("{name}v{vi}"), depth)?);
        }
        Ok(V::Enum { d: discr, w, ds, f: fields })
    }

    /// The stop for a reference that a call returns: a new place whose value is a function of
    /// the call. The value of the target adds its declarations first.
    fn reference_stop(&mut self, ty: &Ty, inner: u32, name: &str, depth: usize) -> Stop {
        let value = match self.value(&ty.at(inner), &format!("{name}t"), depth + 1) {
            Ok(value) => value,
            Err(stop) => return stop,
        };
        // The true part (design 61.10, C2): a result of a call, or a value that a call
        // writes through a `&mut` argument.
        let what = if name.starts_with('w') {
            "a call that can write a reference through its `&mut` argument"
        } else {
            "a call that returns a reference"
        };
        Stop(format!(
            "{what} ({})",
            match value {
                V::Opq(_) => "to an opaque value",
                _ => "to a value",
            }
        ))
    }

    /// The value of a sequence: its length is the fixed length or a function of the call, and
    /// it is at most `i64::MAX`.
    fn seq_value(&mut self, ty: &Ty, e: u32, fixed: Option<u64>, name: &str) -> Result<V, Stop> {
        let e = SeqE::of(&ty.at(e)).ok_or_else(|| Stop("a call result of a sequence that the check does not model".into()))?;
        let seq = self.apply(name, &e.sort());
        let n = if let Some(fixed) = fixed {
            bv_lit(u128::from(fixed), 64)
        } else {
            self.apply(&format!("{name}n"), "(_ BitVec 64)")
        };
        self.decls.assume.push(format!(
            "(and (= (seq.len {}) (bv2nat {})) (bvule {} {}))",
            seq.s,
            n.s,
            n.s,
            bv_lit(i64::MAX as u128, 64).s
        ));
        Ok(V::Seq(Sq { s: seq, e, n }))
    }
}
