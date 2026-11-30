//! The types whose values a MIR element holds (design 120, R120.8-1).
//!
//! An element holds a value of a type when it moves or copies an operand of the type, when it
//! drops a place of the type, or when a call returns a value of the type into its destination.
//! The compiled code of such an element depends on the layout of the type: its fields, their
//! types, and their order. A value holds each type that it contains by value: the fields of a
//! struct, an enum, or a union of the workspace, the elements of a tuple, an array, or a slice,
//! the generic arguments of a type outside the workspace, and the captures of a closure. A
//! reference, a raw pointer, and a function pointer hold no value of their target.

use rustc_middle::ty::{self, TyCtxt};
use rustc_span::def_id::DefId;

/// The most types that the walk of one value reads.
const MAX_TYPES: usize = 256;

/// The walk of the types that a value holds.
pub(crate) struct ByValue<'tcx> {
    pub tcx: TyCtxt<'tcx>,
}

impl<'tcx> ByValue<'tcx> {
    /// The structs, the enums, and the unions whose values a value of `ty` holds, `ty` first.
    pub(crate) fn types(&self, ty: ty::Ty<'tcx>) -> Vec<DefId> {
        let mut seen = std::collections::HashSet::new();
        let mut queue = vec![ty];
        let mut found = Vec::new();
        while let Some(ty) = queue.pop() {
            if seen.len() < MAX_TYPES && seen.insert(ty) {
                found.extend(self.step(ty, &mut queue));
            }
        }
        found
    }

    /// The ADT of one type, and the types that it holds by value into `queue`.
    fn step(&self, ty: ty::Ty<'tcx>, queue: &mut Vec<ty::Ty<'tcx>>) -> Option<DefId> {
        match ty.kind() {
            ty::Adt(def, args) if crate::config::is_workspace_crate(self.tcx, def.did().krate) => {
                queue.extend(def.all_fields().map(|field| field.ty(self.tcx, args).skip_norm_wip()));
                Some(def.did())
            }
            ty::Adt(_, args) => {
                queue.extend(args.types());
                None
            }
            ty::Tuple(list) => {
                queue.extend(list.iter());
                None
            }
            ty::Array(inner, _) | ty::Slice(inner) => {
                queue.push(*inner);
                None
            }
            ty::Closure(_, args) => {
                queue.extend(args.as_closure().upvar_tys());
                None
            }
            _ => None,
        }
    }
}
