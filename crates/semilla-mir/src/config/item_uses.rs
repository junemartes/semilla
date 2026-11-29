//! The items and the types that the code of an item uses.

use rustc_hir::def::{DefKind, Res};
use rustc_hir::intravisit::{self, Visitor as HirVisitor};
use rustc_hir::{ExprKind, PatKind};
use rustc_middle::ty::{self, Ty, TyCtxt};
use rustc_span::def_id::{DefId, LocalDefId};

use super::{cfg_selects, is_workspace_crate};

struct Uses<'tcx> {
    tcx: TyCtxt<'tcx>,
    typeck: &'tcx ty::TypeckResults<'tcx>,
    out: std::collections::BTreeSet<String>,
}
impl<'tcx> Uses<'tcx> {
    fn def(&mut self, def_id: DefId) {
        if cfg_selects(self.tcx, def_id) {
            self.out.insert(format!("cfg {}", crate::reach::real_path(self.tcx, def_id)));
        }
        // A member of an `impl`: the body uses the self type of the `impl`, also if the
        // text names the type by an alias.
        if matches!(self.tcx.def_kind(def_id), DefKind::AssocFn | DefKind::AssocConst | DefKind::AssocTy)
            && let Some(parent) = self
                .tcx
                .opt_parent(def_id)
                .filter(|parent| matches!(self.tcx.def_kind(*parent), DefKind::Impl { .. }))
        {
            let ty = self.tcx.type_of(parent).instantiate_identity().skip_norm_wip();
            self.ty(ty);
        }
    }
    fn adt(&mut self, def_id: DefId, touch: bool) {
        let path = crate::reach::real_path(self.tcx, def_id);
        if crate::reach::is_std(self.tcx.crate_name(def_id.krate).as_str()) {
            self.out.insert(format!("std {path}"));
            return;
        }
        self.def(def_id);
        if !def_id.is_local() && !is_workspace_crate(self.tcx, def_id.krate) {
            self.out.insert(format!("foreign {path}"));
        } else {
            self.out.insert(if touch { format!("touch {path}") } else { path });
        }
    }
    fn ty(&mut self, ty: Ty<'tcx>) {
        for arg in ty.walk() {
            if let Some(ty::Adt(adt, _)) = arg.as_type().map(rustc_middle::ty::Ty::kind) {
                self.adt(adt.did(), false);
            }
        }
    }
    /// The code reads a part of a value of the type `ty`.
    fn touch(&mut self, ty: Ty<'tcx>) {
        if let ty::Adt(adt, _) = ty.peel_refs().kind() {
            self.adt(adt.did(), true);
        }
    }
    fn res(&mut self, res: Res) {
        match res {
            Res::Def(kind, def_id) => {
                self.def(def_id);
                let owner = match kind {
                    DefKind::Struct | DefKind::Enum | DefKind::Union => Some(def_id),
                    DefKind::Variant => self.tcx.opt_parent(def_id),
                    DefKind::Ctor(..) => self.tcx.opt_parent(def_id).map(|parent| {
                        if self.tcx.def_kind(parent) == DefKind::Variant {
                            self.tcx.parent(parent)
                        } else {
                            parent
                        }
                    }),
                    _ => None,
                };
                if let Some(owner) = owner {
                    self.adt(owner, false);
                }
            }
            Res::SelfTyAlias { alias_to, .. } | Res::SelfCtor(alias_to) => {
                let ty = self.tcx.type_of(alias_to).instantiate_identity().skip_norm_wip();
                self.ty(ty);
            }
            _ => {}
        }
    }
}
impl<'tcx> HirVisitor<'tcx> for Uses<'tcx> {
    fn visit_nested_body(&mut self, id: rustc_hir::BodyId) {
        let old = std::mem::replace(&mut self.typeck, self.tcx.typeck_body(id));
        self.visit_body(self.tcx.hir_body(id));
        self.typeck = old;
    }
    fn visit_path(&mut self, path: &rustc_hir::Path<'tcx>, _id: rustc_hir::HirId) {
        self.res(path.res);
        intravisit::walk_path(self, path);
    }
    fn visit_expr(&mut self, expr: &'tcx rustc_hir::Expr<'tcx>) {
        for ty in [self.typeck.expr_ty_opt(expr), self.typeck.expr_ty_adjusted_opt(expr)]
            .into_iter()
            .flatten()
        {
            self.ty(ty);
        }
        // Each step of an adjustment: the method lookup tries the methods of each of these
        // types.
        for adjustment in self.typeck.expr_adjustments(expr) {
            self.ty(adjustment.target);
        }
        if let Some(args) = self.typeck.node_args_opt(expr.hir_id) {
            for ty in args.types() {
                self.ty(ty);
            }
        }
        // A method call, an operator of a trait, an index.
        if let Some(def_id) = self.typeck.type_dependent_def_id(expr.hir_id) {
            self.def(def_id);
        }
        match expr.kind {
            ExprKind::Path(ref qpath) => {
                let res = self.typeck.qpath_res(qpath, expr.hir_id);
                self.res(res);
            }
            ExprKind::Struct(qpath, _, tail) => {
                let res = self.typeck.qpath_res(qpath, expr.hir_id);
                self.res(res);
                // A base (`..base`) or a default copies fields that the text does not name.
                if !matches!(tail, rustc_hir::StructTailExpr::None)
                    && let Some(ty) = self.typeck.expr_ty_opt(expr)
                {
                    self.touch(ty);
                }
            }
            // A field of a struct: the name selects the field in each configuration. A field
            // of a union reads the layout.
            ExprKind::Field(base, _) => {
                if let Some(ty) = self
                    .typeck
                    .expr_ty_adjusted_opt(base)
                    .filter(|ty| !matches!(ty.peel_refs().kind(), ty::Adt(adt, _) if adt.is_struct()))
                {
                    self.touch(ty);
                }
            }
            ExprKind::Cast(source, _) => {
                if let Some(ty) = self.typeck.expr_ty_opt(source) {
                    self.touch(ty);
                }
            }
            ExprKind::OffsetOf(..) => {
                if let Some(args) = self.typeck.node_args_opt(expr.hir_id) {
                    for ty in args.types() {
                        self.touch(ty);
                    }
                }
                self.out.insert("?".to_string());
            }
            _ => {}
        }
        intravisit::walk_expr(self, expr);
    }
    fn visit_pat(&mut self, pat: &'tcx rustc_hir::Pat<'tcx>) {
        let ty = self.typeck.node_type_opt(pat.hir_id);
        if let Some(ty) = ty {
            self.ty(ty);
        }
        match pat.kind {
            PatKind::Wild | PatKind::Binding(..) | PatKind::Or(..) | PatKind::Tuple(..) | PatKind::Ref(..) => {}
            PatKind::Struct(ref qpath, ..) | PatKind::TupleStruct(ref qpath, ..) => {
                let res = self.typeck.qpath_res(qpath, pat.hir_id);
                self.res(res);
                // A pattern of an enum reads the discriminant. A pattern of a struct only
                // names fields.
                if let Some(ty) = ty.filter(|ty| !matches!(ty.peel_refs().kind(), ty::Adt(adt, _) if adt.is_struct())) {
                    self.touch(ty);
                }
            }
            // A constant, a range, a slice, and each other kind.
            _ => {
                if let Some(ty) = ty {
                    self.touch(ty);
                }
            }
        }
        intravisit::walk_pat(self, pat);
    }
}

/// The items and the types that the code of the item `def` uses, by the name resolution and
/// the type check of the compiler (batch 5o). The entries:
///
/// - `cfg PATH`: an item of the local crate that a `#[cfg]` attribute selects. The body names
///   it, calls it (a method call and an operator too), or has a value of this type.
/// - `PATH`: a type of the workspace in the type of an expression or a pattern.
/// - `touch PATH`: the code reads a part of a value of this type: a pattern, a field, a cast.
/// - `std PATH`: a type of the standard library (no layout use; for the method name rule).
/// - `foreign PATH`: a type of a crate outside the workspace.
///
/// The walk includes each closure and each constant block of the item.
pub(crate) fn uses(tcx: TyCtxt<'_>, def: LocalDefId) -> Vec<String> {
    // A constructor has a MIR body and no HIR body: `reach::adts` reports its types.
    if tcx.hir_maybe_body_owned_by(def).is_none() {
        return Vec::new();
    }
    let mut uses = Uses {
        tcx,
        typeck: tcx.typeck(def),
        out: crate::BTreeSet::default(),
    };
    let node = tcx.hir_node_by_def_id(def);
    if let Some(decl) = node.fn_decl() {
        uses.visit_fn_decl(decl);
    }
    if let Some(ty) = node.ty() {
        uses.visit_ty_unambig(ty);
    }
    if let Some(body) = tcx.hir_maybe_body_owned_by(def) {
        uses.visit_body(body);
    }
    uses.out.into_iter().collect()
}
