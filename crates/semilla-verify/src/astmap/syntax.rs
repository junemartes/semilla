//! [R106.15-1] The anchors of pass A (design 106): the paths of the intent files, read from
//! their syntax and resolved with the item tree of each version. Pass A needs no compiled
//! code. Pass B gives the definitions of rustc, and a path that the two resolve to two
//! different items is an error that names the two.

use std::collections::{BTreeMap, BTreeSet};

use semilla_core::IntentFile;
use semilla_core::front::{FrontIndex, FrontItem, FrontState, Lookup, OffItem};
use semilla_intent::{Expr, ExprKind, Func, IPath, Item, Stmt, Version};
use semilla_syntax::{ItemKind, Workspace};

use super::{ClaimCalls, CompiledClaims, facade, no_args};

/// [R112.2-1] The rule of the names of a statement by the record of the compiler.
pub(crate) const RULE_FRONT: &str = "R112.2-1";

/// [R112.2-1] The words of a name that waits for the record of the compiler.
pub(crate) const WAITS: &str = "waits for the front end";

/// [R112.2-2] The rule of a statement about an item that a false `cfg` removes.
const RULE_OFF: &str = "R112.2-2";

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
    /// [R110.2-6] [R112.2-1] The nearest names of a path of a statement that the item tree does
    /// not resolve: the text "; the nearest names: …" with the candidates of each version (by the
    /// record of the compiler where the tree has one, else by the rule of R110.2-3), the
    /// condition of a false `cfg`, or the note that the name waits for the front end; or no text.
    pub(crate) fn nearest(&self, path: &str) -> String {
        let plain = crate::rewrites::strip_facade(path.trim());
        let states = [0, 1].map(|side| self.trees[side].front.get());
        if let Some(note) = [0, 1].iter().find_map(|side| Self::record_note(states[*side].as_deref(), *side, &plain)) {
            return note;
        }
        let found: Vec<String> = [0, 1]
            .iter()
            .filter_map(|side| match states[*side].as_deref() {
                Some(FrontState::Index(index)) => match index.resolve(&Self::plain_text(*side, path)) {
                    Lookup::Missing(names) if !names.is_empty() => Some(names.iter().map(|name| format!("`{name}`")).collect::<Vec<_>>().join(", ")),
                    _ => None,
                },
                _ => siblings(self.trees[*side], &plain),
            })
            .collect();
        let mut names: Vec<&str> = found.iter().flat_map(|list| list.split(", ")).collect();
        names.dedup();
        if names.is_empty() {
            String::new()
        } else {
            format!("; the nearest names: {}", names.join(", "))
        }
    }

    /// [R112.2-1] The note of the record of one version for a path that pass A does not place:
    /// the path waits for the front end, a false `cfg` removes the item, or the path names more
    /// than one item. `None`: no such note.
    fn record_note(state: Option<&FrontState>, side: usize, plain: &str) -> Option<String> {
        match state? {
            FrontState::Waits => Some(format!(
                "; {WAITS}: the name needs the record of the compiler for {} ({RULE_FRONT})",
                super::version_words(side)
            )),
            FrontState::Index(index) => match index.resolve(&Self::plain_text(side, plain)) {
                Lookup::Off(off) => Some(format!(
                    "; the compiler did not see the code: a false `cfg` removes `{}` in each checked configuration of {}: `cfg({})` ({RULE_OFF})",
                    off.name,
                    super::version_words(side),
                    off.cfg
                )),
                Lookup::Many(items) => Some(format!(
                    "; the path names {} items of the compiler in {}, at {} ({RULE_FRONT})",
                    items.len(),
                    super::version_words(side),
                    items
                        .iter()
                        .map(|item| format!("{}:{}", item.file, item.line))
                        .collect::<Vec<_>>()
                        .join(", ")
                )),
                Lookup::Outside(path) => Some(format!("; the path names `{path}`, an item of a dependency ({RULE_FRONT})")),
                _ => None,
            },
            FrontState::Gap(cause) => Some(format!(
                "; the compiler did not see the code of {}: {cause} ({RULE_FRONT})",
                super::version_words(side)
            )),
        }
    }

    /// The text of a written path with no facade of a version (also inside a qualified path
    /// `<before::T as before::Tr>::m`): a scope with one facade names its item in each version.
    fn plain_text(side: usize, path: &str) -> String {
        let own = path.trim().replace(facade(side), "").replace(facade(1 - side), "");
        if own.starts_with('<') { own } else { no_args(&own) }
    }

    /// [R112.2-1] The item of the source that a path names by the record of the compiler: the
    /// item of the index, placed in the item tree by its file and its line. An item that a macro
    /// call makes is placed at the item of the call, and the path of a macro call of the item
    /// tree (`k::make!#0`, no name of the compiler) names the call. `None`: the record has no
    /// single item, or the tree has no node at its place.
    fn by_record(&self, side: usize, index: &FrontIndex, path: &str) -> Option<String> {
        match index.resolve(&Self::plain_text(side, path)) {
            Lookup::Item(item) => self.place(side, item),
            _ => self.call_node(side, path),
        }
    }

    /// [R112.2-1] The node of the item tree at the place of an item of the record: the innermost
    /// item of the file that holds the line, with the name of the item (any name for an item
    /// that a macro call makes).
    fn place(&self, side: usize, item: &FrontItem) -> Option<String> {
        let name = item.name();
        self.trees[side]
            .items
            .values()
            .filter(|own| own.file == item.file && own.line_start <= item.line && item.line <= own.line_end && own.kind != ItemKind::Use)
            .filter(|own| item.made_by.is_some() || own.path.rsplit("::").next() == Some(name))
            .min_by_key(|own| own.line_end - own.line_start)
            .map(|own| own.path.clone())
    }

    /// [R112.2-1] The node of a macro call by its name in the item tree (`k::make!#0`): the
    /// name of a node of the syntax diff, not a name of the language, so the compiler has no
    /// name for it.
    fn call_node(&self, side: usize, path: &str) -> Option<String> {
        let path = no_args(&Self::plain_text(side, path));
        let is_call = path.rsplit("::").next().is_some_and(|last| last.contains('!'));
        (is_call && self.trees[side].items.contains_key(&path)).then_some(path)
    }

    /// [R112.2-2] The node of the source of an item that a false `cfg` removes: the item of the
    /// file of the condition with the name of the item, at the first item that ends after the
    /// line of the condition. The source stays the base of the map.
    fn off_node(&self, side: usize, off: &OffItem) -> Option<String> {
        let tree = self.trees[side];
        let text = tree.rust_files.get(&off.file)?;
        let line = text.get(..off.start)?.matches('\n').count() + 1;
        tree.items
            .values()
            .filter(|own| own.file == off.file && own.line_end >= line && own.kind != ItemKind::Use)
            .filter(|own| own.path.rsplit("::").next() == Some(off.name.as_str()))
            .min_by_key(|own| own.line_start)
            .map(|own| own.path.clone())
    }

    pub(crate) fn new(trees: [&'a Workspace; 2]) -> SyntaxClaims<'a> {
        SyntaxClaims { trees }
    }

    /// The item of the source that a path of one version names in a checked configuration.
    /// [R112.2-1] With the record of the compiler, the record names it: an item that a false
    /// `cfg` removes in each unit has none. With no record, the resolver of the item tree, and
    /// an item with a `cfg` condition has none (the condition needs the configuration of the
    /// build: pass B). `None`: no single item, or a `use` line.
    fn resolve(&self, side: usize, path: &str) -> Option<String> {
        match self.trees[side].front.get().as_deref() {
            Some(FrontState::Index(index)) => return self.by_record(side, index, path),
            Some(FrontState::Waits | FrontState::Gap(_)) => return None,
            None => {}
        }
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

    /// The item of the source that a path of one version names, also when the item or a module
    /// around it has a `cfg` condition. [R112.2-1] With the record of the compiler, the record
    /// names the item (an item that a false `cfg` removes in each unit keeps its node of the
    /// source, by the place of its condition); before the record and with no record of a build,
    /// no name has an item; with no data of a build (a check with no oracle), the resolver of
    /// the item tree. `None`: no single item, or a `use` line.
    pub(crate) fn found(&self, side: usize, path: &str) -> Option<String> {
        match self.trees[side].front.get().as_deref() {
            Some(FrontState::Index(index)) => match index.resolve(&Self::plain_text(side, path)) {
                // [R112.2-2] A path into a module that a false `cfg` removes names code that the
                // compiler did not see: no node.
                Lookup::Off(off) if no_args(path.trim()).rsplit("::").next() == Some(off.name.as_str()) => self.off_node(side, off),
                Lookup::Off(_) => None,
                _ => self.by_record(side, index, path),
            },
            Some(FrontState::Waits | FrontState::Gap(_)) => None,
            None => self.by_tree(side, path),
        }
    }

    /// The item of the source that a path of one version names by the item tree: the `use`
    /// lines with a full path and the glob imports of the workspace. The resolver of a tree with
    /// no record of the compiler.
    fn by_tree(&self, side: usize, path: &str) -> Option<String> {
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
        let qualified = scope.trim().starts_with('<');
        // [R112.2-1] The record of the compiler names the item of a qualified path; before the
        // record, the path waits for the front end.
        let found = match self.trees[side].front.get().as_deref() {
            Some(FrontState::Index(_)) if qualified => self.resolve(side, scope),
            Some(FrontState::Waits | FrontState::Gap(_)) if qualified => None,
            _ if qualified && scope.contains(" as ") => self.trait_method(side, scope),
            _ => self.resolve(side, path),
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

    /// [R112.2-2] The note of each scope of a statement whose item a false `cfg` removes in each
    /// checked configuration of a version that has the item, with the text of the condition. The
    /// fact holds by the source; the compiled code has no form of it.
    pub(super) fn off_notes(&self, files: &[IntentFile]) -> Vec<String> {
        let scopes: BTreeSet<(String, usize)> = Self::links(files)
            .into_iter()
            .map(|(link, scope, _)| (scope, usize::from(link.starts_with(facade(1)))))
            .collect();
        scopes
            .into_iter()
            .filter_map(|(scope, side)| {
                let state = self.trees[side].front.get()?;
                let FrontState::Index(index) = &*state else { return None };
                let Lookup::Off(off) = index.resolve(&Self::plain_text(side, &scope)) else {
                    return None;
                };
                let cfg = &off.cfg;
                Some(format!(
                    "the scope `{scope}` of a statement names an item that a false `cfg` removes in each checked configuration of {}: `cfg({cfg})` ({RULE_OFF}); the statement is a fact of the source, and the compiled code has no form of it",
                    super::version_words(side)
                ))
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
