//! [R128-6] The bodies of the workspace that code from outside the workspace runs.
//!
//! A body of the workspace can run with no call in a body of the workspace: a closure or a
//! function item that a function of the standard library calls (`fold`, `map`, `sort_by`), a
//! trait impl that library code calls through a generic bound (`Display::fmt` through
//! `format!`, `Clone::clone` through `to_vec`), and each method of a vtable. The walk reads the
//! instances that the compiler resolves, as the collector of the mono items does: from an
//! instance of code from outside the workspace, each call, each drop, each function pointer,
//! and each vtable of an unsize cast in its monomorphized MIR. An instance whose definition is
//! in a crate of the workspace is a reached body. An instance from outside the workspace is
//! read only when its generic arguments name a definition of the workspace: with no such
//! argument, the code can reach the workspace only through a value that a body of the workspace
//! makes, and the walk of that body finds it.
//!
//! The walk of one instance reads at most [`BUDGET`] instances. A walk that stops gives the
//! safe set: each closure and each function item of the workspace in the generic arguments of
//! the instances that it did not read, and each method of each impl of each type of the
//! workspace in them.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap, HashSet};

use rustc_middle::mir::visit::Visitor;
use rustc_middle::mir::{self, CastKind, Location, Rvalue, Terminator, TerminatorKind};
use rustc_middle::ty::adjustment::PointerCoercion;
use rustc_middle::ty::{self, Instance, Ty, TyCtxt, TypingEnv};
use rustc_public::CrateDef;
use rustc_public::rustc_internal;

/// The most instances from outside the workspace that the walk of one instance reads.
const BUDGET: usize = 2_000;

/// What code from outside the workspace runs of the workspace.
#[derive(Clone, Default)]
pub(crate) struct Found {
    /// The instances of the workspace that the code runs.
    pub(crate) reached: Vec<rustc_public::mir::mono::Instance>,
    /// The names of the safe set of a walk that stops (see the module).
    pub(crate) open: BTreeSet<String>,
}

thread_local! {
    /// The result of each walk of the run, by its first instance.
    static MEMO: RefCell<HashMap<rustc_public::mir::mono::Instance, Found>> = RefCell::new(HashMap::new());
}

/// The walk from one instance from outside the workspace.
struct Walk<'tcx> {
    tcx: TyCtxt<'tcx>,
    seen: HashSet<Instance<'tcx>>,
    todo: Vec<Instance<'tcx>>,
    reached: Vec<Instance<'tcx>>,
}

/// The instances that one monomorphized body uses.
struct Uses<'a, 'tcx> {
    tcx: TyCtxt<'tcx>,
    instance: Instance<'tcx>,
    body: &'a mir::Body<'tcx>,
    /// Each used instance, and true for the callee of a call.
    out: Vec<(Instance<'tcx>, bool)>,
}

impl Found {
    /// The bodies of the workspace that an instance from outside the workspace runs, or
    /// `None` when the instance is of the workspace or names no definition of the workspace.
    pub(crate) fn of(instance: rustc_public::mir::mono::Instance) -> Option<Found> {
        if let Some(found) = MEMO.with(|memo| memo.borrow().get(&instance).cloned()) {
            return Some(found);
        }
        let found = ty::tls::with(|tcx| {
            let internal = rustc_internal::internal(tcx, instance);
            let walk = Walk::new(tcx);
            (!walk.own_def(internal.def_id()) && walk.names_workspace(internal.args)).then(|| walk.run(internal))
        })?;
        MEMO.with(|memo| memo.borrow_mut().insert(instance, found.clone()));
        Some(found)
    }

    /// True for an instance of a generic body: the item that holds the body (the body itself,
    /// or the item of a closure) has generic parameters. The arguments of a closure type are no
    /// generic parameters of the closure.
    pub(crate) fn generic(instance: rustc_public::mir::mono::Instance) -> bool {
        ty::tls::with(|tcx| {
            let def = rustc_internal::internal(tcx, instance).def_id();
            tcx.generics_of(tcx.typeck_root_def_id(def)).requires_monomorphization(tcx)
        })
    }

    /// The instances that a body of the workspace uses with no call of its own MIR that names
    /// them: each body of the workspace that it uses by a function pointer, a vtable, or a drop
    /// (the first list), and each instance from outside the workspace that names the workspace
    /// (the second list).
    pub(crate) fn uses(
        instance: rustc_public::mir::mono::Instance,
    ) -> (Vec<rustc_public::mir::mono::Instance>, Vec<rustc_public::mir::mono::Instance>) {
        ty::tls::with(|tcx| {
            let walk = Walk::new(tcx);
            let internal = rustc_internal::internal(tcx, instance);
            let used = walk.used(internal);
            let own = used
                .iter()
                .filter(|(used, call)| !call && walk.own_item(*used))
                .map(|(used, _)| rustc_internal::stable(*used));
            let outside = used
                .iter()
                .filter(|(used, _)| !walk.own_item(*used) && walk.names_workspace(used.args))
                .map(|(used, _)| rustc_internal::stable(*used));
            (own.collect(), outside.collect())
        })
    }
}

impl<'tcx> Walk<'tcx> {
    fn new(tcx: TyCtxt<'tcx>) -> Walk<'tcx> {
        Walk {
            tcx,
            seen: HashSet::new(),
            todo: Vec::new(),
            reached: Vec::new(),
        }
    }

    /// True for a definition in a crate of the workspace.
    fn own_def(&self, def_id: rustc_span::def_id::DefId) -> bool {
        crate::config::is_workspace_crate(self.tcx, def_id.krate)
    }

    /// True when a type names a definition of the workspace: an ADT, a closure, a function
    /// item, a coroutine, or the trait of a trait object.
    fn own_ty(&self, ty: Ty<'tcx>) -> bool {
        match ty.kind() {
            ty::Adt(def, _) => self.own_def(def.did()),
            ty::FnDef(def, _) | ty::Closure(def, _) | ty::Coroutine(def, _) | ty::CoroutineClosure(def, _) => self.own_def(*def),
            ty::Dynamic(predicates, ..) => predicates.principal_def_id().is_some_and(|def| self.own_def(def)),
            _ => false,
        }
    }

    /// True when generic arguments name a definition of the workspace.
    fn names_workspace(&self, args: ty::GenericArgsRef<'tcx>) -> bool {
        args.iter()
            .flat_map(ty::GenericArg::walk)
            .filter_map(ty::GenericArg::as_type)
            .any(|ty| self.own_ty(ty))
    }

    /// Reads the instances from `first` to the end or to the budget.
    fn run(mut self, first: Instance<'tcx>) -> Found {
        self.seen.insert(first);
        self.todo.push(first);
        while self.seen.len() <= BUDGET
            && let Some(next) = self.todo.pop()
        {
            self.read(next);
        }
        let open = self.todo.iter().flat_map(|instance| self.safe_set(*instance)).collect();
        Found {
            reached: self.reached.iter().map(|instance| rustc_internal::stable(*instance)).collect(),
            open,
        }
    }

    /// True for an instance of a body of the workspace.
    fn own_item(&self, instance: Instance<'tcx>) -> bool {
        matches!(instance.def, ty::InstanceKind::Item(def) if self.own_def(def))
    }

    /// The instances that the monomorphized body of an instance uses (none for an instance with
    /// no body: an intrinsic, a virtual call, an item with no MIR).
    fn used(&self, instance: Instance<'tcx>) -> Vec<(Instance<'tcx>, bool)> {
        let readable = match instance.def {
            ty::InstanceKind::Item(def) => self.tcx.intrinsic(def).is_none() && self.tcx.is_mir_available(def),
            ty::InstanceKind::Shim(_) => true,
            _ => false,
        };
        if !readable {
            return Vec::new();
        }
        let body = self.tcx.instance_mir(instance.def);
        let mut uses = Uses {
            tcx: self.tcx,
            instance,
            body,
            out: Vec::new(),
        };
        uses.visit_body(body);
        uses.out
    }

    /// Reads the body of one instance from outside the workspace.
    fn read(&mut self, instance: Instance<'tcx>) {
        self.used(instance).into_iter().for_each(|(used, _)| self.take(used));
    }

    /// Sorts one used instance: a body of the workspace is reached; an instance from outside the
    /// workspace that names the workspace is read later.
    fn take(&mut self, used: Instance<'tcx>) {
        if self.own_item(used) {
            if !self.reached.contains(&used) {
                self.reached.push(used);
            }
            return;
        }
        if self.names_workspace(used.args) && self.seen.insert(used) {
            self.todo.push(used);
        }
    }

    /// The safe set of an instance that the walk did not read: each closure and function item
    /// of the workspace in its generic arguments, and each method of each impl of each ADT of
    /// the workspace in them.
    fn safe_set(&self, instance: Instance<'tcx>) -> Vec<String> {
        instance
            .args
            .iter()
            .flat_map(ty::GenericArg::walk)
            .filter_map(ty::GenericArg::as_type)
            .filter(|ty| self.own_ty(*ty))
            .flat_map(|ty| match ty.kind() {
                ty::Adt(def, _) => self.methods_of(def.did()),
                ty::FnDef(def, _) | ty::Closure(def, _) | ty::Coroutine(def, _) | ty::CoroutineClosure(def, _) => vec![*def],
                _ => Vec::new(),
            })
            .map(|def| rustc_internal::stable(def).name())
            .collect()
    }

    /// Each method of each impl of an ADT: the inherent impls, and the trait impls of each crate
    /// of the workspace.
    fn methods_of(&self, adt: rustc_span::def_id::DefId) -> Vec<rustc_span::def_id::DefId> {
        let tcx = self.tcx;
        let crates =
            std::iter::once(rustc_span::def_id::LOCAL_CRATE).chain(tcx.crates(()).iter().copied().filter(|krate| self.own_def(krate.as_def_id())));
        let trait_impls = crates.flat_map(|krate| tcx.trait_impls_in_crate(krate).iter().copied()).filter(|imp| {
            tcx.type_of(*imp)
                .instantiate_identity()
                .skip_norm_wip()
                .ty_adt_def()
                .is_some_and(|def| def.did() == adt)
        });
        tcx.inherent_impls(adt)
            .iter()
            .copied()
            .chain(trait_impls)
            .flat_map(|imp| tcx.associated_item_def_ids(imp).iter().copied())
            .filter(|item| matches!(tcx.def_kind(*item), rustc_hir::def::DefKind::AssocFn))
            .collect()
    }
}

impl<'tcx> Uses<'_, 'tcx> {
    /// A type of the body in the instance.
    fn mono<T: ty::TypeFoldable<TyCtxt<'tcx>>>(&self, value: T) -> T {
        self.instance.instantiate_mir_and_normalize_erasing_regions(
            self.tcx,
            TypingEnv::fully_monomorphized(),
            ty::EarlyBinder::bind(self.tcx, value),
        )
    }

    /// The instance of a function that the body calls (`direct`) or makes a pointer of.
    fn function(&mut self, ty: Ty<'tcx>, direct: bool) {
        let ty::FnDef(def, args) = *self.mono(ty).kind() else { return };
        let Some(args) = args.no_bound_vars() else { return };
        let env = TypingEnv::fully_monomorphized();
        let found = if direct {
            Instance::try_resolve(self.tcx, env, def, args).ok().flatten()
        } else {
            Instance::resolve_for_fn_ptr(self.tcx, env, def, args)
        };
        self.out.extend(found.map(|instance| (instance, direct)));
    }

    /// The methods of the vtable of an unsize cast to a trait object, and the drop glue of the
    /// source type.
    fn vtable(&mut self, source: Ty<'tcx>, target: Ty<'tcx>) {
        let (source, target) = (self.mono(source), self.mono(target));
        let (Some(source), Some(target)) = (
            source.builtin_deref(true).or_else(|| source.boxed_ty()),
            target.builtin_deref(true).or_else(|| target.boxed_ty()),
        ) else {
            return;
        };
        let env = TypingEnv::fully_monomorphized();
        let (source, target) = self.tcx.struct_lockstep_tails_for_codegen(source, target, env);
        let ty::Dynamic(predicates, ..) = target.kind() else { return };
        if source.is_trait() {
            return;
        }
        if let Some(principal) = predicates.principal() {
            let trait_ref = self.tcx.instantiate_bound_regions_with_erased(principal.with_self_ty(self.tcx, source));
            let methods = self.tcx.vtable_entries(trait_ref).iter().filter_map(|entry| match entry {
                ty::VtblEntry::Method(instance) => Some(*instance),
                _ => None,
            });
            self.out.extend(methods.map(|instance| (instance, false)));
        }
        self.out.push((Instance::resolve_drop_glue(self.tcx, source), false));
    }
}

impl<'tcx> Visitor<'tcx> for Uses<'_, 'tcx> {
    fn visit_rvalue(&mut self, rvalue: &Rvalue<'tcx>, location: Location) {
        if let Rvalue::Cast(CastKind::PointerCoercion(coercion, _), operand, target) = rvalue {
            let source = operand.ty(self.body, self.tcx);
            match coercion {
                PointerCoercion::Unsize => self.vtable(source, *target),
                PointerCoercion::ReifyFnPointer(_) => self.function(source, false),
                PointerCoercion::ClosureFnPointer(_) => {
                    if let ty::Closure(def, args) = *self.mono(source).kind() {
                        self.out
                            .push((Instance::resolve_closure(self.tcx, def, args, ty::ClosureKind::FnOnce), false));
                    }
                }
                _ => {}
            }
        }
        self.super_rvalue(rvalue, location);
    }

    fn visit_terminator(&mut self, terminator: &Terminator<'tcx>, location: Location) {
        match &terminator.kind {
            TerminatorKind::Call { func, .. } | TerminatorKind::TailCall { func, .. } => self.function(func.ty(self.body, self.tcx), true),
            TerminatorKind::Drop { place, .. } => {
                let ty = self.mono(place.ty(self.body, self.tcx).ty);
                self.out.push((Instance::resolve_drop_glue(self.tcx, ty), false));
            }
            _ => {}
        }
        self.super_terminator(terminator, location);
    }
}

/// [R128-6] The trait methods that code from outside the workspace can run for a generic body:
/// each method of each trait bound (with its supertraits) of each type parameter that the body
/// gives to a function from outside the workspace. A generic body has no instance of its own,
/// so the trait methods of its bounds are the safe set (R61.3-3 gives the impl methods).
pub(crate) struct Bounds<'tcx> {
    tcx: TyCtxt<'tcx>,
    def: rustc_span::def_id::DefId,
}

impl Bounds<'_> {
    /// The trait methods of a generic body, by their names in a call.
    pub(crate) fn methods(item: rustc_public::CrateItem, body: &rustc_public::mir::Body) -> Vec<String> {
        ty::tls::with(|tcx| {
            let bounds = Bounds {
                tcx,
                def: rustc_internal::internal(tcx, item.def_id()),
            };
            let params = bounds.params(body);
            let traits = bounds.traits_of(&params);
            let names: BTreeSet<String> = traits
                .iter()
                .flat_map(|one| tcx.associated_item_def_ids(*one).iter().copied())
                .filter(|method| matches!(tcx.def_kind(*method), rustc_hir::def::DefKind::AssocFn))
                .map(|method| rustc_internal::stable(method).name())
                .collect();
            names.into_iter().collect()
        })
    }

    /// The indexes of the type parameters in the generic arguments of each call of a function
    /// from outside the workspace.
    fn params(&self, body: &rustc_public::mir::Body) -> BTreeSet<u32> {
        body.blocks
            .iter()
            .filter_map(|block| match &block.terminator.kind {
                rustc_public::mir::TerminatorKind::Call { func, .. } => func.ty(body.locals()).ok(),
                _ => None,
            })
            .filter_map(|callee| match rustc_internal::internal(self.tcx, callee).kind() {
                ty::FnDef(def, args) if !crate::config::is_workspace_crate(self.tcx, def.krate) => Some(args.skip_binder()),
                _ => None,
            })
            .flat_map(|args| args.iter().flat_map(ty::GenericArg::walk).collect::<Vec<_>>())
            .filter_map(|arg| match arg.as_type().map(Ty::kind) {
                Some(ty::Param(param)) => Some(param.index),
                _ => None,
            })
            .collect()
    }

    /// The traits of the bounds of the body on the type parameters of a set, with their
    /// supertraits (the environment of the body, which the compiler elaborates).
    fn traits_of(&self, params: &BTreeSet<u32>) -> Vec<rustc_span::def_id::DefId> {
        let traits: HashSet<rustc_span::def_id::DefId> = self
            .tcx
            .param_env(self.def)
            .caller_bounds()
            .filter_map(ty::Clause::as_trait_clause)
            .filter(|clause| matches!(clause.skip_binder().self_ty().kind(), ty::Param(param) if params.contains(&param.index)))
            .map(|clause| clause.skip_binder().def_id())
            .collect();
        traits.into_iter().collect()
    }
}
