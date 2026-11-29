//! The local items that the MIR of an item names: the walk for `Keys::mentions`.

use std::collections::{HashMap, HashSet};

use rustc_middle::mir::visit::Visitor;
use rustc_middle::ty::{self, TyCtxt, TypeVisitableExt as _};
use rustc_span::def_id::DefId;

use super::{body_of, extern_body};

/// The local items that the MIR of `def` names (see [`super::Keys::mentions`]): each function, closure,
/// and coroutine in a type of a local or a constant (and the callee of a resolved call), each
/// constant (`Unevaluated`), and each static that a constant points to. The walk goes into the
/// MIR of the crates of the workspace that this crate uses.
pub(super) fn mentions_of(
    tcx: TyCtxt<'_>,
    def: DefId,
    implementors: &HashMap<DefId, Vec<DefId>>,
    workspace: &HashSet<rustc_span::def_id::CrateNum>,
) -> Vec<DefId> {
    let Some(body) = body_of(tcx, def).or_else(|| extern_body(tcx, def, workspace)) else {
        return Vec::new();
    };
    let mut walk = Walk {
        tcx,
        implementors,
        workspace,
        typing: ty::TypingEnv::post_analysis(tcx, def),
        found: HashSet::new(),
    };
    walk.visit_body(body);
    for constant in body.required_consts() {
        walk.visit_const_operand(constant, rustc_middle::mir::Location::START);
    }
    if def.is_local() {
        for promoted in tcx.promoted_mir(def) {
            walk.visit_body(promoted);
        }
    }
    let mut found: Vec<DefId> = walk.found.into_iter().filter(|named| *named != def).collect();
    found.sort_by_key(|def| tcx.def_path_hash(*def));
    found
}

/// The walk of the MIR of one item. It collects the local items that the MIR names.
struct Walk<'a, 'tcx> {
    tcx: TyCtxt<'tcx>,
    implementors: &'a HashMap<DefId, Vec<DefId>>,
    workspace: &'a HashSet<rustc_span::def_id::CrateNum>,
    typing: ty::TypingEnv<'tcx>,
    found: HashSet<DefId>,
}
impl<'tcx> Walk<'_, 'tcx> {
    fn add_ty(&mut self, ty: ty::Ty<'tcx>) {
        for arg in ty.walk() {
            let Some(ty) = arg.as_type() else { continue };
            let named = match ty.kind() {
                ty::FnDef(def, _) | ty::Closure(def, _) | ty::Coroutine(def, _) | ty::CoroutineClosure(def, _) => Some(*def),
                _ => None,
            };
            if let Some(named) = named {
                if named.is_local() || self.workspace.contains(&named.krate) {
                    self.found.insert(named);
                }
                if let Some(local) = self.implementors.get(&named) {
                    self.found.extend(local.iter().copied());
                }
            }
            // The callee of a call that the compiler resolves (a method of an impl in this
            // crate or in a crate of the workspace).
            if let ty::FnDef(callee, args) = ty.kind()
                && self.tcx.trait_of_assoc(*callee).is_some()
                && !args.has_param()
                && let Ok(Some(instance)) = ty::Instance::try_resolve(self.tcx, self.typing, *callee, args.skip_binder())
            {
                let resolved = instance.def_id();
                if resolved.is_local() || self.workspace.contains(&resolved.krate) {
                    self.found.insert(resolved);
                }
            }
        }
    }
}
impl Walk<'_, '_> {
    /// The local items of an allocation of a constant: a static, a function, the local
    /// implementors of a vtable, and the allocations that its pointers name (to a depth).
    fn alloc(&mut self, alloc: rustc_middle::mir::interpret::AllocId, depth: usize) {
        use rustc_middle::mir::interpret::GlobalAlloc;
        match self.tcx.try_get_global_alloc(alloc) {
            Some(GlobalAlloc::Static(def)) if def.is_local() => {
                self.found.insert(def);
            }
            Some(GlobalAlloc::Function { instance, .. }) => {
                let def = instance.def_id();
                if def.is_local() {
                    self.found.insert(def);
                }
                if let Some(local) = self.implementors.get(&def) {
                    self.found.extend(local.iter().copied());
                }
            }
            Some(GlobalAlloc::VTable(_, predicates)) => {
                let Some(principal) = predicates.principal_def_id() else { return };
                for item in self.tcx.associated_item_def_ids(principal) {
                    if let Some(local) = self.implementors.get(item) {
                        self.found.extend(local.iter().copied());
                    }
                }
            }
            Some(GlobalAlloc::Memory(memory)) if depth < 8 => {
                let pointers: Vec<_> = memory
                    .inner()
                    .provenance()
                    .ptrs()
                    .iter()
                    .map(|(_, provenance)| provenance.alloc_id())
                    .collect();
                for next in pointers {
                    self.alloc(next, depth + 1);
                }
            }
            _ => {}
        }
    }
}
impl<'tcx> Visitor<'tcx> for Walk<'_, 'tcx> {
    fn visit_const_operand(&mut self, constant: &rustc_middle::mir::ConstOperand<'tcx>, _location: rustc_middle::mir::Location) {
        self.add_ty(constant.const_.ty());
        match constant.const_ {
            rustc_middle::mir::Const::Unevaluated(unevaluated, _) => {
                if unevaluated.def.is_local() {
                    self.found.insert(unevaluated.def);
                }
                // A constant of a trait: the local impls give its value.
                if let Some(local) = self.implementors.get(&unevaluated.def) {
                    self.found.extend(local.iter().copied());
                }
            }
            rustc_middle::mir::Const::Val(rustc_middle::mir::ConstValue::Scalar(rustc_middle::mir::interpret::Scalar::Ptr(pointer, _)), _) => {
                self.alloc(pointer.provenance.alloc_id(), 0);
            }
            rustc_middle::mir::Const::Val(
                rustc_middle::mir::ConstValue::Indirect { alloc_id, .. } | rustc_middle::mir::ConstValue::Slice { alloc_id, .. },
                _,
            ) => self.alloc(alloc_id, 0),
            _ => {}
        }
    }
    fn visit_local_decl(&mut self, _local: rustc_middle::mir::Local, decl: &rustc_middle::mir::LocalDecl<'tcx>) {
        self.add_ty(decl.ty);
    }
}
