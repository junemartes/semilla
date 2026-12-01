//! [R125-3] The parts of the drop glue of a value (design 125).
//!
//! The drop glue of a type runs the `Drop` impl of the type (if it has one), then drops each
//! field whose type needs a drop (`Ty::needs_drop`, a fact of the compiler). A type of the
//! workspace can change its glue in a step (a new field with a destructor), and the MIR of a body
//! that drops a value of the type does not change: the `drop` terminator calls the new glue. So
//! a drop point of a value of a type of the workspace has the parts of the glue as its callees:
//! the `Drop` impl, and each field that needs a drop with its path and its type. A field whose
//! type is of the workspace has its own parts (`inner.name: String`). A type from outside the
//! workspace is one part: the step does not change its glue.

use rustc_middle::ty::{Ty, TyCtxt, TyKind, TypingEnv};

use super::no_spans;

/// The inputs of the glue parts: the compiler and the typing environment of the body.
pub(super) struct Glue<'tcx> {
    pub(super) tcx: TyCtxt<'tcx>,
    pub(super) typing: TypingEnv<'tcx>,
}

impl<'tcx> Glue<'tcx> {
    /// The parts of the glue of a type: empty for a type from outside the workspace.
    pub(super) fn parts(&self, ty: Ty<'tcx>) -> Vec<String> {
        let mut out = Vec::new();
        if self.own(ty) {
            self.walk(ty, "", &mut vec![ty], &mut out);
        }
        out
    }

    /// True for an ADT whose definition is in a file of the workspace.
    fn own(&self, ty: Ty<'tcx>) -> bool {
        match ty.kind() {
            TyKind::Adt(def, _) => crate::spans::range(self.tcx, self.tcx.def_span(def.did()), &mut Vec::new()).is_some(),
            _ => false,
        }
    }

    /// The parts of an ADT of the workspace: its `Drop` impl, then each field that needs a drop.
    /// `seen` holds the types on the path from the value, so a recursive type ends.
    fn walk(&self, ty: Ty<'tcx>, prefix: &str, seen: &mut Vec<Ty<'tcx>>, out: &mut Vec<String>) {
        let TyKind::Adt(def, args) = ty.kind() else { return };
        if def.destructor(self.tcx).is_some() {
            out.push(no_spans(&format!("<{ty} as Drop>::drop")));
        }
        let several = def.variants().len() > 1;
        let fields = def.variants().iter().flat_map(|variant| {
            variant.fields.iter().map(move |field| {
                let name = if several {
                    format!("{}.{}", variant.name, field.name)
                } else {
                    field.name.to_string()
                };
                let raw = field.ty(self.tcx, args);
                let ty = self
                    .tcx
                    .try_normalize_erasing_regions(self.typing, raw)
                    .unwrap_or_else(|_| raw.skip_normalization());
                (name, ty)
            })
        });
        for (name, field) in fields.filter(|(_, field)| field.needs_drop(self.tcx, self.typing)) {
            self.part(&format!("{prefix}{name}"), field, seen, out);
        }
    }

    /// The parts of one field: the parts of a type of the workspace, else the path and the type.
    fn part(&self, path: &str, ty: Ty<'tcx>, seen: &mut Vec<Ty<'tcx>>, out: &mut Vec<String>) {
        if self.own(ty) && !seen.contains(&ty) {
            seen.push(ty);
            self.walk(ty, &format!("{path}."), seen, out);
            seen.pop();
        } else {
            out.push(no_spans(&format!("{path}: {ty}")));
        }
    }
}
