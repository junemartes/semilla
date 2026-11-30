//! The fit of a pattern on the nodes of rust-analyzer. A hole binds one node. A path of the
//! pattern fits a path of the code when the two resolve to one definition in the scope of the
//! code. A local of the pattern binds one name of the code that the code binds.

use std::collections::BTreeMap;

use ra_ap_hir::{PathResolution, Semantics};
use ra_ap_ide_db::RootDatabase;
use ra_ap_syntax::{AstNode, NodeOrToken, SyntaxElement, SyntaxKind, SyntaxNode, ast, ast::HasGenericArgs, ast::make};

use crate::pattern::Pattern;

/// The values of a fit: the text of the node that each hole binds, and the name of the code
/// that each local binds.
#[derive(Clone, Default, Debug, PartialEq)]
pub(crate) struct Binds {
    pub(crate) holes: BTreeMap<String, String>,
    pub(crate) locals: BTreeMap<String, String>,
    /// The count of the paths of the pattern that resolve in no scope, so they fit by text.
    pub(crate) by_text: usize,
}

/// The text of a node with no trivia: its tokens, joined by one space.
pub(crate) fn tokens_text(node: &SyntaxNode) -> String {
    node.descendants_with_tokens()
        .filter_map(NodeOrToken::into_token)
        .filter(|token| !token.kind().is_trivia())
        .map(|token| token.text().to_string())
        .collect::<Vec<_>>()
        .join(" ")
}

/// The children of a node with no trivia.
fn children(node: &SyntaxNode) -> Vec<SyntaxElement> {
    node.children_with_tokens().filter(|element| !element.kind().is_trivia()).collect()
}

/// One fit: the pattern of one side, the semantics of the version, and the name of its crate.
pub(crate) struct Fitter<'a, 'db> {
    pub(crate) sema: &'a Semantics<'db, RootDatabase>,
    pub(crate) pattern: &'a Pattern,
    pub(crate) crate_name: String,
}

impl<'db> Fitter<'_, 'db> {
    /// The binds when the pattern fits the code node, or a run of statements that starts at
    /// it (for a pattern with a block body).
    pub(crate) fn at(&self, code: &SyntaxNode) -> Option<Binds> {
        let mut binds = Binds::default();
        self.node(&self.pattern.body, code, &mut binds).then_some(binds)
    }

    /// A pattern with a block body fits a run of the statements of a statement list of the
    /// code. Each window of the list is a candidate; the tail of the pattern also fits the
    /// expression of a last expression statement (the last `;` of the run).
    pub(crate) fn runs(&self, list: &ast::StmtList) -> Vec<(Vec<SyntaxNode>, Binds)> {
        let Some(block) = ast::BlockExpr::cast(self.pattern.body.clone()) else {
            return Vec::new();
        };
        let Some(own) = block.stmt_list() else {
            return Vec::new();
        };
        let pattern: Vec<SyntaxNode> = own.statements().map(|s| s.syntax().clone()).chain(own.tail_expr().map(|e| e.syntax().clone())).collect();
        let code: Vec<SyntaxNode> = list.statements().map(|s| s.syntax().clone()).chain(list.tail_expr().map(|e| e.syntax().clone())).collect();
        (0..code.len())
            .filter(|first| first + pattern.len() <= code.len())
            .filter_map(|first| {
                let run = &code[first..first + pattern.len()];
                let mut binds = Binds::default();
                pattern
                    .iter()
                    .zip(run)
                    .all(|(pat, node)| self.node(pat, node, &mut binds) || self.tail(pat, node, &mut binds))
                    .then(|| (run.to_vec(), binds))
            })
            .filter(|(run, _)| run.len() > 1)
            .collect()
    }

    /// The tail expression of a pattern fits the expression of an expression statement.
    fn tail(&self, pat: &SyntaxNode, code: &SyntaxNode, binds: &mut Binds) -> bool {
        ast::Expr::can_cast(pat.kind())
            && ast::ExprStmt::cast(code.clone()).and_then(|stmt| stmt.expr()).is_some_and(|expr| self.node(pat, expr.syntax(), binds))
    }

    /// The name of a hole when the pattern node is a path of one segment that names a hole.
    fn hole(&self, pat: &SyntaxNode) -> Option<String> {
        let path = match pat.kind() {
            SyntaxKind::PATH_EXPR => ast::PathExpr::cast(pat.clone())?.path()?,
            SyntaxKind::PATH_TYPE => ast::PathType::cast(pat.clone())?.path()?,
            _ => return None,
        };
        let name = single(&path)?;
        self.pattern.holes.contains(&name).then_some(name)
    }

    fn node(&self, pat: &SyntaxNode, code: &SyntaxNode, binds: &mut Binds) -> bool {
        if let Some(name) = self.hole(pat) {
            return Self::bind(&mut binds.holes, name, tokens_text(code), ast::Expr::can_cast(code.kind()) || ast::Type::can_cast(code.kind()));
        }
        if pat.kind() != code.kind() {
            return false;
        }
        match pat.kind() {
            SyntaxKind::PATH => self.path(pat, code, binds),
            SyntaxKind::IDENT_PAT => self.ident_pat(pat, code, binds),
            _ => {
                let (own, other) = (children(pat), children(code));
                own.len() == other.len() && own.iter().zip(&other).all(|pair| self.element(pair, binds))
            }
        }
    }

    fn element(&self, pair: (&SyntaxElement, &SyntaxElement), binds: &mut Binds) -> bool {
        match pair {
            (NodeOrToken::Node(pat), NodeOrToken::Node(code)) => self.node(pat, code, binds),
            (NodeOrToken::Token(pat), NodeOrToken::Token(code)) => pat.kind() == code.kind() && pat.text() == code.text(),
            _ => false,
        }
    }

    /// A value of a hole or a local: the first fit binds it, each next fit must be equal.
    fn bind(map: &mut BTreeMap<String, String>, name: String, value: String, allowed: bool) -> bool {
        allowed && map.entry(name).or_insert_with(|| value.clone()) == &value
    }

    /// A binding name of the pattern. When the code binds a new name there, it is a local of
    /// the closure; when the code names a constant or a unit variant there, the two names must
    /// resolve to one definition.
    fn ident_pat(&self, pat: &SyntaxNode, code: &SyntaxNode, binds: &mut Binds) -> bool {
        let (Some(own), Some(other)) = (ast::IdentPat::cast(pat.clone()), ast::IdentPat::cast(code.clone())) else {
            return false;
        };
        let name = |pat: &ast::IdentPat| ra_ap_syntax::ast::HasName::name(pat).map(|n| n.text().to_string());
        let (Some(own_name), Some(code_name)) = (name(&own), name(&other)) else {
            return false;
        };
        let shape = (own.mut_token().is_some(), own.ref_token().is_some()) == (other.mut_token().is_some(), other.ref_token().is_some());
        match self.sema.resolve_bind_pat_to_const(&other) {
            Some(def) => self.speculative(code, &own_name).is_some_and(|found| found == PathResolution::Def(def)),
            None => shape && self.local(binds, own_name, code_name),
        }
    }

    /// A local binds one name, and no two locals bind one name.
    fn local(&self, binds: &mut Binds, own: String, code: String) -> bool {
        let taken = binds.locals.iter().any(|(other, value)| *other != own && *value == code);
        !taken && self.pattern.locals.contains(&own) && Self::bind(&mut binds.locals, own, code, true)
    }

    /// A path of the pattern in the scope of the code: `before::CRATE::` and `after::CRATE::`
    /// become `crate::` when CRATE is the crate of the code.
    fn speculative(&self, code: &SyntaxNode, text: &str) -> Option<PathResolution<'db>> {
        let text = text.strip_prefix("before::").or_else(|| text.strip_prefix("after::")).unwrap_or(text);
        let own = format!("{}::", self.crate_name);
        let text = text.strip_prefix(&own).map_or_else(|| text.to_string(), |rest| format!("crate::{rest}"));
        self.sema.scope(code)?.speculative_resolve(&make::path_from_text(&text))
    }

    /// A path fits by its definition. A one-segment path that names a local of the pattern
    /// fits the local of the code that it binds. A path of the pattern that resolves in no
    /// scope fits by its tokens (counted in `by_text`).
    fn path(&self, pat: &SyntaxNode, code: &SyntaxNode, binds: &mut Binds) -> bool {
        let (Some(own), Some(other)) = (ast::Path::cast(pat.clone()), ast::Path::cast(code.clone())) else {
            return false;
        };
        if let Some(name) = single(&own).filter(|name| self.pattern.locals.contains(name)) {
            let resolved = self.sema.resolve_path(&other);
            return matches!(resolved, Some(PathResolution::Local(_))) && single(&other).is_some_and(|code_name| self.local(binds, name, code_name));
        }
        let text = tokens_text(pat).replace(' ', "");
        match (self.speculative(code, &text), self.sema.resolve_path(&other)) {
            (Some(left), Some(right)) => left == right && self.generic_args(&own, &other, binds),
            (Some(_), None) => false,
            (None, _) => {
                binds.by_text += 1;
                tokens_text(pat) == tokens_text(code)
            }
        }
    }

    /// The generic arguments of the last segment of two paths fit node by node.
    fn generic_args(&self, own: &ast::Path, other: &ast::Path, binds: &mut Binds) -> bool {
        let args = |path: &ast::Path| path.segment().and_then(|segment| segment.generic_arg_list()).map(|list| list.syntax().clone());
        match (args(own), args(other)) {
            (Some(left), Some(right)) => self.node(&left, &right, binds),
            (None, None) => true,
            _ => false,
        }
    }
}

/// The name of a path of one segment with no generic arguments.
fn single(path: &ast::Path) -> Option<String> {
    (path.qualifier().is_none() && path.segment()?.generic_arg_list().is_none()).then_some(())?;
    Some(path.segment()?.name_ref()?.text().to_string())
}
