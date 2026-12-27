//! The names that an import of JavaScript or Python gives to a file, and the bases of a class.

use semilla_syntax::lang::Lang;
use semilla_syntax::rs::{
    AstNode, NodeOrToken, SyntaxKind, SyntaxNode, SyntaxToken,
    ast::{self, HasName},
};

use crate::source::Source;

impl Source {
    /// The names of an import with the path of each of them, joined by `::`. A relative module
    /// is a path from the root of the repository, with an empty first part (`::src::model::Cell`).
    pub(super) fn module_imports(file: &str, item: &ast::Use) -> Vec<(String, String)> {
        let node = item.syntax();
        let trees = |node: &SyntaxNode| node.descendants().filter_map(ast::UseTree::cast).collect::<Vec<_>>();
        let string = node.descendants_with_tokens().filter_map(NodeOrToken::into_token);
        let string = string.filter(|token| token.kind() == SyntaxKind::STRING).last();
        let from = node.children().find(|child| child.kind() == SyntaxKind::PATH);
        let module = match (&string, &from) {
            (Some(text), _) => Source::script_module(file, text.text().trim_matches(['"', '\''])),
            (None, Some(path)) => Source::python_module(file, &Source::code_of(path)),
            // `import a.b as c`: each tree is a module.
            (None, None) => Vec::new(),
        };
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

    /// The parts of the path of a file from which a relative module starts, `up` directories
    /// above the directory of `file`.
    fn directory(file: &str, up: usize) -> Vec<String> {
        let mut parts: Vec<String> = file.split('/').map(str::to_string).collect();
        parts.truncate(parts.len().saturating_sub(1 + up));
        std::iter::once(String::new()).chain(parts).collect()
    }

    /// The module of `from './model.js'`; a package (`react`) has its name.
    fn script_module(file: &str, path: &str) -> Vec<String> {
        if !path.starts_with('.') {
            return path.split('/').map(str::to_string).collect();
        }
        let up = path.split('/').filter(|part| *part == "..").count();
        let own = path.split('/').filter(|part| !matches!(*part, "." | ".." | ""));
        let mut parts: Vec<String> = Source::directory(file, up).into_iter().chain(own.map(str::to_string)).collect();
        if let Some(last) = parts.last_mut()
            && Lang::of_path(last).is_some()
        {
            *last = last.rsplit_once('.').map_or(last.clone(), |(name, _)| name.to_string());
        }
        // The file `index` is the module of its directory.
        if parts.last().is_some_and(|last| last == "index") {
            parts.pop();
        }
        parts
    }

    /// The module of `from ..model import x`: one dot is the package of the file.
    fn python_module(file: &str, path: &str) -> Vec<String> {
        let own = path.trim_start_matches('.');
        let dots = path.len() - own.len();
        let names = own.split('.').filter(|part| !part.is_empty()).map(str::to_string);
        match dots.checked_sub(1) {
            None => names.collect(),
            Some(up) => Source::directory(file, up).into_iter().chain(names).collect(),
        }
    }

    /// The names of the bases of a class (`class A(B, m.C)`, `class A extends B implements C`),
    /// with no type arguments.
    pub(super) fn bases(&self, node: &SyntaxNode) -> Vec<String> {
        if !self.lang.is_lowered() || node.kind() != SyntaxKind::TRAIT {
            return Vec::new();
        }
        let name = ast::Trait::cast(node.clone())
            .and_then(|item| item.name())
            .map(|name| name.syntax().clone());
        let heads = node
            .children()
            .filter(|child| Some(child) != name.as_ref() && !matches!(child.kind(), SyntaxKind::ASSOC_ITEM_LIST | SyntaxKind::GENERIC_PARAM_LIST));
        heads
            .filter(|child| child.kind() != SyntaxKind::ATTR)
            .flat_map(|head| Source::base_names(&head))
            .collect()
    }

    /// The names in a list of bases. A keyword argument (`metaclass=M`) is no base.
    fn base_names(head: &SyntaxNode) -> Vec<String> {
        let tokens: Vec<SyntaxToken> = head
            .descendants_with_tokens()
            .filter_map(NodeOrToken::into_token)
            .filter(|token| !token.kind().is_trivia())
            .filter(|token| {
                let skipped = [SyntaxKind::GENERIC_ARG_LIST, SyntaxKind::RECORD_EXPR_FIELD];
                !token
                    .parent_ancestors()
                    .take_while(|node| node != head)
                    .any(|node| skipped.contains(&node.kind()))
            })
            .collect();
        let name = |token: &SyntaxToken| token.kind() == SyntaxKind::IDENT || token.text() == ".";
        tokens
            .split(|token| !name(token))
            .filter(|run| !run.is_empty())
            .map(|run| run.iter().map(SyntaxToken::text).collect::<String>().replace('.', "::"))
            .collect()
    }
}
