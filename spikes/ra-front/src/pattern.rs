//! A pattern with holes: the body of a closure of a `rewritten` fact, parsed by the parser of
//! rust-analyzer. Each parameter of the closure is a hole. Each name that a pattern of the body
//! binds (a `let`, an arm of a `match`) is a local of the closure.

use std::collections::BTreeSet;

use ra_ap_syntax::{AstNode, Edition, SourceFile, SyntaxNode, ast, ast::HasName};

/// One closure as a pattern.
pub(crate) struct Pattern {
    pub(crate) body: SyntaxNode,
    pub(crate) holes: BTreeSet<String>,
    pub(crate) locals: BTreeSet<String>,
}

impl Pattern {
    /// Parses the text of a closure (`|x: u32| x * 2`). The parameter patterns `mut x`,
    /// `ref x`, and `ref mut x` give the hole `x`: the name node of the parameter pattern.
    pub(crate) fn parse(text: &str) -> anyhow::Result<Pattern> {
        let file = SourceFile::parse(&format!("fn pattern() {{ ({text}); }}"), Edition::CURRENT).tree();
        let closure = file
            .syntax()
            .descendants()
            .find_map(ast::ClosureExpr::cast)
            .ok_or_else(|| anyhow::anyhow!("no closure in `{text}`"))?;
        let holes = closure
            .param_list()
            .into_iter()
            .flat_map(|list| list.params())
            .filter_map(|param| match param.pat()? {
                ast::Pat::IdentPat(pat) => pat.name().map(|name| name.text().to_string()),
                _ => None,
            })
            .collect();
        let body = closure.body().ok_or_else(|| anyhow::anyhow!("no body in `{text}`"))?.syntax().clone();
        let locals = body
            .descendants()
            .filter_map(ast::IdentPat::cast)
            .filter_map(|pat| pat.name().map(|name| name.text().to_string()))
            .collect();
        Ok(Pattern { body, holes, locals })
    }
}
