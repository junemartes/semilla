//! The set-up of `Opaque::new`: the empty value, the index of the items, the root modules, the
//! names of each kind, the self type of each `impl`, and the calm enums.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};

use ast::HasGenericParams;
use semilla_syntax::rs::{AstNode, ast};
use semilla_syntax::{Item, ItemKind, Workspace};

use super::roots::Build;
use super::{
    Facts, Form, Head, ImplParts, NUMERIC, Opaque, Place, STD_TYPES, Shadow, WORDS, field_types, fields_of, glob_sources, header, idents, impl_parts,
    is_definition, last_name, macro_calls, module_of, plain, plain_data, plain_path, segments, selects, short, use_leaves, words,
};

/// The self type and the parts of each `impl`, by the address of the item.
pub(super) type Impls = HashMap<usize, (Option<Head>, ImplParts)>;

/// The address of an item: the key of `Impls`.
pub(super) fn key(item: &Item) -> usize {
    std::ptr::from_ref::<Item>(item) as usize
}

/// Each item of the two sides, the items before the step first.
pub(super) fn all_items(sides: [&Workspace; 2]) -> impl Iterator<Item = &Item> {
    sides.into_iter().flat_map(|ws| ws.items.values())
}

/// The words of the header of an `impl`, with `_` for each number type: the `impl` items with
/// one shape differ only by a number type.
pub(super) fn shape(item: &Item) -> String {
    words(&header(item))
        .into_iter()
        .map(|word| if NUMERIC.contains(&word) { "_" } else { word })
        .collect::<Vec<_>>()
        .join(" ")
}

/// The imports, the names of each kind, and the types with a `Drop` impl, of the two sides.
#[derive(Default)]
pub(super) struct Names {
    /// The short name of each item.
    pub(super) all: BTreeSet<String>,
    /// The leaves of each import.
    pub(super) leaves_all: BTreeSet<String>,
    /// The leaves of the imports of each module.
    pub(super) leaves_in: BTreeMap<String, BTreeSet<String>>,
    /// The short name and the path of each type alias.
    pub(super) alias_shorts: BTreeSet<String>,
    pub(super) alias_paths: BTreeSet<String>,
    /// The modules of each type alias, by its short name.
    pub(super) alias_in: BTreeMap<String, BTreeSet<String>>,
    /// The modules with a macro call in the place of an item.
    pub(super) calls_in: BTreeSet<String>,
    pub(super) droppers: BTreeSet<String>,
    /// The headers of the `impl` items of each shape (`shape`).
    pub(super) shapes: BTreeMap<String, BTreeSet<String>>,
}

impl<'a> Opaque<'a> {
    pub(crate) fn new(before: &'a Workspace, after: &'a Workspace) -> Opaque<'a> {
        let masks = Shadow::of(before, after);
        let mut opaque = Opaque::empty([before, after], masks.clone());
        opaque.index_items();
        opaque.root_modules();
        let names = opaque.scan_names();
        // The names that the workspace can give a different meaning.
        let shadow: BTreeSet<String> = names.all.iter().chain(&names.leaves_all).chain(&opaque.renames).cloned().collect();
        let impls = opaque.impl_heads(&names, &shadow);
        let calm = opaque.calm_enums(&names, &shadow);
        let mut build = Build::new(opaque, masks, names, shadow, impls);
        for (side, ws) in [before, after].into_iter().enumerate() {
            build.side(side, ws);
        }
        build.finish(&calm)
    }

    /// The value with no name and no fact.
    fn empty(sides: [&'a Workspace; 2], shadow: Shadow) -> Opaque<'a> {
        Opaque {
            sides,
            hard: BTreeMap::new(),
            soft: BTreeMap::new(),
            types: BTreeSet::new(),
            type_names: BTreeSet::new(),
            hold: BTreeSet::new(),
            hold_names: BTreeSet::new(),
            heads: BTreeSet::new(),
            defined: BTreeSet::new(),
            globs: BTreeSet::new(),
            facts: Facts::default(),
            selected: Default::default(),
            exempt: BTreeSet::new(),
            node_text: BTreeMap::new(),
            roots: Default::default(),
            modules: BTreeSet::new(),
            glob_from: BTreeMap::new(),
            glob_pub: BTreeMap::new(),
            renames: BTreeSet::new(),
            shadow,
            macros: BTreeSet::new(),
            macro_words: BTreeMap::new(),
            wide: RefCell::new(HashMap::new()),
            expanded: RefCell::default(),
            member_scope: BTreeMap::new(),
            traits: BTreeSet::new(),
            toks: RefCell::new(HashMap::new()),
            memo: RefCell::new(BTreeMap::new()),
            layouts: RefCell::default(),
            aliases: RefCell::default(),
            entries: RefCell::default(),
            type_uses: RefCell::default(),
            cfg_uses: RefCell::default(),
            stop_uses: RefCell::default(),
            part_causes: RefCell::default(),
            noted: RefCell::default(),
            named: RefCell::default(),
            covered: Default::default(),
        }
    }

    /// The modules, the types, the traits, and the macros.
    fn index_items(&mut self) {
        for item in all_items(self.sides) {
            let path = plain_path(&item.path);
            self.modules.insert(segments(&path)[0].to_string());
            match item.kind {
                ItemKind::Mod => drop(self.modules.insert(path)),
                ItemKind::Struct | ItemKind::Enum => drop(self.defined.insert(path)),
                ItemKind::Trait => drop(self.traits.insert(path)),
                ItemKind::Macro if is_definition(&item.text) => {
                    self.macros.insert(short(item));
                    let (words, calls) = self.macro_words.entry(short(item)).or_default();
                    words.extend(idents(&item.text).map(str::to_string));
                    calls.extend(macro_calls(&item.text));
                }
                _ => {}
            }
        }
    }

    /// The root of a file of a different target (a test, an example) has no `mod` item. A path
    /// above an item with no item of its own is such a root: it is a module. The owner of the
    /// members of an `impl` is not a module.
    fn root_modules(&mut self) {
        let mut paths: BTreeSet<String> = all_items(self.sides).map(|item| plain_path(&item.path)).collect();
        for item in all_items(self.sides).filter(|item| item.kind == ItemKind::Impl) {
            let last = segments(&item.path).last().copied().unwrap_or("");
            paths.insert(format!(
                "{}::{}",
                plain_path(&module_of(item)),
                plain(last).trim_start_matches("impl ").trim()
            ));
        }
        for path in &paths {
            let parts = segments(path);
            for count in 2..parts.len() {
                let prefix = parts[..count].join("::");
                if self.modules.contains(&prefix) {
                    continue;
                }
                if paths.contains(&prefix) {
                    break;
                }
                self.modules.insert(prefix);
            }
        }
    }

    /// The imports, the names of each kind, and the types with a `Drop` impl. The renames and
    /// the glob imports go into the value.
    fn scan_names(&mut self) -> Names {
        let mut names = Names::default();
        for item in all_items(self.sides) {
            names.all.insert(short(item));
            if item.kind == ItemKind::Macro && !is_definition(&item.text) {
                names.calls_in.insert(self.module(&item.path));
            }
            match item.kind {
                ItemKind::Use | ItemKind::Other => {
                    let text: Vec<&str> = idents(&item.text).collect();
                    self.renames
                        .extend(text.windows(2).filter(|pair| pair[0] == "as").map(|pair| pair[1].to_string()));
                    if item.kind == ItemKind::Use {
                        let module = self.module(&item.path);
                        let (leaves, _) = use_leaves(&item.text);
                        names.leaves_in.entry(module.clone()).or_default().extend(leaves.iter().cloned());
                        names.leaves_all.extend(leaves);
                        let sources = glob_sources(&item.text);
                        if !sources.is_empty() {
                            // A text that does not parse: not private (the safe side).
                            let private = semilla_syntax::rs::parse_use(&item.text).is_some_and(|parsed| parsed.vis.is_empty());
                            if !private {
                                self.glob_pub.entry(module.clone()).or_default().extend(sources.iter().cloned());
                            }
                            self.glob_from.entry(module).or_default().extend(sources);
                        }
                    }
                }
                ItemKind::Type => {
                    names.alias_shorts.insert(short(item));
                    names.alias_paths.insert(plain_path(&item.path));
                    names.alias_in.entry(short(item)).or_default().insert(self.module(&item.path));
                }
                ItemKind::Impl => {
                    let text = header(item);
                    if idents(&text).any(|word| word == "Drop") {
                        names.droppers.extend(idents(&text).map(str::to_string));
                    }
                    names.shapes.entry(shape(item)).or_default().insert(text);
                }
                _ => {}
            }
        }
        names
    }

    /// The self type of each `impl`, and the scope of the members of each owner.
    fn impl_heads(&mut self, names: &Names, shadow: &BTreeSet<String>) -> Impls {
        let mut impls: Impls = HashMap::new();
        for item in all_items(self.sides).filter(|item| item.kind == ItemKind::Impl) {
            let parts = impl_parts(item);
            let local = |name: &str| self.defined.iter().any(|path| last_name(path) == name) && !names.alias_shorts.contains(name);
            // A name with no path means an item of the module, an import of the module, or
            // a name of a glob import. An alias that the module cannot see cannot be the
            // self type. An import with the name can bring the alias, and a macro call can
            // make the alias: the safe side.
            let local_here = |name: &str| {
                let seen = self.visible(&self.module(&item.path));
                self.defined.iter().any(|path| last_name(path) == name)
                    && seen.is_some_and(|seen| {
                        !seen.iter().any(|module| {
                            names.calls_in.contains(module)
                                || names.alias_in.get(name).is_some_and(|found| found.contains(module))
                                || names.leaves_in.get(module).is_some_and(|leaves| leaves.contains(name))
                        })
                    })
            };
            let standard = |name: &str| STD_TYPES.contains(&name) && !shadow.contains(name);
            let head = parts
                .head
                .clone()
                .filter(|name| parts.parsed && !parts.params.contains(name) && !WORDS.contains(&name.as_str()) && !self.renames.contains(name))
                .and_then(|name| match parts.qualified.as_deref() {
                    None => {
                        let here = format!("{}::{name}", plain_path(&module_of(item)));
                        if (self.defined.contains(&here) && !names.alias_paths.contains(&here)) || local(&name) || local_here(&name) {
                            Some(Head::Local(name))
                        } else {
                            standard(&name).then_some(Head::Std(name))
                        }
                    }
                    Some("std" | "core" | "alloc") => {
                        (standard(&name) && !shadow.contains(parts.qualified.as_deref().unwrap_or(""))).then_some(Head::Std(name))
                    }
                    Some(first)
                        if ["crate", "self", "super"].contains(&first)
                            || self.modules.iter().any(|module| module.rsplit("::").next() == Some(first)) =>
                    {
                        local(&name).then_some(Head::Local(name))
                    }
                    // The first segment can only be a crate outside the workspace.
                    Some(first) => (!shadow.contains(first)).then_some(Head::Foreign(name)),
                });
            // The scope of the members.
            let last = segments(&item.path).last().copied().unwrap_or("");
            let owner = format!("{}::{}", plain_path(&module_of(item)), plain(last).trim_start_matches("impl ").trim());
            let scope = match &head {
                Some(head) => (Place::Type(head.name().to_string()), Form::Member),
                None => (Place::Any, Form::Any),
            };
            let entry = self.member_scope.entry(owner).or_insert_with(|| scope.clone());
            if *entry != scope {
                *entry = (Place::Any, Form::Any);
            }
            impls.insert(key(item), (head, parts));
        }
        impls
    }

    /// The enums with no drop code and with a value in each configuration.
    fn calm_enums(&self, names: &Names, shadow: &BTreeSet<String>) -> BTreeSet<String> {
        let empty = BTreeSet::new();
        let mut calm: BTreeSet<String> = BTreeSet::new();
        let mut not_calm: BTreeSet<String> = BTreeSet::new();
        for item in all_items(self.sides).filter(|item| {
            matches!(
                item.kind,
                ItemKind::Struct | ItemKind::Enum | ItemKind::Type | ItemKind::Other | ItemKind::Trait
            )
        }) {
            let _at = crate::cfgcond::at(&item.file);
            let good = item.kind == ItemKind::Enum
                && !names.droppers.contains(&short(item))
                && fields_of(item).is_some_and(|(fields, count, _)| count >= 1 && fields.iter().all(|(_, ty)| plain_data(ty, &empty, shadow)))
                && matches!(semilla_syntax::rs::parse_item(&item.text), Some(ast::Item::Enum(value)) if {
                    let plain_variant = |variant: &ast::Variant| !selects(variant.syntax()) && field_types(variant.field_list()).iter().all(|(field, _)| !selects(field));
                    value.generic_param_list().is_none_or(|list| list.generic_params().next().is_none()) && value.variant_list().is_some_and(|list| list.variants().any(|variant| plain_variant(&variant)))
                });
            if good { &mut calm } else { &mut not_calm }.insert(short(item));
        }
        calm.retain(|name| !not_calm.contains(name) && !names.leaves_all.contains(name) && !self.renames.contains(name));
        calm
    }
}
