//! [R112.2-1] The front end record of the compiler (design 112): the reader and the index of
//! the names.
//!
//! The driver writes one record for each compiled unit at the end of the front end of the crate
//! (R112.1-1): the items, the names that each module exports, the items that a false `cfg`
//! removes, and the macro calls. [`FrontIndex`] joins the records of the units of one tree, and
//! looks a path as a user writes it up in the tables of the compiler. The index copies no rule
//! of the language: the compiler resolved each `use` line, glob import, and re-export, and the
//! index only follows the tables.

use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;

/// [R112.2-1] The words of a name that waits for the record of the compiler. A statement whose
/// cause has them has the result "waits for the front end": it is not false, and it does not
/// reject a step (R112.2-5).
pub const WAITS: &str = "waits for the front end";

/// [R112.2-1] The cause of a tree whose build gives no front end record.
pub const NO_RECORD: &str = "the build gives no front end record of the compiler (a record of an earlier driver, or an error of the driver)";

/// [R112.2-5] True for the cause of a statement whose name waits for the record of the compiler.
#[must_use]
pub fn waits(cause: &str) -> bool {
    cause.contains(WAITS)
}

/// The record of one unit, in the form of the driver.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
pub struct Record {
    #[serde(default)]
    pub v: u32,
    /// The files of the places of `off`.
    #[serde(default)]
    pub f: Vec<String>,
    #[serde(default)]
    pub items: Vec<RecordItem>,
    #[serde(default)]
    pub names: Vec<RecordName>,
    #[serde(default)]
    pub off: Vec<RecordOff>,
    /// [R112.2-8] The meaning of each name of the source, in the form of the name record.
    /// `None`: a record of an earlier driver.
    #[serde(default)]
    pub paths: Option<crate::namerec::Record>,
}

/// One item of a record (see the driver, `front.rs`).
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
pub struct RecordItem {
    pub p: String,
    #[serde(default)]
    pub k: String,
    #[serde(default)]
    pub s: (String, usize, usize),
    #[serde(default)]
    pub m: Option<(String, String, bool)>,
    #[serde(default)]
    pub i: Option<(String, String, String)>,
    /// [R126-2] The condition of each true `cfg` of the item. `None`: no such `cfg`, or a
    /// record of an earlier driver.
    #[serde(default)]
    pub c: Option<String>,
}

/// One name that a module exports.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
pub struct RecordName {
    pub m: String,
    pub n: String,
    #[serde(default)]
    pub s: String,
    pub p: String,
    /// How the module has the name: `d` a definition, `u` a `use` line, `g` a glob import, `e`
    /// an `extern crate` line, `m` a macro export.
    #[serde(default)]
    pub w: String,
    /// [R114-6] The visibility of the name: `pub`, or the def path of the module that it is
    /// restricted to. `None` in a record of an earlier driver.
    #[serde(default)]
    pub v: Option<String>,
    /// [R114-6] The place of the import that gives the name in this module.
    #[serde(default)]
    pub u: Option<(String, usize, usize)>,
}

/// [R114-6] One name that a module of a library exports, as the resolver gives it.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Export {
    pub name: String,
    /// The namespace: `t`, `v`, or `m`.
    pub space: String,
    /// The def path of the item.
    pub path: String,
    /// True for a name of a glob import.
    pub glob: bool,
    /// True for a name of an import (a `use` line, a glob import, an `extern crate` line).
    pub import: bool,
    /// True when the visibility of the name is `pub`; `None` in a record of an earlier driver.
    pub public: Option<bool>,
    /// The file and the line of the import that gives the name.
    pub at: Option<(String, usize)>,
}

/// One item that a false `cfg` removes.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
pub struct RecordOff {
    pub m: String,
    pub n: String,
    /// The place of the condition: the index of its file in `f`, the start, and the end (bytes).
    #[serde(default)]
    pub r: [i64; 3],
    #[serde(default)]
    pub c: String,
}

impl Record {
    /// The record of the text of a file of the driver (`{"front": …}`). `None`: the text is no
    /// record.
    #[must_use]
    pub fn parse(text: &str) -> Option<Record> {
        #[derive(Deserialize)]
        struct File {
            front: Record,
        }
        serde_json::from_str::<File>(text).ok().map(|file| file.front)
    }
}

/// One item of the index.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FrontItem {
    /// The def path of the compiler, with its disambiguators (`k::{impl#0}::m`).
    pub path: String,
    pub kind: String,
    /// The place of the item in the source: for an item from a macro call, the place of the
    /// outermost call.
    pub file: String,
    pub line: usize,
    /// The macro that makes the item, or `None` for an item of the source.
    pub made_by: Option<String>,
    /// [R126-2] The condition of each true `cfg` of the item, as the compiler gives it.
    pub cfg: Option<String>,
}

impl FrontItem {
    /// The last name of the def path, with no disambiguator (`t#1` gives `t`).
    #[must_use]
    pub fn name(&self) -> &str {
        let last = self.path.rsplit("::").next().unwrap_or_default();
        last.split('#').next().unwrap_or_default()
    }
}

/// An item that a false `cfg` removes: the text of the condition, and the place of the
/// condition in the source (the file and the byte offset of its start).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OffItem {
    pub name: String,
    pub cfg: String,
    pub file: String,
    pub start: usize,
}

/// The head of an impl: its path, its self type, and its trait.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Head {
    path: String,
    trait_path: String,
    written: String,
}

/// [R126-2] The definitions of a name that has more than one definition in one unit: the item
/// that the unit compiles, and each definition that a false `cfg` removes in each unit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Definitions<'a> {
    /// The items of the name that the record has (one for each place).
    pub compiled: Vec<&'a FrontItem>,
    /// The definitions that a false `cfg` removes, in the order of the record.
    pub off: &'a [OffItem],
}

/// The answer of the index for a written path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Lookup<'a> {
    /// One item.
    Item(&'a FrontItem),
    /// More than one item: the path is not one name.
    Many(Vec<&'a FrontItem>),
    /// An item of a dependency (its def path): no item of the tree.
    Outside(String),
    /// A false `cfg` removes the item in each unit: the condition and its place.
    Off(&'a OffItem),
    /// No such name: the nearest names of the module or the type, as full paths.
    Missing(Vec<String>),
}

/// The index of the front end records of the units of one tree.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FrontIndex {
    /// The items by def path. One def path in two units with one place (the library and its
    /// test unit) is one item; with two places (a library and a binary with one crate name), it
    /// is two items.
    items: BTreeMap<String, Vec<FrontItem>>,
    /// The item paths of each name of each module, by namespace (`t`, `v`, `m`).
    names: BTreeMap<(String, String), BTreeSet<(String, String)>>,
    /// The impls of each self type form.
    impls: BTreeMap<String, Vec<Head>>,
    /// The condition of each item that a false `cfg` removes in a unit, by module and name (one
    /// entry for each place of a condition).
    off: BTreeMap<(String, String), Vec<OffItem>>,
    /// The crate root modules.
    crates: BTreeSet<String>,
    /// [R112.2-8] The names of the source of the units, when each record has them.
    pub early: Option<Box<crate::frontnames::EarlyNames>>,
    /// [R114-6] The names that each module of a unit of a library exports.
    exports: BTreeMap<String, BTreeSet<Export>>,
    /// [R121-2] Each module and name with two definitions in one unit: the unit compiles one,
    /// and a false `cfg` removes the other one.
    twins: BTreeSet<(String, String)>,
}

/// [R112.2-1] The front end record of one tree in a check of a step.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FrontState {
    /// The index of the records of the units of the tree.
    Index(FrontIndex),
    /// The build of the tree has not run yet (the fast run, the map of pass A before the
    /// build): a name that needs the record waits for the front end.
    Waits,
    /// The build ran and gives no record (a record of an earlier driver, an error of the
    /// driver): the cause. Pass A uses the resolver of the item tree, with a note.
    Gap(String),
}

/// The highest count of the nearest names in an answer.
const NEAREST: usize = 3;

impl FrontIndex {
    /// The index of the records of the units of one tree, each one a unit of a library.
    pub fn new<'a>(records: impl IntoIterator<Item = &'a Record>) -> FrontIndex {
        FrontIndex::of_units(records.into_iter().map(|record| ("", record)))
    }

    /// The index of the records of the units of one tree, each one with the target of its unit
    /// (`<crate>.<kind>.<hash>`; an empty target is a library).
    pub fn of_units<'a>(records: impl IntoIterator<Item = (&'a str, &'a Record)>) -> FrontIndex {
        let mut index = FrontIndex::default();
        let records: Vec<(&str, &Record)> = records.into_iter().collect();
        for (target, record) in &records {
            index.add(record);
            if target.is_empty() || crate::namerec::library_unit(target) {
                index.add_exports(record);
            }
        }
        index.early = crate::frontnames::EarlyNames::new(records.iter().map(|(_, record)| record.paths.as_ref())).map(Box::new);
        index
    }

    /// [R114-6] Adds the names that the modules of a unit of a library export.
    fn add_exports(&mut self, record: &Record) {
        for name in &record.names {
            self.exports.entry(name.m.clone()).or_default().insert(Export {
                name: name.n.clone(),
                space: name.s.clone(),
                path: name.p.clone(),
                glob: name.w == "g",
                import: matches!(name.w.as_str(), "u" | "g" | "e"),
                public: name.v.as_ref().map(|v| v == "pub"),
                at: name.u.as_ref().map(|(file, line, _)| (file.clone(), *line)),
            });
        }
    }

    /// [R114-6] The names that a module of a library exports, by the resolver.
    pub fn exports(&self, module: &str) -> impl Iterator<Item = &Export> {
        self.exports.get(module).into_iter().flatten()
    }

    fn add(&mut self, record: &Record) {
        record.items.iter().for_each(|item| self.add_item(item));
        for name in &record.names {
            self.crates.extend(name.m.split("::").next().map(str::to_string));
            self.names
                .entry((name.m.clone(), name.n.clone()))
                .or_default()
                .insert((name.s.clone(), name.p.clone()));
        }
        for off in &record.off {
            if record.names.iter().any(|name| name.m == off.m && name.n == off.n && name.w == "d") {
                self.twins.insert((off.m.clone(), off.n.clone()));
            }
            let file = usize::try_from(off.r[0])
                .ok()
                .and_then(|at| record.f.get(at))
                .cloned()
                .unwrap_or_default();
            let item = OffItem {
                name: off.n.clone(),
                cfg: off.c.clone(),
                file,
                start: usize::try_from(off.r[1]).unwrap_or_default(),
            };
            let known = self.off.entry((off.m.clone(), off.n.clone())).or_default();
            if !known.contains(&item) {
                known.push(item);
            }
        }
    }

    fn add_item(&mut self, item: &RecordItem) {
        let own = FrontItem {
            path: item.p.clone(),
            kind: item.k.clone(),
            file: item.s.0.clone(),
            line: item.s.1,
            made_by: item.m.as_ref().map(|(name, _, _)| name.clone()),
            cfg: item.c.clone(),
        };
        if let Some((self_type, trait_path, written)) = &item.i {
            let heads = self.impls.entry(self_type.clone()).or_default();
            if !heads.iter().any(|head| head.path == item.p) {
                heads.push(Head {
                    path: item.p.clone(),
                    trait_path: trait_path.clone(),
                    written: written.clone(),
                });
            }
        }
        let known = self.items.entry(item.p.clone()).or_default();
        if !known.iter().any(|other| other.file == own.file && other.line == own.line) {
            known.push(own);
        }
    }

    /// True when the index has no item (a record of no unit).
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.items.is_empty() && self.names.is_empty()
    }

    /// [R112.2-1] The item that a path as a user writes it names: a path from a crate root
    /// (`k::a::B`, also through a `use` line, a glob import, or a re-export), an associated
    /// item of a type or a trait (`k::B::m`), or a qualified path (`<k::B as k::Tr>::m`, with a
    /// type hole `T` or `&T`). The path has no facade of a version and no generic arguments.
    #[must_use]
    pub fn resolve(&self, written: &str) -> Lookup<'_> {
        let written = written.trim();
        if let Some(inner) = written.strip_prefix('<') {
            return self.qualified(inner);
        }
        let segments: Vec<&str> = written.split("::").map(str::trim).collect();
        let Some((first, rest)) = segments.split_first() else {
            return Lookup::Missing(Vec::new());
        };
        if !self.crates.contains(*first) {
            return Lookup::Missing(Vec::new());
        }
        let start = Lookup::Missing(vec![(*first).to_string()]);
        rest.iter()
            .enumerate()
            .try_fold((first.to_string(), start), |(path, _), (at, name)| {
                let found = self.child(&path, name, at + 1 == rest.len());
                match &found {
                    Lookup::Item(item) => Ok((item.path.clone(), found)),
                    _ => Err(found),
                }
            })
            .map_or_else(|found| found, |(_, found)| found)
    }

    /// The child `name` of the module or the type `parent`. A segment that is not the last
    /// names a type or a module (the type namespace); the last segment takes the type
    /// namespace, then the value namespace, then the macro namespace.
    fn child(&self, parent: &str, name: &str, last: bool) -> Lookup<'_> {
        let kind = self.items.get(parent).and_then(|items| items.first()).map(|item| item.kind.as_str());
        if kind.is_some_and(|kind| kind != "module") {
            return self.associated(parent, name);
        }
        let key = (parent.to_string(), name.to_string());
        let Some(found) = self.names.get(&key) else {
            if let Some(off) = self.off.get(&key).and_then(|found| found.first()).or_else(|| self.off_twin(parent)) {
                return Lookup::Off(off);
            }
            return Lookup::Missing(self.nearest_names(parent, name));
        };
        let spaces: &[&str] = if last { &["t", "v", "m"] } else { &["t"] };
        let Some(paths) = spaces.iter().find_map(|space| {
            let paths: Vec<&str> = found.iter().filter(|(own, _)| own == space).map(|(_, path)| path.as_str()).collect();
            (!paths.is_empty()).then_some(paths)
        }) else {
            return Lookup::Missing(self.nearest_names(parent, name));
        };
        self.one_of(&paths)
    }

    /// [R121-2] The second definition of the module `parent` that a false `cfg` removes in each
    /// unit (`#[cfg(feature = "f")] mod m` next to `#[cfg(not(feature = "f"))] mod m`): a name
    /// that the module of the unit does not have can be in that code, which the compiler did
    /// not see. `None`: the module has no such definition.
    fn off_twin(&self, parent: &str) -> Option<&OffItem> {
        let (module, name) = parent.rsplit_once("::")?;
        let key = (module.to_string(), name.to_string());
        self.twins
            .contains(&key)
            .then(|| self.off.get(&key))
            .flatten()
            .and_then(|found| found.first())
    }

    /// [R126-2] Each definition that a false `cfg` removes at the place of the name of `off`
    /// (the definitions of one module and name, in the order of the record).
    #[must_use]
    pub fn off_definitions<'a>(&'a self, off: &'a OffItem) -> &'a [OffItem] {
        self.off
            .values()
            .find(|list| list.contains(off))
            .map_or(std::slice::from_ref(off), Vec::as_slice)
    }

    /// [R126-2] The definitions of the item `name` of the module `module` when one unit has
    /// more than one definition of it: the item of the record and each definition that a false
    /// `cfg` removes. `None`: the name has one definition.
    #[must_use]
    pub fn definitions(&self, module: &str, name: &str) -> Option<Definitions<'_>> {
        let key = (module.to_string(), name.to_string());
        if !self.twins.contains(&key) {
            return None;
        }
        Some(Definitions {
            compiled: self
                .items
                .get(&format!("{module}::{name}"))
                .map_or_default(|items| items.iter().collect()),
            off: self.off.get(&key).map_or(&[][..], Vec::as_slice),
        })
    }

    /// The answer for the item paths of one name.
    fn one_of(&self, paths: &[&str]) -> Lookup<'_> {
        let items: Vec<&FrontItem> = paths.iter().filter_map(|path| self.items.get(*path)).flatten().collect();
        match items.as_slice() {
            [] => paths
                .first()
                .map_or_else(|| Lookup::Missing(Vec::new()), |path| Lookup::Outside((*path).to_string())),
            [one] => Lookup::Item(one),
            _ => Lookup::Many(items),
        }
    }

    /// The associated item `name` of the type or the trait `parent`: an item of the trait, or of
    /// the impls of the type. An inherent impl comes before a trait impl, as in the compiler.
    fn associated(&self, parent: &str, name: &str) -> Lookup<'_> {
        let own = format!("{parent}::{name}");
        if self.items.contains_key(&own) {
            return self.one_of(&[own.as_str()]);
        }
        let heads = self.impls.get(parent).map_or(&[][..], Vec::as_slice);
        let paths = |inherent: bool| -> Vec<String> {
            heads
                .iter()
                .filter(|head| head.trait_path.is_empty() == inherent)
                .map(|head| format!("{}::{name}", head.path))
                .filter(|path| self.items.contains_key(path))
                .collect()
        };
        let found = [paths(true), paths(false)].into_iter().find(|paths| !paths.is_empty());
        match found {
            Some(paths) => self.one_of(&paths.iter().map(String::as_str).collect::<Vec<_>>()),
            None => Lookup::Missing(self.nearest_associated(parent, heads, name)),
        }
    }

    /// The item of a qualified path `<TYPE as TRAIT>::NAME` (the text after `<`): the item
    /// `NAME` of the impl of the trait for the type. A type that the index does not have and
    /// that is one name is a type hole: it fits an impl for a type parameter.
    fn qualified(&self, inner: &str) -> Lookup<'_> {
        let Some((pair, name)) = inner.split_once(">::") else {
            return Lookup::Missing(Vec::new());
        };
        let Some((type_text, trait_text)) = pair.split_once(" as ") else {
            return Lookup::Missing(Vec::new());
        };
        let form = self.type_form(type_text.trim());
        let trait_text = trait_text.trim();
        let trait_path = match self.resolve(trait_text) {
            Lookup::Item(item) => item.path.clone(),
            Lookup::Outside(path) => path,
            _ => String::new(),
        };
        let last = |path: &str| path.rsplit("::").next().unwrap_or_default().to_string();
        // [R111.8-6] "The same trait" is the same definition path. The written text of the impl
        // matches the text of a statement. Only a trait text that does not resolve (a path of
        // the standard library, a short name) matches by its last name (a tie gives more than
        // one item).
        let by_name = trait_path.is_empty();
        let heads = self.impls.get(&form).map_or(&[][..], Vec::as_slice);
        let paths: Vec<String> = heads
            .iter()
            .filter(|head| {
                !head.trait_path.is_empty()
                    && (head.trait_path == trait_path || head.written == trait_text || by_name && last(&head.trait_path) == last(trait_text))
            })
            .map(|head| format!("{}::{}", head.path, name.trim()))
            .filter(|path| self.items.contains_key(path))
            .collect();
        if paths.is_empty() {
            return Lookup::Missing(self.nearest_associated(type_text.trim(), heads, name.trim()));
        }
        self.one_of(&paths.iter().map(String::as_str).collect::<Vec<_>>())
    }

    /// The form of a written self type, as the driver writes the self type of an impl: the def
    /// path of a type, `&` and the inner form for a reference, `_` for a type hole.
    fn type_form(&self, text: &str) -> String {
        if let Some(inner) = text.strip_prefix('&') {
            let inner = inner.trim_start().strip_prefix("mut ").unwrap_or(inner).trim();
            return format!("&{}", self.type_form(inner));
        }
        match self.resolve(text) {
            Lookup::Item(item) => item.path.clone(),
            _ if !text.contains("::") => "_".to_string(),
            _ => text.to_string(),
        }
    }

    /// The nearest names of a module: the names that start with the first two letters of
    /// `name` or that hold it.
    fn nearest_names(&self, module: &str, name: &str) -> Vec<String> {
        let start: String = name.chars().take(2).collect();
        let from = (module.to_string(), String::new());
        self.names
            .range(from..)
            .take_while(|((own, _), _)| own == module)
            .map(|((_, other), _)| other)
            .filter(|other| other.starts_with(&start) || other.contains(name))
            .filter(|other| !other.contains(['{', '#']))
            .take(NEAREST)
            .map(|other| format!("{module}::{other}"))
            .collect()
    }

    /// The nearest names of the associated items of the impls `heads`, as source paths: the
    /// written type `parent` and the name (no def path of an impl).
    fn nearest_associated(&self, parent: &str, heads: &[Head], name: &str) -> Vec<String> {
        let start: String = name.chars().take(2).collect();
        let found: BTreeSet<String> = heads
            .iter()
            .flat_map(|head| {
                let prefix = format!("{}::", head.path);
                self.items
                    .range(prefix.clone()..)
                    .take_while(move |(path, _)| path.starts_with(&prefix))
                    .filter_map(|(path, _)| path.rsplit("::").next().map(str::to_string))
            })
            .filter(|own| own.starts_with(&start) || own.contains(name))
            .collect();
        found.into_iter().take(NEAREST).map(|own| format!("{parent}::{own}")).collect()
    }
}

#[cfg(test)]
#[path = "front_tests.rs"]
mod tests;
