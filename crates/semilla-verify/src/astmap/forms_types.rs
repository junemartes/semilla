//! [R130-6] The type of a hole of a printed form, from the binding that the code writes.

use std::collections::BTreeSet;

use ast::{HasGenericParams, HasName};
use semilla_syntax::rs::{AstNode, SyntaxKind, ast};
use semilla_syntax::tt::compare_text;

use super::{Side, Swap, span};

impl Side<'_> {
    /// [R130-6] The type of a hole: the type that the code writes for the one binding of the
    /// local in the item (a parameter of the function, or a `let` with a type), with the facade of
    /// the version for each path of a definition of the workspace. `None`: no such binding, two
    /// bindings, or a type with a generic parameter or `Self` (the form then prints `_`).
    pub(super) fn hole_type(&self, name: &str) -> Option<String> {
        let item = self.code.tree.items.get(&self.item)?;
        let body = self
            .code
            .at(&self.item, item.body.as_ref()?)
            .nodes()
            .into_iter()
            .find_map(ast::BlockExpr::cast)?;
        let function = body.syntax().parent().and_then(ast::Fn::cast)?;
        let params: Vec<ast::Type> = function
            .param_list()?
            .params()
            .filter(|param| matches!(param.pat(), Some(ast::Pat::IdentPat(pat)) if pat.name().is_some_and(|own| own.text() == name)))
            .filter_map(|param| param.ty())
            .collect();
        let lets: Vec<ast::IdentPat> = body
            .syntax()
            .descendants()
            .filter_map(ast::IdentPat::cast)
            .filter(|pat| pat.name().is_some_and(|own| own.text() == name))
            .collect();
        let ty = match (params.as_slice(), lets.as_slice()) {
            ([ty], []) => ty.clone(),
            ([], [pat]) => pat.syntax().parent().and_then(ast::LetStmt::cast)?.ty()?,
            _ => return None,
        };
        let generics: BTreeSet<String> = ty
            .syntax()
            .ancestors()
            .filter_map(|node| {
                ast::Fn::cast(node.clone())
                    .and_then(|found| found.generic_param_list())
                    .or_else(|| ast::Impl::cast(node.clone()).and_then(|found| found.generic_param_list()))
                    .or_else(|| ast::Trait::cast(node).and_then(|found| found.generic_param_list()))
            })
            .chain(function.generic_param_list())
            .flat_map(|list| list.generic_params().map(|param| compare_text(param.syntax())))
            .map(|text| text.split([':', ' ']).next().unwrap_or_default().to_string())
            .collect();
        let words = ty
            .syntax()
            .descendants_with_tokens()
            .filter_map(semilla_syntax::rs::NodeOrToken::into_token);
        let mut seen = words.filter(|token| token.kind() == SyntaxKind::IDENT || token.kind() == SyntaxKind::SELF_TYPE_KW);
        if seen.any(|token| token.text() == "Self" || generics.contains(token.text())) || ty.syntax().kind() == SyntaxKind::IMPL_TRAIT_TYPE {
            return None;
        }
        let side = Side {
            code: self.code,
            item: self.item.clone(),
            node: ty.syntax().clone(),
            version: self.version,
            crates: self.crates,
        };
        let mut swaps = side.swaps();
        ty.syntax()
            .descendants_with_tokens()
            .filter_map(semilla_syntax::rs::NodeOrToken::into_node)
            .filter(|node| node.kind() == SyntaxKind::LIFETIME)
            .for_each(|node| {
                swaps.insert(span(node.text_range()), Swap::Text("'_".to_string()));
            });
        Some(side.text(&swaps))
    }
}
