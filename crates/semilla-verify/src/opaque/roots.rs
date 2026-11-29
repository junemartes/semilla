//! The roots under `cfg` of each side (`Opaque::new`): the covered items, an `impl` under
//! `cfg`, the bounds of a selected trait, a macro call that makes items, a `derive` under
//! `cfg_attr`, a default of a `const` parameter, and the source rule of an item with no root.

use std::collections::{BTreeMap, BTreeSet};

use semilla_syntax::{Item, ItemKind, Workspace};

use super::build::{Impls, Names, all_items, key, shape};
use super::{
    Attr, Form, Head, Opaque, Place, Scan, Shadow, attr_of, compact, const_default, derive_macro, derived, inner_keeps_items, is_definition,
    macro_calls, made_names, members, module_of, own_cfg, plain_path, selects_any, short, trait_bounds, trait_names,
};

/// The state of `Opaque::new` after the set-up: the value, and the sets that the rules of the
/// roots fill.
pub(super) struct Build<'a> {
    pub(super) opaque: Opaque<'a>,
    scan: Scan<'a>,
    masks: Shadow,
    /// The names of the derive macros that the workspace defines.
    own_derives: BTreeSet<String>,
    /// The macros of the workspace.
    own_macros: BTreeSet<String>,
    pub(super) names: Names,
    /// The names that the workspace can give a different meaning.
    pub(super) shadow: BTreeSet<String>,
    impls: Impls,
    /// The names that stand for a type or a module in a signature.
    pub(super) alias: BTreeSet<String>,
    /// The count of the definitions under `cfg` of each name.
    pub(super) counts: BTreeMap<String, usize>,
    /// The owners of a field or a variant under `cfg`.
    pub(super) owners: BTreeSet<String>,
    /// The functions under `cfg` whose call can stay a node, with the cause for the case that
    /// the test fails later.
    pub(super) candidates: Vec<(&'a Item, String, Option<String>)>,
}

/// The roots of one side: each item with its own attribute, and each module file with an inner
/// attribute.
pub(super) struct SideRoots<'a> {
    pub(super) ws: &'a Workspace,
    pub(super) side: usize,
    roots: Vec<&'a Item>,
    inner: Vec<String>,
}

impl SideRoots<'_> {
    /// The root above an item, itself included (`rooted` is true for a root). The line test
    /// finds more than the real parents (two items on one line): more items are opaque, not
    /// fewer.
    fn above(&self, item: &Item, rooted: bool) -> Option<String> {
        if rooted {
            return Some(item.path.clone());
        }
        let lines =
            |root: &&&Item| root.file == item.file && root.line_start <= item.line_start && item.line_end <= root.line_end && root.path != item.path;
        let module = |root: &&&Item| root.kind == ItemKind::Mod && item.path.starts_with(&format!("{}::", root.path));
        if let Some(root) = self.roots.iter().find(|root| module(root) || lines(root)) {
            return Some(root.path.clone());
        }
        self.inner
            .iter()
            .find(|module| item.path == **module || item.path.starts_with(&format!("{module}::")))
            .cloned()
    }

    /// A reader is exempt only inside a module root, or if it is the root itself.
    fn exempt_root(&self, item: &Item, rooted: bool) -> Option<String> {
        let module = self
            .roots
            .iter()
            .find(|root| root.kind == ItemKind::Mod && (root.path == item.path || item.path.starts_with(&format!("{}::", root.path))))
            .map(|root| root.path.clone());
        module
            .or_else(|| self.inner.iter().find(|module| item.path.starts_with(&format!("{module}::"))).cloned())
            .or_else(|| rooted.then(|| item.path.clone()))
    }
}

impl<'a> Build<'a> {
    pub(super) fn new(opaque: Opaque<'a>, masks: Shadow, names: Names, shadow: BTreeSet<String>, impls: Impls) -> Self {
        let [before, after] = opaque.sides;
        let scan = Scan::new(before, after);
        let own_derives: BTreeSet<String> = all_items(opaque.sides)
            .filter(|item| item.kind == ItemKind::Fn)
            .flat_map(|item| item.attrs.iter())
            .filter_map(|attr| derive_macro(attr))
            .collect();
        // An `impl` with a macro call in its header that is not a macro of the workspace. The
        // macro can give a different type in a different configuration: the `impl` has the
        // rule of an `impl` under `cfg`.
        let own_macros = opaque.macros.clone();
        Build {
            opaque,
            scan,
            masks,
            own_derives,
            own_macros,
            names,
            shadow,
            impls,
            alias: BTreeSet::new(),
            counts: BTreeMap::new(),
            owners: BTreeSet::new(),
            candidates: Vec::new(),
        }
    }

    /// True for an `impl` with a macro call in its header that is not a macro of the workspace.
    fn by_macro(&self, item: &Item) -> bool {
        item.kind == ItemKind::Impl
            && macro_calls(&item.signature)
                .iter()
                .any(|name| !semilla_core::names::cfg_free_macro(name) && !self.own_macros.contains(name))
    }

    /// True for a root: an item with its own attribute, or an `impl` by a macro.
    fn rooted(&self, item: &Item) -> bool {
        own_cfg(item, &self.masks) || self.by_macro(item)
    }

    /// Applies the rules of the roots of one side.
    pub(super) fn side(&mut self, side: usize, ws: &'a Workspace) {
        let roots: Vec<&Item> = ws.items.values().filter(|item| self.rooted(item)).collect();
        let inner: Vec<String> = ws
            .inner_attrs
            .iter()
            .filter(|(_, (file, attrs))| {
                let _at = crate::cfgcond::at(file);
                selects_any(attrs.iter().filter(|attr| !inner_keeps_items(attr)), false, &|_| false)
            })
            .map(|(module, _)| module.replace('-', "_"))
            .collect();
        let roots = SideRoots { ws, side, roots, inner };
        self.covered(&roots);
        for item in ws.items.values() {
            self.item(&roots, item);
        }
    }

    /// The items below covered conditions only.
    fn covered(&mut self, roots: &SideRoots) {
        let covered_attr = |attrs: &[String]| attrs.iter().any(|attr| matches!(attr_of(attr), Some(Attr::Covered)));
        let covered_at = |file: &str, attrs: &[String]| {
            let _at = crate::cfgcond::at(file);
            covered_attr(attrs)
        };
        let ws = roots.ws;
        let side = roots.side;
        let soft_roots: Vec<&Item> = ws.items.values().filter(|item| covered_at(&item.file, &item.attrs)).collect();
        let soft_inner: Vec<String> = ws
            .inner_attrs
            .iter()
            .filter(|(_, (file, attrs))| covered_at(file, attrs))
            .map(|(module, _)| module.replace('-', "_"))
            .collect();
        let mut hard_paths = BTreeSet::new();
        for item in ws.items.values() {
            if roots.above(item, self.rooted(item)).is_some() {
                hard_paths.insert(plain_path(&item.path));
                continue;
            }
            let inside = |root: &&&Item| {
                let lines = root.file == item.file && root.line_start <= item.line_start && item.line_end <= root.line_end;
                lines || (root.kind == ItemKind::Mod && item.path.starts_with(&format!("{}::", root.path)))
            };
            if soft_roots.iter().any(|root| inside(&root))
                || soft_inner
                    .iter()
                    .any(|module| item.path == *module || item.path.starts_with(&format!("{module}::")))
            {
                self.opaque.covered[side].insert(plain_path(&item.path));
            }
        }
        self.opaque.covered[side].retain(|path| !hard_paths.contains(path));
    }

    /// Applies the rules of one item of a side.
    fn item(&mut self, roots: &SideRoots<'a>, item: &'a Item) {
        let side = roots.side;
        let _at = crate::cfgcond::at(&item.file);
        let name = short(item);
        let root = roots.above(item, self.rooted(item));
        let is_root = self.rooted(item);
        let exempt = roots.exempt_root(item, is_root);
        if let Some(exempt) = &exempt {
            self.opaque.roots[side].insert(item.path.clone(), exempt.clone());
        }
        if item.kind == ItemKind::Fn && root.is_some() {
            self.opaque.selected[side].insert(item.path.clone());
        }
        if item.kind == ItemKind::Impl && root.is_some() {
            self.impl_under_cfg(roots.ws, item, root.as_ref(), exempt.as_ref());
            return;
        }
        // A trait that the configuration selects or fills.
        if item.kind == ItemKind::Trait && (root.is_some() || !self.scan.uses(item).config.is_empty()) {
            self.trait_facts(item);
        }
        if item.kind == ItemKind::Macro && !is_definition(&item.text) {
            self.macro_call(item, &name, is_root);
            return;
        }
        self.derived_traits(item, &name);
        if !is_root && const_default(item) {
            // The default of a `const` parameter is a constant that no body shows. The allow
            // list has only a literal. With a different default, the name is hard.
            self.opaque.add(&name, "a default of a `const` parameter", None, (Place::Any, Form::Any));
            self.opaque.opaque_item(item);
            if item.kind == ItemKind::Type {
                self.alias.insert(name.clone());
            }
        }
        if !is_root {
            if root.is_none() {
                self.source_rule(side, item, &name);
            }
            return;
        }
        self.root_item(roots, item, &name, exempt.as_ref());
    }

    /// An `impl` under `cfg`, or below a root. The text names the attribute with its
    /// condition: the attribute of the `impl`, or of the root above it.
    fn impl_under_cfg(&mut self, ws: &Workspace, item: &Item, root: Option<&String>, exempt: Option<&String>) {
        let selecting = |attrs: &[String]| {
            attrs
                .iter()
                .find(|attr| matches!(attr_of(attr), Some(Attr::Select | Attr::Derive(_))))
                .map(|attr| format!("`{}`", compact(attr).replace('`', "").chars().take(80).collect::<String>()))
        };
        let condition = selecting(&item.attrs)
            .or_else(|| root.and_then(|root| ws.items.get(root)).and_then(|root| selecting(&root.attrs)))
            .unwrap_or_else(|| "`cfg`".to_string());
        let text = if self.by_macro(item) {
            "an `impl` with a macro call in its header".to_string()
        } else {
            format!("an `impl` under {condition}")
        };
        let text = text.as_str();
        self.opaque.facts.some |= self.by_macro(item);
        self.opaque.facts.any |= self.by_macro(item);
        let (head, parts) = &self.impls[&key(item)];
        let own = members(item);
        let Some(of_trait) = &parts.of_trait else {
            // An inherent `impl`: a body gets a member only by its name, with a value or a path
            // of the type.
            let scope = head
                .as_ref()
                .map_or((Place::Any, Form::Any), |head| (Place::Type(head.name().to_string()), Form::Member));
            for (kind, member) in own {
                self.opaque.add(&member, text, exempt.cloned(), scope.clone());
                if kind == "type" {
                    self.alias.insert(member);
                }
            }
            return;
        };
        // A trait `impl`. The names that it can give: its members, and the members of the
        // trait. The coarse rule applies if the code can use the `impl` with no name (a drop,
        // an operator, an associated type or constant, the type of a number with no suffix),
        // or if Semilla does not know the trait. The trait fact: the configuration selects an
        // `impl` of this trait for this type.
        let fact_head = parts.head.clone().filter(|name| {
            parts.parsed && !parts.params.contains(name) && !self.opaque.renames.contains(name) && !self.names.alias_shorts.contains(name)
        });
        self.opaque.facts.of_trait(of_trait, fact_head.as_deref().unwrap_or("*"));
        self.opaque.facts.any |= !parts.parsed || of_trait == "?" || self.opaque.renames.contains(of_trait);
        let mut names: BTreeSet<String> = own.iter().map(|(_, member)| member.clone()).collect();
        let sibling = self.names.shapes.get(&shape(item)).is_some_and(|headers| headers.len() > 1);
        let local: Vec<&Item> = all_items(self.opaque.sides)
            .filter(|other| other.kind == ItemKind::Trait && short(other) == *of_trait)
            .collect();
        // R65.3-6: a trait of another crate (the standard library, a registry crate) gets the
        // coarse rule. The code of that crate can call it with no name in the text of the
        // workspace: an operator (`==` calls `PartialEq::eq`), a format (`{}` calls
        // `Display::fmt`), a drop, a loop, a generic function (`sort` calls `Ord::cmp`). Only
        // a trait of the workspace has each of its uses in the text.
        let mut coarse = !parts.parsed || sibling || local.is_empty() || own.iter().any(|(kind, _)| kind != "fn");
        for (kind, member) in local.iter().flat_map(|other| members(other)) {
            coarse |= kind != "fn";
            names.insert(member);
        }
        match trait_names(of_trait) {
            Some(list) => names.extend(list.iter().map(std::string::ToString::to_string)),
            None => coarse |= local.is_empty(),
        }
        if sibling {
            // A number with no suffix gets its type from the set of the impls.
            self.opaque.add(of_trait, text, None, (Place::Any, Form::Any));
            self.alias.insert(of_trait.clone());
        }
        match (coarse, head) {
            // The foreign rule stops each body with a value of the type.
            (_, Some(Head::Foreign(_))) => {}
            (false, Some(head)) => {
                for member in &names {
                    self.opaque
                        .add(member, text, exempt.cloned(), (Place::Type(head.name().to_string()), Form::Member));
                }
            }
            (true, Some(Head::Local(head))) => {
                self.opaque.opaque_name(head);
                let scopes: Vec<(Place, Form)> = all_items(self.opaque.sides)
                    .filter(|other| matches!(other.kind, ItemKind::Struct | ItemKind::Enum) && short(other) == *head)
                    .map(|other| self.opaque.scope(other))
                    .collect();
                for scope in scopes {
                    self.opaque.add(head, text, exempt.cloned(), scope);
                }
            }
            (true, Some(Head::Std(head))) => {
                self.opaque.heads.insert(head.clone());
                self.opaque.add(head, text, exempt.cloned(), (Place::Any, Form::Any));
            }
            (_, None) => {
                for member in &names {
                    self.opaque.add(member, text, exempt.cloned(), (Place::Any, Form::Any));
                }
                self.alias
                    .extend(own.iter().filter(|(kind, _)| kind == "type").map(|(_, member)| member.clone()));
            }
        }
    }

    /// A trait that the configuration selects or fills. Its bounds are trait facts: `trait Tr:
    /// Sup` gives `T: Sup` to each type parameter with `T: Tr`, and `type It: Sup` gives the
    /// fact to the associated type. No `impl` shows these facts. Semilla follows the bounds
    /// through the traits of the workspace. A bound with a trait that is not of the workspace
    /// has bounds that Semilla does not read.
    fn trait_facts(&mut self, item: &'a Item) {
        self.opaque.facts.some = true;
        self.opaque.facts.any |= macro_calls(&item.text).iter().any(|name| !semilla_core::names::cfg_free_macro(name));
        let mut todo = vec![item];
        let mut seen: BTreeSet<String> = BTreeSet::new();
        while let Some(next) = todo.pop() {
            let Some(bounds) = trait_bounds(&next.text) else {
                self.opaque.facts.any = true;
                continue;
            };
            for bound in bounds {
                let found: Vec<&Item> = all_items(self.opaque.sides)
                    .filter(|other| other.kind == ItemKind::Trait && short(other) == bound)
                    .collect();
                if found.is_empty() || self.opaque.renames.contains(&bound) {
                    self.opaque.facts.any = true;
                } else if seen.insert(bound.clone()) {
                    self.opaque.facts.of_trait(&bound, "*");
                    todo.extend(found);
                }
            }
        }
    }

    /// A macro call that makes items. With a `cfg` in the call or in the macro, the
    /// configuration selects the items. Semilla cannot see each name, so each body of the
    /// module gets no proof.
    fn macro_call(&mut self, item: &Item, name: &str, is_root: bool) {
        let found = self.scan.uses(item);
        if is_root || !found.config.is_empty() {
            self.opaque.facts.some = true;
            self.opaque.facts.any = true;
            self.opaque.globs.insert(plain_path(&module_of(item)));
            let texts = self
                .scan
                .definitions(name)
                .into_iter()
                .map(|item| item.text.as_str())
                .chain([item.text.as_str()]);
            for made in texts.flat_map(made_names) {
                self.opaque.add(&made, "a macro with `cfg` makes it", None, (Place::Any, Form::Any));
                self.alias.insert(made);
            }
        }
    }

    /// A `derive` in a `cfg_attr` adds trait impls.
    fn derived_traits(&mut self, item: &Item, name: &str) {
        for of_trait in derived(item, &self.masks) {
            self.opaque.facts.of_trait(&of_trait, name);
            for member in trait_names(&of_trait).into_iter().flatten() {
                self.opaque
                    .add(member, "a `derive` under `cfg_attr`", None, (Place::Type(name.to_string()), Form::Member));
            }
            // A derive macro of the workspace with the name of a known trait: Semilla does not
            // know the code that it makes.
            if self.own_derives.contains(&of_trait) {
                self.opaque
                    .add(name, "a `derive` of a workspace macro under `cfg_attr`", None, (Place::Any, Form::Any));
                self.opaque.opaque_item(item);
            }
        }
    }

    /// The source rule for an item with no attribute above it.
    fn source_rule(&mut self, side: usize, item: &Item, name: &str) {
        if !matches!(item.kind, ItemKind::Fn | ItemKind::Const | ItemKind::Static) {
            return;
        }
        let found = self.scan.uses(item);
        let first = found.config.iter().chain(found.unseen.iter()).next().cloned();
        match (item.kind, first) {
            (ItemKind::Fn, Some(_)) => {
                self.opaque.selected[side].insert(item.path.clone());
                if let Some(text) = found.config.iter().next() {
                    self.opaque
                        .soft
                        .insert(name.to_string(), format!("`{name}` (`{}`)", text.replace('`', "")));
                }
            }
            (_, Some(text)) => {
                let scope = self.opaque.scope(item);
                self.opaque.add(name, &format!("`{}`", text.replace('`', "")), None, scope);
            }
            _ => {}
        }
    }
}
