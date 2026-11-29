//! The free values of a free outcome of a version.

use super::{Arc, Decls, Ir, IrTy, Loc, Stop, T, Ty, V, bv_lit, call_value, discriminants};

/// The inputs and the run state that the free values of one outcome use: the terms and the
/// sorts of the inputs, and the slots and the types where a free reference gets a new place.
pub(super) struct FreeValues<'f> {
    pub(super) decls: &'f mut Decls,
    pub(super) args: &'f [T],
    pub(super) sorts: &'f [String],
    pub(super) slots: &'f mut Vec<V>,
    pub(super) types: &'f mut Vec<Option<Ty>>,
}

impl FreeValues<'_> {
    /// [R80.1-5] A free value of a type for the free outcome of a version: a free function of the
    /// inputs (as `call_value`), and a reference is a new place with a free value (a returned
    /// reference of a free outcome refers to a value that no input gives).
    pub(super) fn value(&mut self, ty: &Ty, name: &str, depth: usize) -> Result<V, Stop> {
        if depth > 6 {
            return Err(Stop("a free result of a deep type".into()));
        }
        Ok(match ty.get().cloned() {
            Some(IrTy::Ref(_, inner)) => {
                let target = self.value(&ty.at(inner), &format!("{name}t"), depth + 1)?;
                self.slots.push(target);
                self.types.push(Some(ty.at(inner)));
                V::Ptr(Loc {
                    slot: self.slots.len() - 1,
                    path: Vec::new(),
                })
            }
            Some(IrTy::Tuple(items)) => {
                let mut values = Vec::new();
                for (index, item) in items.iter().enumerate() {
                    values.push(self.value(&ty.at(*item), &format!("{name}f{index}"), depth + 1)?);
                }
                V::Tup(values)
            }
            Some(IrTy::Adt { e: false, v, .. }) => {
                let mut values = Vec::new();
                for (index, item) in v.first().cloned().unwrap_or_default().iter().enumerate() {
                    values.push(self.value(&ty.at(*item), &format!("{name}f{index}"), depth + 1)?);
                }
                V::Tup(values)
            }
            Some(IrTy::Adt { e: true, v, d, dt, .. }) => {
                let (w, ds) = discriminants(&ty.ir, &d, dt);
                let discriminant = Ty {
                    ir: Arc::new(Ir {
                        t: vec![IrTy::Int(w, false)],
                        ..Ir::default()
                    }),
                    id: 0,
                };
                let V::Bv(discr, _) = call_value(self.decls, &discriminant, &format!("{name}d"), self.args, self.sorts, 0)? else {
                    return Err(Stop("a free discriminant".into()));
                };
                let valid: Vec<String> = ds.iter().map(|value| format!("(= {} {})", discr.s, bv_lit(*value, w).s)).collect();
                if !valid.is_empty() {
                    self.decls.assume.push(format!("(or {} false)", valid.join(" ")));
                }
                let mut fields = Vec::new();
                for (vi, variant) in v.iter().enumerate() {
                    let mut values = Vec::new();
                    for (index, item) in variant.iter().enumerate() {
                        values.push(self.value(&ty.at(*item), &format!("{name}v{vi}f{index}"), depth + 1)?);
                    }
                    fields.push(values);
                }
                V::Enum { d: discr, w, ds, f: fields }
            }
            _ => call_value(self.decls, ty, name, self.args, self.sorts, 0)?,
        })
    }
}
