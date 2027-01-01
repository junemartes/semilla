//! The code that a body can run with no direct call (batch 5f, A1).
//!
//! The call list of a body does not show these routes:
//!
//! - **A function as a value.** `map(std::fs::remove_file)` has no call of that function. A type
//!   in the generic arguments of a call can also name a function or a closure.
//! - **Drop glue.** A `Drop` terminator, or a value that goes to generic code, runs
//!   `Drop::drop` of the type and of its fields.
//! - **Code that the driver cannot examine.** A foreign function, inline assembly, a trait
//!   object or a type parameter that goes to another crate.

use std::collections::{BTreeSet, HashSet};

use rustc_middle::ty::{self, Ty, TyCtxt};
use rustc_public::mir::visit::{Location, MirVisitor};
use rustc_public::mir::{BasicBlock, Body, CastKind, LocalDecl, Operand, Place, PointerCoercion, Rvalue, StatementKind, TerminatorKind};
use rustc_public::rustc_internal;
use rustc_public::ty::MirConst;
use rustc_span::def_id::DefId;

/// The facts of one body.
#[derive(Default)]
pub(crate) struct Reach {
    /// The functions of other crates that the body uses as a value: the def id.
    pub extern_values: Vec<DefId>,
    /// The local functions, closures, and coroutines in the types of the body.
    pub callees: BTreeSet<String>,
    /// The code that the driver cannot examine.
    pub gaps: Vec<String>,
    /// [R128-2] The drop glue of each type of the workspace that the body drops or gives to
    /// generic code.
    pub glue: Vec<crate::graph::glue::GlueUse>,
}

/// The path of an item of a different crate, with the name of that crate first (batch 5y, C4).
/// For a crate that the code gets with an `extern crate` item (`#![no_std]` with `extern crate
/// std;`), the compiler prints the path of the item first: `data_encoding::std::fs::metadata`.
/// This function puts the name of the crate in the place of the path of the item.
pub(crate) fn extern_crate_path(tcx: TyCtxt<'_>, path: String) -> String {
    use rustc_crate_store::ExternCrateSource;
    for krate in tcx.crates(()) {
        let Some(ExternCrateSource::Extern(item)) = tcx.extern_crate(*krate).map(|found| found.src) else {
            continue;
        };
        if !item.is_local() {
            continue;
        }
        let prefix = ty::print::with_no_trimmed_paths!(tcx.def_path_str(item));
        if let Some(rest) = path.strip_prefix(&prefix).filter(|rest| rest.starts_with("::")) {
            return format!("{}{rest}", tcx.crate_name(*krate));
        }
    }
    path
}

/// The def path of an item in the crate that defines it (no re-export path), with the crate
/// name first.
pub(crate) fn real_path(tcx: TyCtxt<'_>, def_id: DefId) -> String {
    ty::print::with_no_visible_paths!(ty::print::with_resolve_crate_name!(ty::print::with_no_trimmed_paths!(
        tcx.def_path_str(def_id)
    )))
}

/// The name of the crate that defines an item.
pub(crate) fn crate_name(tcx: TyCtxt<'_>, def_id: DefId) -> String {
    tcx.crate_name(def_id.krate).to_string()
}

/// True for a crate of the standard library.
pub(crate) fn is_std(name: &str) -> bool {
    crate::stdlib::is_std_name(name)
}

/// Where a type comes from.
#[derive(Clone, Copy, PartialEq)]
enum Site {
    /// A generic argument of a call to a function of another crate: that code can run what the
    /// type holds.
    ExternCall,
    /// Each other place of the body.
    Body,
}

/// Records the functions in `ty` and the code that the driver cannot examine (through the generic
/// arguments, not through the fields).
fn note_types<'tcx>(tcx: TyCtxt<'tcx>, ty: Ty<'tcx>, site: Site, reach: &mut Reach) {
    let gap = |reach: &mut Reach, text: &str| {
        if site == Site::ExternCall && !reach.gaps.iter().any(|g| g == text) {
            reach.gaps.push(text.to_string());
        }
    };
    let mut walker = ty.walk();
    while let Some(arg) = walker.next() {
        let Some(inner) = arg.as_type() else { continue };
        match inner.kind() {
            ty::Dynamic(..) => gap(reach, "a call to another crate with a trait object in its generic arguments"),
            ty::FnPtr(..) => gap(reach, "a call to another crate with a function pointer in its generic arguments"),
            ty::Param(_) | ty::Alias(..) | ty::Placeholder(_) | ty::Bound(..) | ty::Infer(_) => {
                gap(reach, "a call to another crate with a type parameter in its generic arguments");
            }
            ty::FnDef(def_id, _) => {
                if def_id.is_local() {
                    if !tcx.is_foreign_item(*def_id) {
                        reach.callees.insert(tcx.def_path_str(*def_id));
                    }
                } else if !reach.extern_values.contains(def_id) {
                    reach.extern_values.push(*def_id);
                }
            }
            ty::Closure(def_id, args) | ty::Coroutine(def_id, args) | ty::CoroutineClosure(def_id, args) => {
                if def_id.is_local() {
                    reach.callees.insert(tcx.def_path_str(*def_id));
                }
                // The arguments of a closure type have its signature as a function pointer
                // type. That is not a value. The values are the captures. The other arguments
                // are the arguments of the function that has the closure.
                walker.skip_current_subtree();
                let (parent, upvars) = match inner.kind() {
                    ty::Closure(..) => (args.as_closure().parent_args(), args.as_closure().upvar_tys()),
                    ty::Coroutine(..) => (args.as_coroutine().parent_args(), args.as_coroutine().upvar_tys()),
                    _ => (args.as_coroutine_closure().parent_args(), args.as_coroutine_closure().upvar_tys()),
                };
                for part in parent.iter().filter_map(|arg| arg.as_type()).chain(upvars) {
                    note_types(tcx, part, site, reach);
                }
            }
            _ => {}
        }
    }
}

/// Records the drops in a value of the type `ty` whose code the driver cannot examine.
fn note_drops<'tcx>(tcx: TyCtxt<'tcx>, ty: Ty<'tcx>, gaps: &mut Vec<String>, seen: &mut HashSet<Ty<'tcx>>) {
    if !seen.insert(ty) || seen.len() > 4096 {
        return;
    }
    let gap = |gaps: &mut Vec<String>, text: &str| {
        if !gaps.iter().any(|g| g == text) {
            gaps.push(text.to_string());
        }
    };
    match ty.kind() {
        ty::Adt(def, args) => {
            if def.is_manually_drop() || def.is_phantom_data() {
                return;
            }
            // A container drops its contents: `Vec<T>` drops each `T` in its own `Drop` impl.
            for inner in args.types() {
                note_drops(tcx, inner, gaps, seen);
            }
            // The fields of a type of the standard library are private: the type itself is the fact.
            if is_std(&crate_name(tcx, def.did())) {
                return;
            }
            for field in def.all_fields() {
                note_drops(tcx, field.ty(tcx, args).skip_norm_wip(), gaps, seen);
            }
        }
        ty::Tuple(items) => {
            for item in *items {
                note_drops(tcx, item, gaps, seen);
            }
        }
        ty::Array(inner, _) | ty::Slice(inner) | ty::Pat(inner, _) => note_drops(tcx, *inner, gaps, seen),
        ty::Closure(_, args) => {
            for upvar in args.as_closure().upvar_tys() {
                note_drops(tcx, upvar, gaps, seen);
            }
        }
        ty::CoroutineClosure(_, args) => {
            for upvar in args.as_coroutine_closure().upvar_tys() {
                note_drops(tcx, upvar, gaps, seen);
            }
        }
        // The body of the coroutine has the drops of its own locals. The value has the captures.
        ty::Coroutine(_, args) => {
            for upvar in args.as_coroutine().upvar_tys() {
                note_drops(tcx, upvar, gaps, seen);
            }
        }
        ty::Dynamic(..) => gap(gaps, "a drop of a trait object"),
        ty::Param(_) | ty::Alias(..) | ty::Placeholder(_) | ty::Bound(..) | ty::Infer(_) => gap(gaps, "a drop of a value of a type parameter"),
        _ => {}
    }
}

/// The facts of a body. `owner` is the item of the body.
pub(crate) fn body_reach(owner: rustc_public::DefId, body: &Body) -> Reach {
    ty::tls::with(|tcx| {
        // A function or a closure as a value: in the type of a local or of a constant.
        struct Values<'a, 'tcx> {
            tcx: TyCtxt<'tcx>,
            reach: &'a mut Reach,
        }
        impl MirVisitor for Values<'_, '_> {
            fn visit_mir_const(&mut self, constant: &MirConst, _location: Location) {
                note_types(self.tcx, rustc_internal::internal(self.tcx, constant.ty()), Site::Body, self.reach);
            }
        }
        let owner = rustc_internal::internal(tcx, owner);
        let typing = ty::TypingEnv::post_analysis(tcx, owner);
        let mut reach = Reach::default();
        let locals = body.locals();

        for local in locals {
            note_types(tcx, rustc_internal::internal(tcx, local.ty), Site::Body, &mut reach);
        }
        Values { tcx, reach: &mut reach }.visit_body(body);

        let mut scan = BodyScan {
            tcx,
            typing,
            locals,
            reach,
            seen: HashSet::new(),
            glue: crate::graph::glue::GlueFound::default(),
        };
        for block in &body.blocks {
            scan.note_block(block);
        }
        scan.finish()
    })
}

/// The scan of the blocks of one body for the casts, the calls, and the drops.
struct BodyScan<'a, 'tcx> {
    tcx: TyCtxt<'tcx>,
    typing: ty::TypingEnv<'tcx>,
    locals: &'a [LocalDecl],
    reach: Reach,
    /// The types whose drops the scan read: the body drops a value of the type, or a call gives
    /// the type to generic code.
    seen: HashSet<Ty<'tcx>>,
    /// [R128-2] The types of the workspace whose glue the body can run.
    glue: crate::graph::glue::GlueFound<'tcx>,
}

impl BodyScan<'_, '_> {
    fn note_block(&mut self, block: &BasicBlock) {
        let tcx = self.tcx;
        for statement in &block.statements {
            let StatementKind::Assign(_, Rvalue::Cast(CastKind::PointerCoercion(PointerCoercion::Unsize), operand, target)) = &statement.kind else {
                continue;
            };
            if let Ok(source) = operand.ty(self.locals) {
                note_types(tcx, rustc_internal::internal(tcx, source), Site::Body, &mut self.reach);
            }
            note_types(tcx, rustc_internal::internal(tcx, *target), Site::Body, &mut self.reach);
        }
        match &block.terminator.kind {
            TerminatorKind::Call { func, .. } => self.note_call(func),
            TerminatorKind::Drop { place, .. } => self.note_drop(place),
            TerminatorKind::InlineAsm { .. } if !self.reach.gaps.iter().any(|g| g == "inline assembly") => {
                self.reach.gaps.push("inline assembly".to_string());
            }
            _ => {}
        }
    }

    fn note_call(&mut self, func: &Operand) {
        let tcx = self.tcx;
        let Ok(ty) = func.ty(self.locals) else { return };
        let ty = rustc_internal::internal(tcx, ty);
        let ty::FnDef(def_id, args) = ty.kind() else { return };
        // The opaque value of `config.rs` is not a call of the source.
        if crate::config::is_black_box(tcx, *def_id) {
            return;
        }
        let reach = &mut self.reach;
        if tcx.is_foreign_item(*def_id) {
            let text = format!("a call of the foreign function `{}`", tcx.def_path_str(*def_id));
            if !reach.gaps.contains(&text) {
                reach.gaps.push(text);
            }
        }
        let site = if def_id.is_local() { Site::Body } else { Site::ExternCall };
        let glue = crate::graph::glue::Glue { tcx, typing: self.typing };
        for inner in args.skip_binder().types() {
            note_types(tcx, inner, site, reach);
            // Generic code can drop a value of each type that it knows.
            note_drops(tcx, inner, &mut reach.gaps, &mut self.seen);
            glue.record(inner, &mut self.glue);
        }
    }

    fn note_drop(&mut self, place: &Place) {
        let Ok(ty) = place.ty(self.locals) else {
            self.reach.gaps.push("a drop of a value with no known type".to_string());
            return;
        };
        let ty = rustc_internal::internal(self.tcx, ty);
        note_drops(self.tcx, ty, &mut self.reach.gaps, &mut self.seen);
        crate::graph::glue::Glue {
            tcx: self.tcx,
            typing: self.typing,
        }
        .record(ty, &mut self.glue);
    }

    fn finish(mut self) -> Reach {
        self.reach.glue = self.glue.into_list();
        self.reach
    }
}

/// For a method of a trait impl: the types of the impl header and its trait (full def paths, no
/// item of the standard library). For a provided method of a trait: the trait.
pub(crate) fn impl_header(owner: rustc_public::DefId) -> Vec<String> {
    ty::tls::with(|tcx| {
        let def_id = rustc_internal::internal(tcx, owner);
        let Some(assoc) = tcx.opt_associated_item(def_id) else {
            return Vec::new();
        };
        let parent = tcx.parent(def_id);
        let mut found = BTreeSet::new();
        match assoc.container {
            ty::AssocContainer::Trait => {
                found.insert(real_path(tcx, parent));
            }
            ty::AssocContainer::TraitImpl(_) => {
                let trait_ref = tcx.impl_trait_ref(parent).instantiate_identity().skip_norm_wip();
                if !is_std(&crate_name(tcx, trait_ref.def_id)) {
                    found.insert(real_path(tcx, trait_ref.def_id));
                }
                for arg in trait_ref.args.types() {
                    for inner in arg.walk() {
                        let Some(inner) = inner.as_type() else { continue };
                        match inner.kind() {
                            ty::Adt(def, _) if !is_std(&crate_name(tcx, def.did())) => {
                                found.insert(real_path(tcx, def.did()));
                            }
                            // `impl Display for dyn LocalTrait`.
                            ty::Dynamic(predicates, ..) => {
                                if let Some(principal) = predicates.principal_def_id().filter(|p| !is_std(&crate_name(tcx, *p))) {
                                    found.insert(real_path(tcx, principal));
                                }
                            }
                            _ => {}
                        }
                    }
                }
            }
            ty::AssocContainer::InherentImpl => {}
        }
        found.into_iter().collect()
    })
}

/// [R128-6] The trait item that a method of a trait impl implements, by the name that a call of
/// the trait method has in a record (`k::Shape::area`, `core::fmt::Display::fmt`). A fact of the
/// compiler (`trait_item_of`); `None` for a method of an inherent impl or of a trait.
pub(crate) fn trait_item(owner: rustc_public::DefId) -> Option<String> {
    let item = ty::tls::with(|tcx| {
        let def_id = rustc_internal::internal(tcx, owner);
        tcx.trait_item_of(def_id)
            .filter(|_| tcx.trait_impl_of_assoc(def_id).is_some())
            .map(rustc_internal::stable)
    })?;
    Some(item.name())
}

/// The crate and the def path of a function of another crate.
pub(crate) fn origin(def_id: DefId) -> (String, String) {
    ty::tls::with(|tcx| (crate_name(tcx, def_id), real_path(tcx, def_id)))
}

/// The printed path of a function of another crate, as the call list prints it.
pub(crate) fn printed_path(def_id: DefId) -> String {
    ty::tls::with(|tcx| extern_crate_path(tcx, tcx.def_path_str(def_id)))
}
