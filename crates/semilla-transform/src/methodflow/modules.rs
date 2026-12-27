//! The names that an import gives to a file.

use semilla_syntax::rs::{
    AstNode, NodeOrToken, SyntaxKind, SyntaxNode,
    ast::{self, HasName},
};

use crate::scope::ItemScope;
use crate::source::Source;

impl Source {
    /// The names of an import with the path of each of them, joined by `::`. A relative module
    /// is a path from the root of the repository, with an empty first part (`::src::model::Cell`).
    pub(super) fn module_imports(&self, file: &str, item: &ast::Use) -> Vec<(String, String)> {
        let node = item.syntax();
        let trees = |node: &SyntaxNode| node.descendants().filter_map(ast::UseTree::cast).collect::<Vec<_>>();
        let from = node.children().find(|child| child.kind() == SyntaxKind::PATH);
        // In `import a.b as c`, each tree is a module.
        let module = ItemScope::module_string(node).or_else(|| from.map(|path| Source::code_of(&path)));
        let module = module.map_or_else(Vec::new, |name| self.lang.module(file, &name));
        let named = |tree: ast::UseTree| {
            let path = tree.path().map_or_else(String::new, |path| Source::code_of(path.syntax()));
            let alias = tree.rename().and_then(|rename| rename.name()).map(|name| name.to_string());
            let mut own: Vec<String> = path.split('.').filter(|part| !part.is_empty()).map(str::to_string).collect();
            let whole = tree.syntax().children_with_tokens().any(|part| part.kind() == SyntaxKind::STAR);
            // `import a.b` gives the name `a`, and `import D from …` the default export, which
            // most modules define with the name that its importers use.
            own.truncate(if alias.is_none() { 1 } else { own.len() });
            if own.is_empty() && !whole {
                own.extend(alias.clone());
            }
            let name = alias.or_else(|| own.first().cloned())?;
            (name != "*").then(|| (name, module.iter().cloned().chain(own).collect::<Vec<_>>().join("::")))
        };
        trees(node).into_iter().filter_map(named).collect()
    }

    /// The code of a node with no space and no mark of the layout.
    fn code_of(node: &SyntaxNode) -> String {
        let tokens = node.descendants_with_tokens().filter_map(NodeOrToken::into_token);
        tokens
            .filter(|token| !token.kind().is_trivia())
            .map(|token| token.text().to_string())
            .collect()
    }
}
