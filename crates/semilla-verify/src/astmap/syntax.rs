//! [R106.15-1] The anchors of pass A (design 106): the paths of the intent files, read from
//! their syntax and resolved with the item tree of each version. Pass A needs no compiled
//! code. Pass B gives the definitions of rustc, and a path that the two resolve to two
//! different items is an error that names the two.

use std::collections::{BTreeMap, BTreeSet};

use semilla_core::IntentFile;
use semilla_intent::{Expr, ExprKind, Func, IPath, Item, Stmt, Version};
use semilla_syntax::{ItemKind, Workspace};

use super::{ClaimCalls, CompiledClaims, facade, no_args};

/// The resolver of the paths of the intent files with the item trees of the two versions.
pub(crate) struct SyntaxClaims<'a> {
    trees: [&'a Workspace; 2],
}

/// The paths that one function of an intent file names in each version, with the names of the
/// other functions of the file that it calls.
#[derive(Default)]
struct Named {
    calls: [BTreeSet<String>; 2],
    functions: BTreeSet<String>,
}

impl Named {
    fn of(func: &Func) -> Named {
        let mut named = Named::default();
        if let Some(body) = &func.body {
            named.expr(body);
        }
        named
    }

    fn path(&mut self, path: &IPath) {
        match path.version {
            Some(Version::Before) => {
                self.calls[0].insert(path.name());
            }
            Some(Version::After) => {
                self.calls[1].insert(path.name());
            }
            None => {
                self.functions.insert(path.name());
            }
        }
    }

    fn expr(&mut self, expr: &Expr) {
        if let ExprKind::Path(path) | ExprKind::Call(path, _) | ExprKind::Struct(path, _) = &expr.kind {
            self.path(path);
        }
        for child in Self::children(expr) {
            self.expr(child);
        }
    }

    /// The expressions inside an expression.
    fn children(expr: &Expr) -> Vec<&Expr> {
        match &expr.kind {
            ExprKind::Call(_, items) | ExprKind::Tuple(items) | ExprKind::Array(items) => items.iter().collect(),
            ExprKind::Struct(_, fields) => fields.iter().map(|(_, value)| value).collect(),
            ExprKind::Method(receiver, _, args) => std::iter::once(&**receiver).chain(args).collect(),
            ExprKind::Unary(_, inner) | ExprKind::Field(inner, _) | ExprKind::Closure(inner) | ExprKind::Ref(_, inner) | ExprKind::Cast(inner, _) => {
                vec![&**inner]
            }
            ExprKind::Binary(_, left, right) | ExprKind::Index(left, right) => vec![&**left, &**right],
            ExprKind::If(test, then, other) => [&**test, &**then].into_iter().chain(other.as_deref()).collect(),
            ExprKind::Block(stmts, tail) => stmts
                .iter()
                .map(|stmt| match stmt {
                    Stmt::Let(_, _, value) | Stmt::Expr(value) => value,
                })
                .chain(tail.as_deref())
                .collect(),
            ExprKind::Path(_) | ExprKind::Lit(_) | ExprKind::Other(_) => Vec::new(),
        }
    }
}

impl<'a> SyntaxClaims<'a> {
    /// [R110.2-6] The nearest names of a path of a statement that the item tree does not
    /// resolve: the text "; the nearest names: …" with the candidates of each version (the
    /// rule of R110.2-3), or no text.
    pub(crate) fn nearest(&self, path: &str) -> String {
        let plain = crate::rewrites::strip_facade(path.trim());
        let found: Vec<String> = self.trees.iter().filter_map(|tree| siblings(tree, &plain)).collect();
        let mut names: Vec<&str> = found.iter().flat_map(|list| list.split(", ")).collect();
        names.dedup();
        if names.is_empty() {
            String::new()
        } else {
            format!("; the nearest names: {}", names.join(", "))
        }
    }

    pub(crate) fn new(trees: [&'a Workspace; 2]) -> SyntaxClaims<'a> {
        SyntaxClaims { trees }
    }

    /// The item of the source that a path of one version names, by the item tree: the `use`
    /// lines with a full path and the glob imports of the workspace. `None`: the tree gives no
    /// single item, a `use` line, or an item with a `cfg` condition (the condition needs the
    /// configuration of the build: pass B).
    fn resolve(&self, side: usize, path: &str) -> Option<String> {
        let tree = self.trees[side];
        let found = self.found(side, path)?;
        let gated = found
            .match_indices("::")
            .map(|(at, _)| &found[..at])
            .chain(std::iter::once(found.as_str()))
            .filter_map(|prefix| tree.items.get(prefix))
            .any(|item| item.attrs.iter().any(|attr| !crate::cfgcond::own_conditions(attr).is_empty()));
        (!gated).then_some(found)
    }

    /// The item of the source that a path of one version names, by the item tree, also when the
    /// item or a module around it has a `cfg` condition. `None`: the tree gives no single item,
    /// or a `use` line.
    pub(crate) fn found(&self, side: usize, path: &str) -> Option<String> {
        let tree = self.trees[side];
        let segments: Vec<&str> = path.split("::").collect();
        let first = *segments.first()?;
        let context = tree
            .items
            .keys()
            .find(|known| known.strip_prefix(first).is_some_and(|rest| rest.starts_with("::")))?;
        let found = crate::sites::path_item(tree, context, &segments)?;
        tree.items.get(&found).is_some_and(|item| item.kind != ItemKind::Use).then_some(found)
    }

    /// [R106.17-1] The item of each version that a scope path names (with or without the
    /// facade of a version), by the item tree. `None`: no version has such an item (the
    /// statement waits for pass B).
    pub(super) fn scope_items(&self, scope: &str) -> Option<[Option<String>; 2]> {
        let path = Self::own_path(scope);
        let items = [0, 1].map(|side| self.resolve(side, &path));
        items.iter().any(Option::is_some).then_some(items)
    }

    /// [R110.2-1] The item of each version that the scope of a pair of code names, by the item
    /// tree, also behind a `cfg` condition: the condition is a part of the build configuration,
    /// so it is a fact of pass B. `None`: no version has such an item.
    pub(super) fn scope_items_of_each_configuration(&self, scope: &str) -> Option<[Option<String>; 2]> {
        let path = Self::own_path(scope);
        let items = [0, 1].map(|side| self.found(side, &path));
        items.iter().any(Option::is_some).then_some(items)
    }

    /// The path of a scope with no generic arguments and with no facade of a version.
    fn own_path(scope: &str) -> String {
        let path = no_args(scope.trim());
        path.strip_prefix(facade(0))
            .or_else(|| path.strip_prefix(facade(1)))
            .unwrap_or(&path)
            .to_string()
    }

    /// The method of a qualified scope `<TYPE as TRAIT>::NAME`: the one method of the tree
    /// in an impl of a trait with the last name of `TRAIT` for the type of `TYPE`.
    fn trait_method(&self, side: usize, scope: &str) -> Option<String> {
        let inner = scope.trim().strip_prefix('<')?;
        let (pair, name) = inner.split_once(">::")?;
        let (type_text, trait_text) = pair.split_once(" as ")?;
        let type_text = type_text.trim().strip_prefix(facade(side)).unwrap_or(type_text.trim());
        let own = |text: &str| no_args(text.trim()).rsplit("::").next().unwrap_or_default().to_string();
        let type_name = own(&self.resolve(side, &no_args(type_text))?);
        let trait_name = own(trait_text);
        let mut found = self.trees[side].items.values().filter(|item| {
            item.kind == ItemKind::Fn
                && item.path.strip_suffix(&format!(">::{}", name.trim())).is_some_and(|head| {
                    head.rsplit_once("::<")
                        .and_then(|(_, block)| block.split_once(" as "))
                        .is_some_and(|(block_ty, block_tr)| own(block_ty) == type_name && own(block_tr) == trait_name)
                })
        });
        let one = found.next()?;
        found.next().is_none().then(|| one.path.clone())
    }

    /// The item that one link of a scope names, with the facade of its version.
    fn link_item(&self, link: &str, scope: &str) -> Option<String> {
        let side = usize::from(link.starts_with(facade(1)));
        let path = link.strip_prefix(facade(side))?;
        let found = if scope.trim().starts_with('<') && scope.contains(" as ") {
            self.trait_method(side, scope)
        } else {
            self.resolve(side, path)
        }?;
        Some(format!("{}{found}", facade(side)))
    }

    /// Each link of the scopes of the heads of the files, with the text of its scope and the
    /// name of the function of its statement.
    fn links(files: &[IntentFile]) -> Vec<(String, String, String)> {
        files
            .iter()
            .flat_map(|file| semilla_intent::heads::check(&file.path, &file.text).0)
            .flat_map(|head| {
                head.scope
                    .iter()
                    .enumerate()
                    .flat_map(|(k, scope)| {
                        semilla_intent::heads::head_links(&head, k, scope)
                            .into_iter()
                            .map(|link| (link, scope.clone(), head.function.clone()))
                    })
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    /// [R106.15-1] The note of each scope of a statement that no link resolves in pass A: the
    /// statement places no node there until the compiled check (pass B) gives the definition.
    pub(super) fn waits(files: &[IntentFile], data: &CompiledClaims) -> Vec<String> {
        let mut scopes: BTreeMap<String, bool> = BTreeMap::new();
        for (link, scope, _) in Self::links(files) {
            *scopes.entry(scope).or_default() |= data.links.contains_key(&link);
        }
        scopes
            .into_iter()
            .filter(|(_, found)| !found)
            .map(|(scope, _)| {
                format!(
                    "the scope `{scope}` of a statement waits for the compiled check (R106.15-1): the item tree of pass A gives no single item of the source for it (a name through a macro, a `cfg` condition, a trait method, or a path of its body that the tree does not resolve)"
                )
            })
            .collect()
    }

    /// The claims of pass A: each link that names an item of the source by its path, and
    /// the paths that each function names in its body and in the bodies of the functions of
    /// its file that it calls. A link with no such item is not in the map: its statement
    /// waits for the compiled check.
    pub(crate) fn claims(&self, files: &[IntentFile]) -> CompiledClaims {
        let parsed = crate::intent::parse_files(files).unwrap_or_default();
        let functions: BTreeMap<(String, String), (ClaimCalls, bool)> = parsed
            .iter()
            .flat_map(|file| {
                let named: BTreeMap<String, Named> = file
                    .items
                    .iter()
                    .filter_map(|item| match item {
                        Item::Claim(claim) => Some(&claim.func),
                        Item::Relation(func) => Some(func),
                        Item::Intent(..) => None,
                    })
                    .map(|func| (func.name.clone(), Named::of(func)))
                    .collect();
                file.claims()
                    .map(|claim| ((file.path.clone(), claim.func.name.clone()), self.calls(&named, &claim.func.name)))
                    .collect::<Vec<_>>()
            })
            .collect();
        // A statement whose body names a path of a version that the item tree does not
        // resolve waits for pass B: rustc gives the definition or the error.
        let waiting: BTreeSet<&str> = functions
            .iter()
            .filter(|(_, (_, resolved))| !resolved)
            .map(|((_, name), _)| name.as_str())
            .collect();
        let links = Self::links(files)
            .into_iter()
            .filter(|(_, _, function)| !waiting.contains(function.as_str()))
            .filter_map(|(link, scope, _)| self.link_item(&link, &scope).map(|item| (link, Some(item))))
            .collect();
        CompiledClaims {
            links,
            functions: functions.into_iter().map(|(key, (calls, _))| (key, calls)).collect(),
            ..CompiledClaims::default()
        }
    }

    /// The items that one function names (a path that the tree does not resolve keeps its
    /// text), also through the functions of its file that it calls (each function once), and
    /// `true` when the tree resolves each path.
    fn calls(&self, named: &BTreeMap<String, Named>, name: &str) -> (ClaimCalls, bool) {
        let mut seen: BTreeSet<&str> = BTreeSet::new();
        let mut open = vec![name];
        let mut reached: Vec<&Named> = Vec::new();
        while let Some(next) = open.pop() {
            let Some((key, found)) = named.get_key_value(next).filter(|(key, _)| seen.insert(key.as_str())) else {
                continue;
            };
            reached.push(found);
            open.extend(found.functions.iter().map(String::as_str).filter(|function| *function != key.as_str()));
        }
        let resolved = [0, 1].map(|side| {
            reached
                .iter()
                .flat_map(|found| &found.calls[side])
                .map(|path| (self.resolve(side, path), path))
                .collect::<Vec<_>>()
        });
        let all = resolved.iter().flatten().all(|(item, _)| item.is_some());
        let calls = ClaimCalls {
            calls: resolved.map(|paths| paths.into_iter().map(|(item, path)| item.unwrap_or_else(|| path.clone())).collect()),
            ..ClaimCalls::default()
        };
        (calls, all)
    }
}

/// [R110.2-3] The nearest names of a path that the tree does not have, when no item has its last
/// name: the items of the same parent whose names start with the first two letters of the name,
/// or that hold the name (at most three).
pub(crate) fn siblings(tree: &Workspace, item: &str) -> Option<String> {
    let (parent, name) = item.rsplit_once("::")?;
    let start: String = name.chars().take(2).collect();
    let prefix = format!("{parent}::");
    let found: Vec<String> = tree
        .items
        .range(prefix.clone()..)
        .take_while(|(key, _)| key.starts_with(&prefix))
        .map(|(key, _)| &key[prefix.len()..])
        .filter(|rest| !rest.contains("::") && !rest.contains('.') && (rest.starts_with(&start) || rest.contains(name)))
        .take(3)
        .map(|rest| format!("`{prefix}{rest}`"))
        .collect();
    (!found.is_empty()).then(|| found.join(", "))
}
