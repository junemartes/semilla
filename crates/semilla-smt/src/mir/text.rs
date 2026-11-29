//! The text of a value in a model of the solver.

use super::{BTreeMap, IrTy, SeqE, Sq, T, Ty, V, lit_bool, lit_bv, parse_bv, seq_units, short_type, signed_lit, t};

/// The text of a value in a model.
pub(super) fn value_text(value: &V, ty: Option<&Ty>, model: &BTreeMap<String, String>) -> String {
    ModelText { model }.value(value, ty)
}

/// A model of the solver: the value of each term by its name.
struct ModelText<'a> {
    model: &'a BTreeMap<String, String>,
}

impl ModelText<'_> {
    /// The text of a value.
    fn value(&self, value: &V, ty: Option<&Ty>) -> String {
        match value {
            // [R75.2-2] A value that the model does not fix has no number in the text: the solver
            // gives it any number.
            V::Bv(term, _) | V::Bool(term) | V::Seq(Sq { s: term, .. }) if !term.x => "a value".into(),
            V::Bv(term, w) => self.bv(term, *w, ty),
            V::Bool(term) => self
                .model
                .get(&term.s)
                .cloned()
                .or_else(|| lit_bool(term).map(|v| v.to_string()))
                .unwrap_or_else(|| "?".into()),
            V::Unit => "()".into(),
            V::Tup(items) => self.tuple(items, ty),
            V::Enum { d, w, ds, f } => self.variant(d, *w, ds, f, ty),
            V::Ptr(_) => "a reference".into(),
            V::Opq(_) => "a value".into(),
            V::Undef => "no value".into(),
            V::Seq(Sq { s: term, e, .. }) => self.seq(term, *e, ty),
        }
    }

    /// The raw text of a bit-vector term: its model value, or its literal.
    fn raw_bv(&self, term: &T, w: u32) -> Option<String> {
        self.model
            .get(&term.s)
            .cloned()
            .or_else(|| lit_bv(term).map(|v| format!("(_ bv{v} {w})")))
    }

    /// The text of a bit-vector value: a signed integer, a `char`, or an unsigned integer.
    fn bv(&self, term: &T, w: u32, ty: Option<&Ty>) -> String {
        let raw = self.raw_bv(term, w).unwrap_or_else(|| "?".into());
        let bits = parse_bv(&raw);
        match (bits, ty.and_then(|ty| ty.get())) {
            (Some(v), Some(IrTy::Int(w, true))) => signed_lit(v, *w).to_string(),
            (Some(v), Some(IrTy::Char)) => u32::try_from(v)
                .ok()
                .and_then(char::from_u32)
                .map_or_else(|| v.to_string(), |c| format!("{c:?}")),
            (Some(v), _) => v.to_string(),
            (None, _) => raw,
        }
    }

    /// The text of a tuple, a struct, or a closure.
    fn tuple(&self, items: &[V], ty: Option<&Ty>) -> String {
        let types: Vec<Option<Ty>> = match ty.and_then(|ty| ty.get()) {
            Some(IrTy::Tuple(list)) => list.iter().map(|id| ty.map(|ty| ty.at(*id))).collect(),
            Some(IrTy::Adt { v, .. }) => v.first().map_or_default(|list| list.iter().map(|id| ty.map(|ty| ty.at(*id))).collect()),
            Some(IrTy::Clo { v, .. }) => v.iter().map(|id| ty.map(|ty| ty.at(*id))).collect(),
            _ => Vec::new(),
        };
        // A closure: its captures; the last part is the identity of its body.
        if let Some(IrTy::Clo { .. }) = ty.and_then(|ty| ty.get()) {
            let parts: Vec<String> = items
                .iter()
                .take(items.len().saturating_sub(1))
                .enumerate()
                .map(|(index, item)| self.value(item, types.get(index).and_then(|ty| ty.as_ref())))
                .collect();
            return if parts.is_empty() {
                "a closure".into()
            } else {
                format!("a closure with ({})", parts.join(", "))
            };
        }
        let parts: Vec<String> = items
            .iter()
            .enumerate()
            .map(|(index, item)| self.value(item, types.get(index).and_then(|ty| ty.as_ref())))
            .collect();
        match ty.and_then(|ty| ty.get()) {
            Some(IrTy::Adt { n, .. }) if parts.is_empty() => short_type(n),
            Some(IrTy::Adt { n, .. }) => format!("{} {{ {} }}", short_type(n), parts.join(", ")),
            _ => format!("({})", parts.join(", ")),
        }
    }

    /// The text of an enum value: the name of its variant and its fields.
    fn variant(&self, d: &T, w: u32, ds: &[u128], f: &[Vec<V>], ty: Option<&Ty>) -> String {
        let raw = self.raw_bv(d, w).unwrap_or_default();
        let bits = parse_bv(&raw);
        let Some(IrTy::Adt { v, vn, .. }) = ty.and_then(|ty| ty.get()) else {
            return "?".into();
        };
        let index = ds.iter().position(|value| Some(*value) == bits);
        let Some(index) = index else { return "?".into() };
        let name = vn.get(index).cloned().unwrap_or_else(|| format!("variant {index}"));
        let fields = f.get(index).cloned().unwrap_or_default();
        if fields.is_empty() {
            return name;
        }
        let types = v.get(index).cloned().unwrap_or_default();
        let parts: Vec<String> = fields
            .iter()
            .zip(types)
            .map(|(item, id)| self.value(item, ty.map(|ty| ty.at(id)).as_ref()))
            .collect();
        format!("{name}({})", parts.join(", "))
    }

    /// The text of a sequence value: each unit of its model value.
    fn seq(&self, term: &T, e: SeqE, ty: Option<&Ty>) -> String {
        let item = match ty.and_then(|ty| ty.get()) {
            Some(IrTy::Seq { e, .. }) => ty.map(|ty| ty.at(*e)),
            _ => None,
        };
        match self.model.get(&term.s) {
            Some(raw) => {
                let parts: Vec<String> = seq_units(raw)
                    .iter()
                    .map(|unit| {
                        let value = e.value(t(unit.clone()));
                        let mut known = BTreeMap::new();
                        known.insert(unit.clone(), unit.clone());
                        ModelText { model: &known }.value(&value, item.as_ref())
                    })
                    .collect();
                format!("[{}]", parts.join(", "))
            }
            None => "?".into(),
        }
    }
}
