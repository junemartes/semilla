//! The sites of a pattern in one version: each node of the source files and of each macro
//! expansion where the pattern fits, with its item, its place in the source, and its binds.

use ra_ap_base_db::SourceDatabase;
use ra_ap_hir::Semantics;
use ra_ap_ide_db::RootDatabase;
use ra_ap_syntax::{AstNode, SyntaxNode, ast, ast::HasName};

use crate::fit::{Binds, Fitter, tokens_text};
use crate::load::Version;
use crate::origin::Origins;
use crate::pattern::Pattern;

/// One site of a pattern.
pub(crate) struct Site {
    /// The function (or other item) that holds the site in the source, with its module path.
    pub(crate) item: String,
    /// The file, the line, and the column of the site in the source (for a site in an
    /// expansion: the place that rust-analyzer maps the node to).
    pub(crate) place: String,
    pub(crate) text: String,
    pub(crate) binds: Binds,
    /// The origin of each token of the site, for a site in a macro expansion.
    pub(crate) origins: Vec<String>,
}

/// The walk of one version.
pub(crate) struct Walk<'a, 'db> {
    pub(crate) version: &'a Version,
    pub(crate) sema: &'a Semantics<'db, RootDatabase>,
}

impl Walk<'_, '_> {
    /// The root nodes to search: each local source file, and each expansion of a macro call,
    /// of an attribute macro, and of a derive in them, to each depth.
    pub(crate) fn roots(&self) -> Vec<SyntaxNode> {
        let files: Vec<SyntaxNode> = self
            .version
            .local_files()
            .into_iter()
            .map(|(id, _)| self.sema.parse_guess_edition(id).syntax().clone())
            .collect();
        let mut out = files.clone();
        let mut queue = files;
        while let Some(root) = queue.pop() {
            let found = self.expansions(&root);
            out.extend(found.iter().cloned());
            queue.extend(found);
        }
        out
    }

    /// The expansions of the macros in one tree (not in its expansions).
    fn expansions(&self, root: &SyntaxNode) -> Vec<SyntaxNode> {
        let calls = root
            .descendants()
            .filter_map(ast::MacroCall::cast)
            .filter_map(|call| self.sema.expand_macro_call(&call).map(|file| file.value));
        let attrs = root
            .descendants()
            .filter_map(ast::Item::cast)
            .filter_map(|item| self.sema.expand_attr_macro(&item).map(|file| file.value.value));
        let derives = root
            .descendants()
            .filter_map(ast::Attr::cast)
            .filter_map(|attr| self.sema.expand_derive_macro(&attr.meta()?))
            .flatten()
            .flatten()
            .map(|result| result.value);
        calls.chain(attrs).chain(derives).collect()
    }

    /// The item of the source that holds a node: the first function, constant, or static
    /// through the macro calls, with the path of its module.
    pub(crate) fn item(&self, node: &SyntaxNode) -> String {
        let db = self.sema.db;
        self.sema
            .ancestors_with_macros(node.clone())
            .find_map(ast::Fn::cast)
            .and_then(|func| {
                let def = self.sema.to_def(&func)?;
                let module = def.module(db);
                let parts: Vec<String> = module
                    .path_to_root(db)
                    .into_iter()
                    .rev()
                    .filter_map(|m| m.name(db).map(|n| n.as_str().to_string()))
                    .collect();
                let name = func.name()?.text().to_string();
                Some(parts.into_iter().chain(std::iter::once(name)).collect::<Vec<_>>().join("::"))
            })
            .unwrap_or_else(|| "(no function)".to_string())
    }

    /// The place of a node in the source: `file:line:column` of the range that rust-analyzer
    /// maps the node to.
    pub(crate) fn place(&self, node: &SyntaxNode) -> String {
        let range = self.sema.original_range(node);
        let id = range.file_id.file_id(self.sema.db);
        let text = self.sema.db.file_text(id).text(self.sema.db).clone();
        let start: usize = range.range.start().into();
        let line = text[..start].matches('\n').count() + 1;
        let column = start - text[..start].rfind('\n').map_or(0, |at| at + 1) + 1;
        format!("{}:{line}:{column}", self.version.file_name(id))
    }

    /// The name of the crate of the first local file, as a path segment.
    pub(crate) fn crate_name(&self) -> String {
        self.version
            .local_files()
            .first()
            .and_then(|(id, _)| self.sema.first_crate(*id))
            .and_then(|krate| krate.display_name(self.sema.db))
            .map_or_else(String::new, |name| name.crate_name().to_string())
    }

    /// Each site of a pattern in this version.
    pub(crate) fn sites(&self, pattern: &Pattern, crate_name: &str) -> Vec<Site> {
        let fitter = Fitter {
            sema: self.sema,
            pattern,
            crate_name: crate_name.to_string(),
        };
        let origins = Origins { sema: self.sema, version: self.version };
        self.roots()
            .iter()
            .flat_map(|root| root.descendants().collect::<Vec<_>>())
            .flat_map(|node| {
                let single = fitter.at(&node).map(|binds| (vec![node.clone()], binds));
                let runs = ast::StmtList::cast(node.clone()).map(|list| fitter.runs(&list)).unwrap_or_default();
                single.into_iter().chain(runs)
            })
            .map(|(nodes, binds)| Site {
                item: self.item(&nodes[0]),
                place: self.place(&nodes[0]),
                text: nodes.iter().map(tokens_text).collect::<Vec<_>>().join(" "),
                binds,
                origins: nodes.iter().flat_map(|node| origins.of_node(node)).collect(),
            })
            .collect()
    }
}
