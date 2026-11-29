//! The roles of the arms of the desugared `match`es of a body, from its HIR.

use std::collections::HashMap;

use rustc_span::Span;

use super::{Hir, snippet};

/// The role of each arm of each desugared `match` of a body, by the expansion of the `match`
/// and the name of the variant of the arm pattern: `exit` for an arm whose body is `return`,
/// `done` for an arm whose body is `break`, empty for each other arm. Also the text of each
/// `let` condition.
pub(super) fn arm_roles(tcx: rustc_middle::ty::TyCtxt<'_>, local: rustc_span::def_id::LocalDefId) -> Hir {
    let Some(body) = tcx.hir_maybe_body_owned_by(local) else {
        return Hir::default();
    };
    if !tcx.has_typeck_results(local) {
        return Hir::default();
    }
    let mut arms = Arms {
        tcx,
        typeck: tcx.typeck(local),
        out: HashMap::new(),
        lets: HashMap::new(),
        parts: HashMap::new(),
    };
    rustc_hir::intravisit::Visitor::visit_body(&mut arms, body);
    // The role of an arm has the key of the group of its construct.
    let roles = arms
        .out
        .into_iter()
        .map(|((expn, name), role)| ((arms.parts.get(&expn).copied().unwrap_or(expn), name), role))
        .collect();
    Hir {
        roles,
        lets: arms.lets,
        parts: arms.parts,
    }
}

/// The walk of the HIR of one body for the arm roles, the `let` texts, and the parts.
struct Arms<'tcx> {
    tcx: rustc_middle::ty::TyCtxt<'tcx>,
    typeck: &'tcx rustc_middle::ty::TypeckResults<'tcx>,
    out: HashMap<(rustc_span::ExpnId, String), &'static str>,
    lets: HashMap<Span, String>,
    parts: HashMap<rustc_span::ExpnId, rustc_span::ExpnId>,
}
/// R76.2-2: the expansions of the parts of one desugared construct. The walk goes through
/// each node with a span of the desugaring kind of the construct, and stops at each other
/// node: the code of the user (the operand of an `.await`, the body of a `for`), so that a
/// construct in that code is a construct of its own.
struct Parts {
    kind: rustc_span::DesugaringKind,
    found: Vec<rustc_span::ExpnId>,
}
impl Parts {
    fn take(&mut self, span: Span) -> bool {
        if span.desugaring_kind() != Some(self.kind) {
            return false;
        }
        let expn = span.ctxt().outer_expn();
        if !self.found.contains(&expn) {
            self.found.push(expn);
        }
        true
    }
}
impl<'tcx> rustc_hir::intravisit::Visitor<'tcx> for Parts {
    fn visit_expr(&mut self, expr: &'tcx rustc_hir::Expr<'tcx>) {
        if self.take(expr.span) {
            rustc_hir::intravisit::walk_expr(self, expr);
        }
    }
    fn visit_pat(&mut self, pat: &'tcx rustc_hir::Pat<'tcx>) {
        if self.take(pat.span) {
            rustc_hir::intravisit::walk_pat(self, pat);
        }
    }
    fn visit_stmt(&mut self, statement: &'tcx rustc_hir::Stmt<'tcx>) {
        if self.take(statement.span) {
            rustc_hir::intravisit::walk_stmt(self, statement);
        }
    }
    fn visit_block(&mut self, block: &'tcx rustc_hir::Block<'tcx>) {
        if self.take(block.span) {
            rustc_hir::intravisit::walk_block(self, block);
        }
    }
    fn visit_local(&mut self, local: &'tcx rustc_hir::LetStmt<'tcx>) {
        if self.take(local.span) {
            rustc_hir::intravisit::walk_local(self, local);
        }
    }
    fn visit_arm(&mut self, arm: &'tcx rustc_hir::Arm<'tcx>) {
        if self.take(arm.span) {
            rustc_hir::intravisit::walk_arm(self, arm);
        }
    }
}
impl Arms<'_> {
    fn variant(&self, pat: &rustc_hir::Pat<'_>) -> Option<String> {
        use rustc_hir::def::{DefKind, Res};
        let qpath = match &pat.kind {
            rustc_hir::PatKind::TupleStruct(qpath, ..) | rustc_hir::PatKind::Struct(qpath, ..) => qpath,
            rustc_hir::PatKind::Expr(expr) => match &expr.kind {
                rustc_hir::PatExprKind::Path(qpath) => qpath,
                rustc_hir::PatExprKind::Lit { .. } => return None,
            },
            rustc_hir::PatKind::Binding(_, _, _, Some(inner)) => return self.variant(inner),
            _ => return None,
        };
        let hir_id = match &pat.kind {
            rustc_hir::PatKind::Expr(expr) => expr.hir_id,
            _ => pat.hir_id,
        };
        match self.typeck.qpath_res(qpath, hir_id) {
            Res::Def(DefKind::Variant, def) => Some(self.tcx.item_name(def).to_string()),
            Res::Def(DefKind::Ctor(..), def) => Some(self.tcx.item_name(self.tcx.parent(def)).to_string()),
            _ => None,
        }
    }
}
impl<'tcx> rustc_hir::intravisit::Visitor<'tcx> for Arms<'tcx> {
    fn visit_expr(&mut self, expr: &'tcx rustc_hir::Expr<'tcx>) {
        // The key of a desugared `match` is the expansion of its scrutinee: the `match` of a
        // `?` has the span of the source expression.
        if let rustc_hir::ExprKind::Match(scrutinee, arms, source) = &expr.kind
            && *source != rustc_hir::MatchSource::Normal
            && let Some(kind) = scrutinee.span.desugaring_kind()
        {
            let expansion = scrutinee.span.ctxt().outer_expn();
            // R76.2-2: the first desugared `match` of a construct names its parts: each
            // expansion of the desugaring kind below it, to the code of the user.
            if !self.parts.contains_key(&expansion) {
                let mut parts = Parts { kind, found: Vec::new() };
                rustc_hir::intravisit::walk_expr(&mut parts, expr);
                for part in parts.found {
                    self.parts.entry(part).or_insert(expansion);
                }
            }
            for arm in *arms {
                let role = match &arm.body.kind {
                    rustc_hir::ExprKind::Ret(_) => "exit",
                    rustc_hir::ExprKind::Break(..) => "done",
                    _ => "",
                };
                if let Some(name) = self.variant(arm.pat) {
                    self.out.insert((expansion, name), role);
                }
            }
        }
        // The condition of an `if let` or a `while let`: the switch has the span of the
        // pattern, and the text is the full `let`.
        if let rustc_hir::ExprKind::Let(found) = &expr.kind {
            self.lets.insert(found.pat.span, snippet(self.tcx, found.span));
        }
        rustc_hir::intravisit::walk_expr(self, expr);
    }

    fn visit_local(&mut self, statement: &'tcx rustc_hir::LetStmt<'tcx>) {
        if statement.els.is_some()
            && let Some(init) = statement.init
        {
            self.lets
                .insert(statement.pat.span, format!("let {}", snippet(self.tcx, statement.pat.span.to(init.span))));
        }
        rustc_hir::intravisit::walk_local(self, statement);
    }
}
