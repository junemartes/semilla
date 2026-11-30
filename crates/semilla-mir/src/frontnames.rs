//! [R112.2-8] The names of the source in the front end record (design 112.2).
//!
//! At the end of the expansion the resolver has the definition of each path of the source: each
//! segment of a path, each name that a pattern binds, and each name of a local. This part of the
//! front end record gives them in the form of the name record (R70.1-1: `f`, `d`, `p`), so the
//! fit of a pair of code (R116-3) has the meaning of each name of the code before the type
//! check ends. The target of a name in `p` is the index of its definition in `d`, `-1` for a
//! local binding, or `-2` for a name whose meaning only the type check gives: a method name, a
//! field name, and the segments of a path that the resolver leaves to the type check (`T::new`,
//! `<T>::m`). A reader waits for the name record for a name with `-2`. A `use` line has no name
//! here: the resolver keeps its answer for each namespace in the data of its item.

use std::collections::HashMap;

use rustc_ast::NodeId;
use rustc_ast::visit::{self, Visitor};
use rustc_hir::def::{DefKind, Res};
use rustc_middle::middle::resolve::{PartialRes, ResolverAstLowering};
use rustc_middle::ty::TyCtxt;
use rustc_span::Span;
use rustc_span::def_id::DefId;

/// The target of a name whose meaning only the type check gives.
const TYPE_CHECK: i64 = -2;

/// The walk of the syntax tree after the expansion that gives the names of the source.
pub(crate) struct Paths<'a, 'tcx> {
    tcx: TyCtxt<'tcx>,
    resolver: &'a ResolverAstLowering<'tcx>,
    names: crate::names::Names,
    index: std::collections::HashMap<DefId, usize>,
    /// [R119-9] For the names of the expanded code: the target of each name by its span, also
    /// for a name that a macro makes. `None`: the names of the source only.
    spans: Option<HashMap<Span, i64>>,
}

impl Paths<'_, '_> {
    /// The names of the source of the crate, from the resolver and the syntax tree after the
    /// expansion: no query of the type check runs.
    pub(crate) fn of(tcx: TyCtxt<'_>) -> crate::names::Names {
        let (resolver, krate) = tcx.resolver_for_lowering();
        let (resolver, krate) = (resolver.borrow(), krate.borrow());
        Paths::collect(tcx, &resolver, &krate)
    }
}

impl<'a, 'tcx> Paths<'a, 'tcx> {
    /// The names of the source of the crate, in the form of the name record.
    fn collect(tcx: TyCtxt<'tcx>, resolver: &'a ResolverAstLowering<'tcx>, krate: &rustc_ast::Crate) -> crate::names::Names {
        let mut walk = Paths {
            tcx,
            resolver,
            names: crate::names::Names::default(),
            index: std::collections::HashMap::new(),
            spans: None,
        };
        visit::walk_crate(&mut walk, krate);
        walk.names.p.sort_unstable();
        walk.names.p.dedup();
        walk.names
    }

    /// [R119-9] The names of the expanded code of the items `items`: the target of each name by
    /// its span (a copy of the source or a name that a macro makes), and the definitions in `d`.
    /// The resolver gives each target, as for the names of the source.
    pub(crate) fn expanded(
        tcx: TyCtxt<'tcx>,
        resolver: &'a ResolverAstLowering<'tcx>,
        items: &[&rustc_ast::Item],
    ) -> (crate::names::Names, HashMap<Span, i64>) {
        let mut walk = Paths {
            tcx,
            resolver,
            names: crate::names::Names::default(),
            index: std::collections::HashMap::new(),
            spans: Some(HashMap::new()),
        };
        for item in items {
            walk.visit_item(item);
        }
        (walk.names, walk.spans.unwrap_or_default())
    }

    /// The index of a definition in `d`: its def path (with the disambiguators of the compiler,
    /// as the items of the front end record), its name, its kind, and its place.
    fn def(&mut self, def: DefId) -> usize {
        if let Some(found) = self.index.get(&def) {
            return *found;
        }
        let tcx = self.tcx;
        let place = def
            .as_local()
            .map(|local| tcx.source_span(local))
            .filter(|span| !span.from_expansion())
            .and_then(|span| crate::spans::range(tcx, span, &mut self.names.f))
            .map(|(file, start, end)| [file, start, end]);
        self.names.d.push(crate::names::Def {
            p: format!("{}{}", tcx.crate_name(def.krate), tcx.def_path(def).to_string_no_crate_verbose()),
            n: tcx.opt_item_name(def).map_or_default(|name| name.to_string()),
            k: tcx.def_kind(def).descr(def).to_string(),
            s: place,
            ..crate::names::Def::default()
        });
        let at = self.names.d.len() - 1;
        self.index.insert(def, at);
        at
    }

    /// Adds one name of the source with its target. A name that a macro makes has no place of
    /// its own in the source of the call: only the names of the expanded code keep it, by its
    /// span.
    fn name(&mut self, span: Span, target: i64) {
        if let Some(spans) = self.spans.as_mut() {
            spans.insert(span, target);
            return;
        }
        if span.from_expansion() {
            return;
        }
        if let Some((file, start, end)) = crate::spans::range(self.tcx, span, &mut self.names.f) {
            self.names.p.push([file, start, end, target]);
        }
    }

    /// The target of a resolution, as the name record writes it: a constructor names its struct
    /// or its variant; a kind that the name record does not list gives no name.
    fn target(&mut self, res: Res<NodeId>) -> Option<i64> {
        match res {
            Res::Local(_) => Some(-1),
            Res::Def(DefKind::Ctor(..), def) => {
                let parent = self.tcx.opt_parent(def).unwrap_or(def);
                Some(crate::cast::count_i64(self.def(parent)))
            }
            Res::Def(kind, def) if crate::names::wanted(kind) => Some(crate::cast::count_i64(self.def(def))),
            _ => None,
        }
    }

    /// The last segments of a path that the resolver leaves to the type check.
    fn type_relative(&mut self, id: NodeId, path: &rustc_ast::Path) {
        let count = self.resolver.partial_res_map.get(&id).map_or(0, PartialRes::unresolved_segments);
        let start = path.segments.len().saturating_sub(count);
        let spans: Vec<Span> = path
            .segments
            .get(start..)
            .unwrap_or_default()
            .iter()
            .map(|segment| segment.ident.span)
            .collect();
        for span in spans {
            self.name(span, TYPE_CHECK);
        }
    }

    /// The full resolution of a node, when the resolver gives one.
    fn resolved(&self, id: NodeId) -> Option<Res<NodeId>> {
        self.resolver.partial_res_map.get(&id).and_then(PartialRes::full_res)
    }
}

impl<'ast> Visitor<'ast> for Paths<'_, '_> {
    fn visit_path_segment(&mut self, segment: &'ast rustc_ast::PathSegment) {
        if let Some(target) = self.resolved(segment.id).and_then(|res| self.target(res)) {
            self.name(segment.ident.span, target);
        }
        visit::walk_path_segment(self, segment);
    }

    fn visit_pat(&mut self, pat: &'ast rustc_ast::Pat) {
        use rustc_ast::PatKind;
        match &pat.kind {
            PatKind::Ident(_, ident, _) => {
                if let Some(target) = self.resolved(pat.id).and_then(|res| self.target(res)) {
                    self.name(ident.span, target);
                }
            }
            PatKind::Path(_, path) | PatKind::TupleStruct(_, path, _) | PatKind::Struct(_, path, ..) => self.type_relative(pat.id, path),
            _ => {}
        }
        visit::walk_pat(self, pat);
    }

    fn visit_expr(&mut self, expr: &'ast rustc_ast::Expr) {
        use rustc_ast::ExprKind;
        match &expr.kind {
            ExprKind::Path(_, path) => self.type_relative(expr.id, path),
            ExprKind::Struct(value) => self.type_relative(expr.id, &value.path),
            ExprKind::MethodCall(call) => self.name(call.seg.ident.span, TYPE_CHECK),
            ExprKind::Field(_, ident) => self.name(ident.span, TYPE_CHECK),
            _ => {}
        }
        visit::walk_expr(self, expr);
    }

    fn visit_ty(&mut self, ty: &'ast rustc_ast::Ty) {
        if let rustc_ast::TyKind::Path(_, path) = &ty.kind {
            self.type_relative(ty.id, path);
        }
        visit::walk_ty(self, ty);
    }

    fn visit_use_tree(&mut self, _tree: &'ast rustc_ast::UseTree) {}
}
