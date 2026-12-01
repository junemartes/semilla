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
//!
//! [R128-2] The record of a body also lists the glue of each type of the workspace that the body
//! can drop (`GlueUse`): a type that a `drop` terminator drops, and a type in the generic
//! arguments of a call (generic code can drop a value of each type that it knows), through the
//! generic arguments of a type from outside the workspace, the elements of a tuple, an array, or
//! a slice, the captures of a closure, and the fields that need a drop. The MIR text of the body
//! names the type, not its glue, so an equal text is a proof only with an equal glue.

use std::collections::{BTreeMap, HashSet};

use rustc_middle::ty::{AdtDef, GenericArgsRef, Ty, TyCtxt, TyKind, TypingEnv};

use super::no_spans;

/// The inputs of the glue parts: the compiler and the typing environment of the body.
pub(crate) struct Glue<'tcx> {
    pub(crate) tcx: TyCtxt<'tcx>,
    pub(crate) typing: TypingEnv<'tcx>,
}

/// [R128-2] The drop glue of one type of the workspace: the type, the path of its definition, the
/// drop function of its `Drop` impl (the name of its body record), and each field that needs a
/// drop, with its type. A field whose type is of the workspace has its own `GlueUse`.
#[derive(serde::Serialize)]
pub(crate) struct GlueUse {
    t: String,
    a: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    d: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    p: Vec<String>,
}

/// [R128-2] The types of the workspace whose glue a body can run, by the type text.
#[derive(Default)]
pub(crate) struct GlueFound<'tcx> {
    seen: HashSet<Ty<'tcx>>,
    uses: BTreeMap<String, GlueUse>,
}

impl GlueFound<'_> {
    /// The glue of each type, in the order of the type texts.
    pub(crate) fn into_list(self) -> Vec<GlueUse> {
        self.uses.into_values().collect()
    }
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
        for (name, field) in self.dropped_fields(*def, args) {
            self.part(&format!("{prefix}{name}"), field, seen, out);
        }
    }

    /// Each field of an ADT whose type needs a drop, with its name (`Variant.field` for an enum
    /// with more than one variant) and its normalized type.
    fn dropped_fields(&self, def: AdtDef<'tcx>, args: GenericArgsRef<'tcx>) -> Vec<(String, Ty<'tcx>)> {
        let several = def.variants().len() > 1;
        def.variants()
            .iter()
            .flat_map(|variant| {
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
            })
            .filter(|(_, field)| field.needs_drop(self.tcx, self.typing))
            .collect()
    }

    /// [R128-2] Adds the glue of each type of the workspace that a drop of a value of `ty` can
    /// run: an ADT of the workspace with its own parts and the types of its fields, the generic
    /// arguments of an ADT from outside the workspace (a `Vec<T>` drops each `T`), the elements
    /// of a tuple, an array, or a slice, and the captures of a closure or a coroutine.
    pub(crate) fn record(&self, ty: Ty<'tcx>, found: &mut GlueFound<'tcx>) {
        if !found.seen.insert(ty) {
            return;
        }
        let inner: Vec<Ty<'tcx>> = match ty.kind() {
            TyKind::Adt(def, _) if def.is_manually_drop() || def.is_phantom_data() => Vec::new(),
            TyKind::Adt(def, args) if self.own(ty) => {
                let fields = self.dropped_fields(*def, args);
                let text = no_spans(&format!("{ty}"));
                let found_use = GlueUse {
                    t: text.clone(),
                    a: crate::reach::real_path(self.tcx, def.did()),
                    d: def.destructor(self.tcx).map(|destructor| self.tcx.def_path_str(destructor.did)),
                    p: fields.iter().map(|(name, field)| no_spans(&format!("{name}: {field}"))).collect(),
                };
                found.uses.insert(text, found_use);
                fields.into_iter().map(|(_, field)| field).collect()
            }
            TyKind::Adt(_, args) => args.types().collect(),
            TyKind::Tuple(items) => items.iter().collect(),
            TyKind::Array(item, _) | TyKind::Slice(item) | TyKind::Pat(item, _) => vec![*item],
            TyKind::Closure(_, args) => args.as_closure().upvar_tys().iter().collect(),
            TyKind::CoroutineClosure(_, args) => args.as_coroutine_closure().upvar_tys().iter().collect(),
            TyKind::Coroutine(_, args) => args.as_coroutine().upvar_tys().iter().collect(),
            _ => Vec::new(),
        };
        for inner in inner {
            self.record(inner, found);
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
