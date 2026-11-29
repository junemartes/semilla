//! The names in the expanded code of an item.

use rustc_hir::def::{DefKind, Res};
use rustc_hir::intravisit::{self, Visitor as HirVisitor};
use rustc_hir::{ExprKind, PatKind, QPath, TyKind};
use rustc_middle::ty::{self, TyCtxt};
use rustc_span::Span;
use rustc_span::def_id::LocalDefId;
use rustc_span::hygiene::ExpnKind;
use rustc_span::symbol::{Ident, kw};

use super::{NameUse, is_workspace_crate};

struct Names<'tcx> {
    tcx: TyCtxt<'tcx>,
    /// The type check results of the body that the walk is in.
    typeck: Option<&'tcx ty::TypeckResults<'tcx>>,
    out: std::collections::BTreeMap<NameUse, usize>,
    /// The path of the type before the last segment of a path `Type::name`: its last
    /// segment is before `::`.
    tail: Option<*const ()>,
}
impl<'tcx> Names<'tcx> {
    /// The type check results that have the node. A signature of a nested item is not
    /// a part of the body around it: it has no result.
    fn results(&self, id: rustc_hir::HirId) -> Option<&'tcx ty::TypeckResults<'tcx>> {
        self.typeck.filter(|typeck| typeck.hir_owner == id.owner)
    }
    /// The outermost macro call and the line of a name. `None`: the name comes from a
    /// desugaring.
    fn origin(&self, span: Span) -> Option<(Option<String>, usize)> {
        let (mut span, mut mac, mut first) = (span, None, true);
        for _ in 0..64 {
            let ctxt = span.ctxt();
            if ctxt.is_root() {
                break;
            }
            let data = ctxt.outer_expn_data();
            match data.kind {
                ExpnKind::Desugaring(_) if first => return None,
                ExpnKind::Macro(_, name) => {
                    let name = name.to_string();
                    mac = Some(name.rsplit("::").next().unwrap_or(&name).to_string());
                }
                ExpnKind::Root | ExpnKind::Desugaring(_) => {}
                // A change of the compiler to the syntax tree, and a new kind.
                #[allow(unreachable_patterns)]
                ExpnKind::AstPass(_) => mac = Some("?".to_string()),
            }
            first = false;
            span = data.call_site;
        }
        // An expansion with more than 64 levels: the name has no known place.
        if !span.ctxt().is_root() {
            mac = Some("?".to_string());
        }
        let line = if span.is_dummy() {
            0
        } else {
            self.tcx.sess.source_map().lookup_char_pos(span.lo()).line
        };
        Some((mac, line))
    }
    fn add(&mut self, ident: Ident, member: bool, qual: Option<String>, prefix: bool) {
        self.add_rival(ident, member, qual, prefix, None);
    }
    fn add_rival(&mut self, ident: Ident, member: bool, qual: Option<String>, prefix: bool, rival: Option<String>) {
        let word = ident.name.to_string();
        // A position of a tuple (`pair.0`) is not a name.
        if word.is_empty() || word.starts_with(|c: char| c.is_ascii_digit()) || word == "_" {
            return;
        }
        let Some((mac, line)) = self.origin(ident.span) else { return };
        let word = word.strip_prefix("r#").unwrap_or(&word).to_string();
        *self
            .out
            .entry(NameUse {
                word,
                member,
                qual,
                prefix,
                mac,
                line,
                rival,
            })
            .or_default() += 1;
    }
    /// The qualifier that the segment gives to the next segment.
    fn qual_of(&self, segment: &rustc_hir::PathSegment<'tcx>) -> String {
        let name = segment.ident.name;
        if name == kw::PathRoot {
            return String::new();
        }
        let foreign = |krate| !is_workspace_crate(self.tcx, krate);
        if let Res::Def(DefKind::Mod, def_id) = segment.res {
            if name == kw::DollarCrate {
                return match def_id.krate {
                    rustc_span::def_id::LOCAL_CRATE => "crate".to_string(),
                    krate if foreign(krate) => "$".to_string(),
                    krate => self.tcx.crate_name(krate).to_string(),
                };
            }
            if !def_id.is_local() && foreign(def_id.krate) {
                return "$".to_string();
            }
        }
        match name {
            kw::DollarCrate | kw::Crate => "crate".to_string(),
            kw::SelfLower => "self".to_string(),
            kw::Super => "super".to_string(),
            _ => name.to_string(),
        }
    }
}
/// Two entries of a name: one line for each.
fn join(first: Option<String>, second: Option<String>) -> Option<String> {
    match (first, second) {
        (Some(first), Some(second)) => Some(format!("{first}\n{second}")),
        (first, second) => first.or(second),
    }
}
impl<'tcx> HirVisitor<'tcx> for Names<'tcx> {
    type NestedFilter = rustc_middle::hir::nested_filter::All;
    fn maybe_tcx(&mut self) -> TyCtxt<'tcx> {
        self.tcx
    }
    fn visit_nested_body(&mut self, id: rustc_hir::BodyId) {
        let old = self.typeck.replace(self.tcx.typeck_body(id));
        self.visit_body(self.tcx.hir_body(id));
        self.typeck = old;
    }
    fn visit_path(&mut self, path: &rustc_hir::Path<'tcx>, id: rustc_hir::HirId) {
        let tail = self.tail.take_if(|tail| std::ptr::eq(*tail, std::ptr::from_ref(path).cast::<()>()));
        let count = path.segments.len();
        for (index, segment) in path.segments.iter().enumerate() {
            if segment.ident.is_path_segment_keyword() {
                continue;
            }
            let qual = index.checked_sub(1).map(|before| self.qual_of(&path.segments[before]));
            // A full path to an item of a trait: the selection of the `impl` uses trait
            // facts (batch 5q, part C1).
            let uses = match (index + 1 == count && tail.is_none(), self.results(id), path.res) {
                (true, Some(typeck), rustc_hir::def::Res::Def(DefKind::AssocFn | DefKind::AssocConst, item)) => {
                    crate::rival::Finder { tcx: self.tcx, typeck }.uses(id, "path", item)
                }
                _ => None,
            };
            self.add_rival(segment.ident, index > 0, qual, index + 1 < count || tail.is_some(), uses);
        }
        intravisit::walk_path(self, path);
    }
    fn visit_qpath(&mut self, qpath: &'tcx QPath<'tcx>, id: rustc_hir::HirId, span: Span) {
        if let QPath::TypeRelative(qself, segment) = qpath {
            let qual = match qself.kind {
                TyKind::Path(QPath::Resolved(_, path)) => {
                    self.tail = Some(std::ptr::from_ref(path).cast::<()>());
                    path.segments.last().map_or_else(|| ">".to_string(), |last| self.qual_of(last))
                }
                TyKind::Path(QPath::TypeRelative(_, inner)) => inner.ident.name.to_string(),
                _ => ">".to_string(),
            };
            // A function or a constant of a type: the lookup of the compiler gives the
            // meaning. A path in a type has no such meaning.
            let rival = self.results(id).and_then(|typeck| match typeck.type_dependent_def(id) {
                Some((DefKind::AssocFn | DefKind::AssocConst, winner)) => {
                    let finder = crate::rival::Finder { tcx: self.tcx, typeck };
                    join(
                        join(finder.path_item(id, segment.ident.name, winner), finder.uses(id, "path", winner)),
                        finder.feature("path", winner),
                    )
                }
                _ => None,
            });
            self.add_rival(segment.ident, true, Some(qual), false, rival);
        }
        intravisit::walk_qpath(self, qpath, id);
        let _ = span;
        self.tail = None;
    }
    fn visit_expr(&mut self, expr: &'tcx rustc_hir::Expr<'tcx>) {
        match expr.kind {
            ExprKind::MethodCall(segment, receiver, ..) => {
                let rival = match self.results(expr.hir_id) {
                    Some(typeck) => {
                        let finder = crate::rival::Finder { tcx: self.tcx, typeck };
                        let winner = typeck.type_dependent_def_id(expr.hir_id);
                        let uses = winner.and_then(|winner| finder.uses(expr.hir_id, "call", winner));
                        let feature = winner.and_then(|winner| finder.feature("call", winner));
                        join(join(finder.method(expr, segment.ident.name, receiver), uses), feature)
                    }
                    None => Some("open|the call has no type check result".to_string()),
                };
                self.add_rival(segment.ident, true, None, false, rival);
            }
            ExprKind::Field(_, ident) => self.add(ident, true, None, false),
            ExprKind::Struct(_, fields, _) => {
                for field in fields {
                    self.add(field.ident, false, Some(".".to_string()), false);
                }
            }
            _ => {}
        }
        intravisit::walk_expr(self, expr);
    }
    fn visit_pat(&mut self, pat: &'tcx rustc_hir::Pat<'tcx>) {
        match pat.kind {
            // An inactive constant with this name makes the binding a constant pattern.
            PatKind::Binding(_, _, ident, _) => self.add(ident, false, None, false),
            PatKind::Struct(_, fields, _) => {
                for field in fields {
                    self.add(field.ident, false, Some(".".to_string()), false);
                }
            }
            _ => {}
        }
        intravisit::walk_pat(self, pat);
    }
    fn visit_assoc_item_constraint(&mut self, constraint: &'tcx rustc_hir::AssocItemConstraint<'tcx>) {
        self.add(constraint.ident, true, Some(">".to_string()), false);
        intravisit::walk_assoc_item_constraint(self, constraint);
    }
}

/// The names in the expanded code of the item `def` (batch 5p): its signature, its body, each
/// closure, each constant block, and each item in the body. The source text of a body does not
/// have the names that a macro puts into it, so the name rule of the verifier reads this list.
/// Each entry has a count.
///
/// A name of a desugaring of the compiler (`for`, `?`, `format_args!` after the expansion) is
/// not in the list: the compiler makes that code after the name resolution, from language
/// items. No item of the workspace can change its meaning.
///
/// A closure and a constant block have no list of their own: the list of the item has them.
pub(crate) fn names(tcx: TyCtxt<'_>, def: LocalDefId) -> Vec<(NameUse, usize)> {
    if tcx.typeck_root_def_id(def.to_def_id()) != def.to_def_id() {
        return Vec::new();
    }
    let typeck = tcx.hir_maybe_body_owned_by(def).map(|_| tcx.typeck(def));
    let mut names = Names {
        tcx,
        typeck,
        out: std::collections::BTreeMap::default(),
        tail: None,
    };
    let node = tcx.hir_node_by_def_id(def);
    if let Some(decl) = node.fn_decl() {
        names.visit_fn_decl(decl);
    }
    if let Some(generics) = node.generics() {
        names.visit_generics(generics);
    }
    if let Some(ty) = node.ty() {
        names.visit_ty_unambig(ty);
    }
    if let Some(body) = tcx.hir_maybe_body_owned_by(def) {
        names.visit_body(body);
    }
    names.out.into_iter().collect()
}
