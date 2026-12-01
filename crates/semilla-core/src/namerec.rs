//! The name record of the compiler (batch 11b, design 70).
//!
//! The driver of Semilla writes one record for each compiled unit (R70.1-1): each definition of
//! the crate with its place, its effective visibility, its `unsafe` state, and its `cfg` state;
//! each name of the source with the definition that the compiler resolves; each `unsafe` block;
//! and each `cfg` and `cfg_attr` attribute that the compiler evaluated. [`NameIndex`] joins the
//! records of the units of one tree. The text and the syntax tree only find the place of an
//! edit: a byte range of a file joins the place to the data of the compiler.

use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;

/// The record of one unit, in the form of the driver.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
pub struct Record {
    #[serde(default)]
    pub f: Vec<String>,
    #[serde(default)]
    pub d: Vec<RecordDef>,
    #[serde(default)]
    pub p: Vec<[i64; 4]>,
    #[serde(default)]
    pub u: Vec<[i64; 3]>,
    #[serde(default)]
    pub c: Vec<RecordCfg>,
    /// [R114-9] The index in `d` of the entry function of the crate (`entry_fn` of the
    /// compiler), when the crate has one.
    #[serde(default)]
    pub e: Option<usize>,
    /// [R123-7] The place of each lint level attribute (`AttributeKind::LintCheck` of the
    /// compiler).
    #[serde(default)]
    pub l: Vec<[i64; 3]>,
    /// [R123-8] Each name that a `use` item gives: the file, the place of the item, the place
    /// of the name, and the index of its definition in `d`.
    #[serde(default)]
    pub g: Vec<[i64; 7]>,
}

/// One definition of a record (see the driver, `names.rs`).
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
pub struct RecordDef {
    #[serde(default)]
    pub p: String,
    #[serde(default)]
    pub n: String,
    #[serde(default)]
    pub k: String,
    #[serde(default)]
    pub s: Option<[i64; 3]>,
    #[serde(default)]
    pub i: Option<[i64; 3]>,
    #[serde(default)]
    pub v: String,
    #[serde(default)]
    pub u: bool,
    #[serde(default)]
    pub c: bool,
    #[serde(default)]
    pub t: Option<String>,
    #[serde(default)]
    pub r: Option<usize>,
    #[serde(default)]
    pub o: bool,
    #[serde(default)]
    pub h: Vec<String>,
    /// [R120.7-1] The type of a `const` or a `static`, by the compiler.
    #[serde(default)]
    pub y: Option<String>,
    /// [R122-1] An impl: the bounds of its head, by the compiler.
    #[serde(default)]
    pub b: Option<String>,
}

/// One `cfg` or `cfg_attr` attribute of a record.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
pub struct RecordCfg {
    pub r: [i64; 3],
    #[serde(default)]
    pub v: bool,
    #[serde(default)]
    pub k: String,
    #[serde(default)]
    pub t: String,
    #[serde(default)]
    pub s: String,
}

/// A definition of the index.
// Each bool is an independent fact of the definition from the record.
#[allow(clippy::struct_excessive_bools)]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Def {
    /// The def path of the compiler, with the crate name first.
    pub path: String,
    pub name: String,
    pub kind: String,
    /// The file and the byte range of the definition, and of its name.
    pub file: Option<String>,
    pub span: Option<(usize, usize)>,
    pub ident: Option<(usize, usize)>,
    /// True if a different crate can use the definition, in a unit of a library (R70.2-1 (b)).
    pub public: bool,
    /// True if a unit of a library has the definition.
    pub in_library: bool,
    /// True if a unit that is not a test build has the definition. Cargo builds a test unit
    /// with `--test`, so only a test unit has the true `cfg` atom `test`.
    pub outside_test: bool,
    pub unsafe_def: bool,
    pub under_cfg: bool,
    /// An impl of a trait: the trait reference with the self type. An inherent impl: its self
    /// type in the form `<shop::W<u8>>` (R72.1-1 (b)).
    pub trait_ref: Option<String>,
    /// An impl of a trait: the path of the trait. An item of a trait impl: the path of the item
    /// of the trait.
    pub of: Option<String>,
    /// An item of a trait impl: the item of the trait has a default.
    pub of_default: bool,
    /// [R114-9] True if a unit has the definition as the entry function of its crate (the
    /// `main` of a binary, by the compiler).
    pub entry: bool,
    /// The last names of the attributes that the compiler keeps on the definition with no
    /// meaning of its own: a derive helper attribute, a tool attribute (R70.2-1 (f)).
    pub inert: BTreeSet<String>,
    /// [R120.7-1] [R123-9] The type of a declaration by the compiler: a `const`, a `static`, a
    /// field, a type alias (`type_of`), a function (`fn_sig` and `clauses_of`).
    pub value_type: Option<String>,
    /// [R122-1] An impl: the bounds of its head (`clauses_of` of the compiler), in the order of
    /// their text.
    pub bounds: Option<String>,
}

/// What a name of the source means, by the compiler.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    /// A local binding (a `let`, a parameter).
    Local,
    /// A definition: the index in [`NameIndex::defs`].
    Def(usize),
}

/// A `cfg` or a `cfg_attr` attribute that the compiler evaluated.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cfg {
    pub start: usize,
    pub end: usize,
    pub value: bool,
    /// `cfg` or `cfg_attr`.
    pub kind: String,
    /// The text of the condition (`feature = "x"`, `test`).
    pub text: String,
    /// A false `cfg`: the name of the item that it removes.
    pub removes: String,
}

/// [R123-8] A name that a `use` item gives, by the compiler.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Given {
    /// The byte range of the `use` item.
    pub item: (usize, usize),
    /// The byte range of the name (the name after `as`; the path of a glob).
    pub name: (usize, usize),
    /// The index of the definition in [`NameIndex::defs`].
    pub def: usize,
    /// True for a glob: the line gives each name of the module `def`.
    pub glob: bool,
}

/// The records of the units of one tree, joined (design 70).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NameIndex {
    pub defs: Vec<Def>,
    by_file: BTreeMap<String, Vec<usize>>,
    paths: BTreeMap<String, Vec<(usize, usize, Target)>>,
    unsafe_blocks: BTreeMap<String, Vec<(usize, usize)>>,
    /// [R123-7] The places of the lint level attributes, by file.
    lint_levels: BTreeMap<String, Vec<(usize, usize)>>,
    /// [R123-8] The names that the `use` items give, by file.
    given: BTreeMap<String, Vec<Given>>,
    cfgs: BTreeMap<String, Vec<Cfg>>,
    /// The names of the items that a false `cfg` removes.
    removed: BTreeSet<String>,
    /// The files of the file table of each unit, and of each unit of each kind.
    files: UnitFiles,
}

/// The files that the units of one tree compile, by the kind of the unit.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct UnitFiles {
    all: BTreeSet<String>,
    library: BTreeSet<String>,
    outside_test: BTreeSet<String>,
    /// [R114-7] The root file of each unit that compiles a file.
    roots: BTreeMap<String, BTreeSet<String>>,
}

/// The kinds of the units that compile a place (design 114).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlaceUnits {
    /// A unit of a library compiles the place.
    pub library: bool,
    /// A unit that is not a test build compiles the place.
    pub outside_test: bool,
}

/// True for the target of a unit of a library: `<crate>.<kind>.<hash>`, a kind that is not
/// `test` and not `bin`.
pub(crate) fn library_unit(target: &str) -> bool {
    let kind = target.split('.').nth(1).unwrap_or("");
    !kind.is_empty() && kind != "test" && kind != "bin"
}

/// True for the target of a test build: the kind `test` (cargo gives it to each unit that it
/// builds with `--test`).
fn test_unit(target: &str) -> bool {
    target.split('.').nth(1) == Some("test")
}

/// The kinds of one unit.
#[derive(Clone, Copy)]
struct UnitKind {
    library: bool,
    test: bool,
}

/// The key of a definition: its path, its kind, its file, and its span.
type DefKey = (String, String, Option<String>, Option<(usize, usize)>);

/// A byte offset or an index of a record as a `usize`, with the bits of the `i64`. The driver
/// writes no negative offset.
fn record_offset(value: i64) -> usize {
    usize::try_from(value.cast_unsigned()).unwrap_or(usize::MAX)
}

/// The record of one unit, with its file table.
struct UnitRecord<'a> {
    record: &'a Record,
}

impl UnitRecord<'_> {
    /// The file of an index into the file table of the record.
    fn file(&self, index: i64) -> Option<String> {
        self.record.f.get(usize::try_from(index).ok()?).cloned()
    }

    /// Adds the places of a list of the record (the `unsafe` blocks, the lint level
    /// attributes) to a map by file.
    fn add_places(&self, list: &[[i64; 3]], into: &mut BTreeMap<String, Vec<(usize, usize)>>) {
        for [f, start, end] in list {
            if let Some(name) = self.file(*f) {
                into.entry(name).or_default().push((record_offset(*start), record_offset(*end)));
            }
        }
    }

    /// The file and the byte range of a place of the record.
    fn place(&self, range: Option<[i64; 3]>) -> Option<(String, (usize, usize))> {
        range.and_then(|[f, start, end]| Some((self.file(f)?, (record_offset(start.max(0)), record_offset(end.max(0))))))
    }
}
impl NameIndex {
    /// Joins the records of the units of one tree. `units` has the target of each unit
    /// (`<crate>.<kind>.<hash>`) and its record.
    pub fn new<'a>(units: impl IntoIterator<Item = (&'a str, &'a Record)>) -> NameIndex {
        NameIndex::rooted(units.into_iter().map(|(target, record)| (target, "", record)))
    }

    /// [R114-7] `new` with the root file of each unit (relative to the workspace root; empty
    /// when not known).
    pub fn rooted<'a>(units: impl IntoIterator<Item = (&'a str, &'a str, &'a Record)>) -> NameIndex {
        let mut index = NameIndex::default();
        let mut known: BTreeMap<DefKey, usize> = BTreeMap::new();
        for (target, root, record) in units {
            index.add_unit(&mut known, target, record);
            index.files.add_root(&record.f, root);
        }
        index.finish();
        index
    }

    /// [R114-8] The kinds of the units whose file table has `file`, or `None` when no unit
    /// compiles the file.
    #[must_use]
    pub fn file_units(&self, file: &str) -> Option<PlaceUnits> {
        self.files.all.contains(file).then(|| PlaceUnits {
            library: self.files.library.contains(file),
            outside_test: self.files.outside_test.contains(file),
        })
    }

    /// [R114-7] The root files of the units whose file table has `file`, or `None` when no
    /// unit with a known root compiles the file.
    #[must_use]
    pub fn roots(&self, file: &str) -> Option<&BTreeSet<String>> {
        self.files.roots.get(file)
    }

    /// Adds the definitions, paths, unsafe blocks, and cfg attributes of the record of one unit.
    fn add_unit(&mut self, known: &mut BTreeMap<DefKey, usize>, target: &str, record: &Record) {
        let unit = UnitRecord { record };
        let kind = UnitKind {
            library: library_unit(target),
            test: test_unit(target),
        };
        self.files.add(&record.f, kind);
        let local = self.add_defs(known, &unit, kind);
        // [R114-9] The entry function of the unit, as the compiler finds it.
        if let Some(found) = record.e.and_then(|at| local.get(at)) {
            self.defs[*found].entry = true;
        }
        self.link_of(record, &local);
        self.add_paths(&unit, &local);
        self.add_given(&unit, &local);
        unit.add_places(&record.u, &mut self.unsafe_blocks);
        unit.add_places(&record.l, &mut self.lint_levels);
        self.add_cfgs(&unit);
    }

    /// Adds the definitions of a record, joined by their key with the definitions of the units
    /// before. Returns the index of each definition of the record.
    fn add_defs(&mut self, known: &mut BTreeMap<DefKey, usize>, unit: &UnitRecord<'_>, kind: UnitKind) -> Vec<usize> {
        unit.record.d.iter().map(|def| self.add_def(known, unit, def, kind)).collect()
    }

    /// Adds one definition of a record, or joins it with the known definition of its key.
    fn add_def(&mut self, known: &mut BTreeMap<DefKey, usize>, unit: &UnitRecord<'_>, def: &RecordDef, kind: UnitKind) -> usize {
        let at = unit.place(def.s);
        let key = (
            def.p.clone(),
            def.k.clone(),
            at.as_ref().map(|(f, _)| f.clone()),
            at.as_ref().map(|(_, r)| *r),
        );
        let found = *known.entry(key).or_insert_with(|| {
            self.defs.push(Def {
                path: def.p.clone(),
                name: def.n.clone(),
                kind: def.k.clone(),
                file: at.as_ref().map(|(f, _)| f.clone()),
                span: at.as_ref().map(|(_, r)| *r),
                ident: unit.place(def.i).map(|(_, r)| r),
                trait_ref: def.t.clone(),
                value_type: def.y.clone(),
                bounds: def.b.clone(),
                ..Def::default()
            });
            self.defs.len() - 1
        });
        let entry = &mut self.defs[found];
        entry.unsafe_def |= def.u;
        entry.under_cfg |= def.c;
        entry.of_default |= def.o;
        entry.inert.extend(def.h.iter().cloned());
        if kind.library && def.s.is_some() {
            entry.in_library = true;
            entry.public |= !def.v.is_empty();
        }
        entry.outside_test |= !kind.test && def.s.is_some();
        found
    }

    /// Sets the path of the parent definition of each definition of a record that names one.
    fn link_of(&mut self, record: &Record, local: &[usize]) {
        for (at, def) in record.d.iter().enumerate() {
            if let Some(of) = def.r.and_then(|r| record.d.get(r)) {
                let found = local[at];
                self.defs[found].of.get_or_insert_with(|| of.p.clone());
            }
        }
    }

    /// Adds the resolved paths of a record. A path to a definition that the record does not
    /// have is skipped.
    fn add_paths(&mut self, unit: &UnitRecord<'_>, local: &[usize]) {
        for [f, start, end, target] in &unit.record.p {
            let Some(name) = unit.file(*f) else { continue };
            let target = if *target < 0 {
                Target::Local
            } else {
                match local.get(record_offset(*target)) {
                    Some(found) => Target::Def(*found),
                    None => continue,
                }
            };
            self.paths
                .entry(name)
                .or_default()
                .push((record_offset(*start), record_offset(*end), target));
        }
    }

    /// [R123-8] Adds the names that the `use` items of a record give.
    fn add_given(&mut self, unit: &UnitRecord<'_>, local: &[usize]) {
        for [f, item_start, item_end, start, end, target, glob] in &unit.record.g {
            let (Some(name), Some(def)) = (unit.file(*f), local.get(record_offset(*target))) else {
                continue;
            };
            self.given.entry(name).or_default().push(Given {
                item: (record_offset(*item_start), record_offset(*item_end)),
                name: (record_offset(*start), record_offset(*end)),
                def: *def,
                glob: *glob == 1,
            });
        }
    }

    /// Adds the cfg attributes of a record and the items that they remove.
    fn add_cfgs(&mut self, unit: &UnitRecord<'_>) {
        for cfg in &unit.record.c {
            let Some(name) = unit.file(cfg.r[0]) else { continue };
            if !cfg.s.is_empty() {
                self.removed.insert(cfg.s.clone());
            }
            self.cfgs.entry(name).or_default().push(Cfg {
                start: record_offset(cfg.r[1]),
                end: record_offset(cfg.r[2]),
                value: cfg.v,
                kind: cfg.k.clone(),
                text: cfg.t.clone(),
                removes: cfg.s.clone(),
            });
        }
    }

    /// Indexes the definitions by file, and sorts and deduplicates the lists of each file.
    fn finish(&mut self) {
        for (at, def) in self.defs.iter().enumerate() {
            if let Some(file) = &def.file {
                self.by_file.entry(file.clone()).or_default().push(at);
            }
        }
        for list in self.paths.values_mut() {
            list.sort_by_key(|(start, end, target)| (*start, *end, matches!(target, Target::Local)));
            list.dedup();
        }
        for list in self.unsafe_blocks.values_mut().chain(self.lint_levels.values_mut()) {
            list.sort_unstable();
            list.dedup();
        }
        for list in self.given.values_mut() {
            list.sort_unstable();
            list.dedup();
        }
        for list in self.cfgs.values_mut() {
            list.sort_by(|a, b| (a.start, a.end, &a.text, &a.removes).cmp(&(b.start, b.end, &b.text, &b.removes)));
            list.dedup();
        }
    }

    /// The definitions with a place in a file.
    pub fn defs_in(&self, file: &str) -> impl Iterator<Item = &Def> {
        self.by_file.get(file).into_iter().flatten().map(|at| &self.defs[*at])
    }

    /// True if the compiler built code at the range: a definition that is not a module has a
    /// place that contains it. Code under a `cfg` that the configuration turns off, a macro
    /// definition, and a file that no unit compiles are not built.
    #[must_use]
    pub fn built(&self, file: &str, start: usize, end: usize) -> bool {
        self.defs_in(file).any(|def| {
            def.kind != "module" && def.kind != "macro" && !def.kind.ends_with("macro") && def.span.is_some_and(|(s, e)| s <= start && end <= e)
        })
    }

    /// The definition of an item of the syntax tree: the definition with the name whose name
    /// is in the range (the outermost one). An impl has no name: the outermost impl whose
    /// place starts in the range.
    #[must_use]
    pub fn def_of(&self, file: &str, start: usize, end: usize, name: &str, impl_item: bool) -> Option<&Def> {
        self.defs_in(file)
            .filter(|def| {
                if impl_item {
                    def.kind == "implementation" && def.span.is_some_and(|(s, _)| start <= s && s < end)
                } else {
                    def.name == name && def.ident.is_some_and(|(s, e)| start <= s && e <= end)
                }
            })
            .max_by_key(|def| def.span.map_or(0, |(s, e)| e - s))
    }

    /// What the compiler resolves each name of the range to.
    pub fn targets_in(&self, file: &str, start: usize, end: usize) -> impl Iterator<Item = (usize, usize, Target)> + '_ {
        self.paths
            .get(file)
            .into_iter()
            .flatten()
            .filter(move |(s, e, _)| start <= *s && *e <= end)
            .copied()
    }

    /// True if an `unsafe` block that the author wrote meets the range, or if the range has
    /// the name of an `unsafe fn`, an `unsafe impl`, or an `unsafe trait` (R70.2-1 (a)).
    #[must_use]
    pub fn unsafe_in(&self, file: &str, start: usize, end: usize) -> bool {
        let meets = |(s, e): (usize, usize)| s < end.max(start + 1) && start < e;
        self.unsafe_blocks.get(file).into_iter().flatten().any(|block| meets(*block))
            || self.defs_in(file).any(|def| {
                def.unsafe_def
                    && def
                        .ident
                        .or(def.span.map(|(s, _)| (s, s + 1)))
                        .is_some_and(|(s, e)| start <= s && e <= end.max(s + 1) && s < end)
            })
    }

    /// [R123-7] True if a lint level attribute of the compiler contains the range. Such an
    /// attribute sets only the level of a lint: it has no compiled form.
    #[must_use]
    pub fn lint_level_at(&self, file: &str, start: usize, end: usize) -> bool {
        self.lint_levels.get(file).into_iter().flatten().any(|(s, e)| *s <= start && end <= *e)
    }

    /// [R123-8] The names that the `use` items in the range give (each item whose place is in
    /// the range), in the order of their places.
    pub fn given_in(&self, file: &str, start: usize, end: usize) -> impl Iterator<Item = &Given> {
        self.given
            .get(file)
            .into_iter()
            .flatten()
            .filter(move |given| start <= given.item.0 && given.item.1 <= end)
    }

    /// Each `cfg` and `cfg_attr` attribute that the compiler evaluated in the range.
    pub fn cfgs_in(&self, file: &str, start: usize, end: usize) -> impl Iterator<Item = &Cfg> {
        self.cfgs
            .get(file)
            .into_iter()
            .flatten()
            .filter(move |cfg| start <= cfg.start && cfg.end <= end)
    }

    /// The kinds of the units that compile a place (design 114): the innermost definition with
    /// a place that contains the range gives them, and with no such definition the file tables
    /// of the units. `None`: no unit compiles the file. An inline module counts (a module under
    /// `cfg(test)` is in the test builds only); a macro definition does not.
    #[must_use]
    pub fn place_units(&self, file: &str, start: usize, end: usize) -> Option<PlaceUnits> {
        if !self.files.all.contains(file) {
            return None;
        }
        let inner = self
            .defs_in(file)
            .filter(|def| !def.kind.ends_with("macro") && def.span.is_some_and(|(s, e)| s <= start && end <= e))
            .min_by_key(|def| def.span.map_or(0, |(s, e)| e - s));
        Some(match inner {
            Some(def) => PlaceUnits {
                library: def.in_library,
                outside_test: def.outside_test,
            },
            None => PlaceUnits {
                library: self.files.library.contains(file),
                outside_test: self.files.outside_test.contains(file),
            },
        })
    }

    /// True if a false `cfg` removes an item with this name in this configuration.
    #[must_use]
    pub fn removes(&self, name: &str) -> bool {
        self.removed.contains(name)
    }
}

impl UnitFiles {
    /// [R114-7] Adds the root of a unit to each file of its file table.
    fn add_root(&mut self, files: &[String], root: &str) {
        let known = (!root.is_empty()).then_some(root);
        for (file, root) in files.iter().filter_map(|file| known.map(|root| (file, root))) {
            self.roots.entry(file.clone()).or_default().insert(root.to_string());
        }
    }

    /// Adds the file table of a unit.
    fn add(&mut self, files: &[String], kind: UnitKind) {
        self.all.extend(files.iter().cloned());
        if kind.library {
            self.library.extend(files.iter().cloned());
        }
        if !kind.test {
            self.outside_test.extend(files.iter().cloned());
        }
    }
}

/// The byte offset of a line (from 1) and a column (a count of characters from 0) in a text.
/// `None` for a place outside the text.
#[must_use]
pub fn offset(text: &str, line: usize, column: usize) -> Option<usize> {
    let mut start = 0;
    for _ in 1..line {
        start += text[start..].find('\n')? + 1;
    }
    let rest = &text[start..];
    let line_text = rest.split('\n').next().unwrap_or(rest);
    match line_text.char_indices().nth(column) {
        Some((at, _)) => Some(start + at),
        None if line_text.chars().count() == column => Some(start + line_text.len()),
        None => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record() -> Record {
        serde_json::from_str(
            r#"{"f":["src/lib.rs"],
            "d":[{"p":"shop::f","n":"f","k":"function","s":[0,0,40],"i":[0,7,8],"v":"e"},
                 {"p":"shop::g","n":"g","k":"function","s":[0,41,80],"i":[0,51,52],"u":true},
                 {"p":"shop::m","n":"m","k":"module","s":[0,0,200]}],
            "p":[[0,20,21,-1],[0,25,26,0]],
            "u":[[0,10,30]],
            "l":[[0,41,50]],
            "g":[[0,100,120,110,111,0,0],[0,100,120,113,114,1,0]],
            "c":[{"r":[0,90,100],"v":false,"k":"cfg","t":"unix","s":"h"}]}"#,
        )
        .unwrap()
    }

    /// [R114-7] A module file of two crate roots (a library and a binary that both declare it)
    /// has the two roots; a file of one unit has its root; a unit with no known root adds none.
    #[test]
    fn the_roots_of_a_file_are_the_roots_of_the_units_that_compile_it() {
        let unit = |files: &str| -> Record { serde_json::from_str(&format!(r#"{{"f":{files}}}"#)).unwrap() };
        let (library, binary, test) = (
            unit(r#"["src/lib.rs","src/util.rs"]"#),
            unit(r#"["src/main.rs","src/util.rs"]"#),
            unit(r#"["tests/load.rs"]"#),
        );
        let index = NameIndex::rooted([
            ("shop.lib.aaaa", "src/lib.rs", &library),
            ("shop.bin.bbbb", "src/main.rs", &binary),
            ("load.test.cccc", "", &test),
        ]);
        let roots = |file: &str| index.roots(file).map(|roots| roots.iter().cloned().collect::<Vec<_>>().join(" "));
        assert_eq!(roots("src/util.rs").as_deref(), Some("src/lib.rs src/main.rs"));
        assert_eq!(roots("src/main.rs").as_deref(), Some("src/main.rs"));
        assert_eq!(roots("tests/load.rs"), None);
        assert_eq!(roots("src/other.rs"), None);
    }

    #[test]
    fn the_index_joins_the_places_of_a_record() {
        let record = record();
        let index = NameIndex::new([("shop.lib.aaaa", &record)]);
        assert!(index.built("src/lib.rs", 10, 12));
        // A module does not make its range built code.
        assert!(!index.built("src/lib.rs", 85, 95));
        assert!(index.unsafe_in("src/lib.rs", 12, 14));
        assert!(!index.unsafe_in("src/lib.rs", 31, 40));
        // The name of an `unsafe fn` in the range.
        assert!(index.unsafe_in("src/lib.rs", 41, 60));
        assert_eq!(index.cfgs_in("src/lib.rs", 80, 120).count(), 1);
        assert!(index.removes("h"));
        // [R123-7] A range in a lint level attribute; a range that goes past it is not.
        assert!(index.lint_level_at("src/lib.rs", 41, 50));
        assert!(!index.lint_level_at("src/lib.rs", 41, 51));
        assert!(!index.lint_level_at("src/other.rs", 41, 50));
        // [R123-8] The names of a `use` item in the range, in the order of their places.
        let given: Vec<&str> = index
            .given_in("src/lib.rs", 100, 121)
            .map(|given| index.defs[given.def].path.as_str())
            .collect();
        assert_eq!(given, ["shop::f", "shop::g"]);
        assert_eq!(index.given_in("src/lib.rs", 101, 121).count(), 0);
        assert_eq!(
            index.def_of("src/lib.rs", 0, 40, "f", false).map(|def| def.path.as_str()),
            Some("shop::f")
        );
        assert!(
            index
                .def_of("src/lib.rs", 0, 40, "f", false)
                .is_some_and(|def| def.public && def.in_library)
        );
        let targets: Vec<Target> = index.targets_in("src/lib.rs", 0, 40).map(|(_, _, target)| target).collect();
        assert_eq!(targets, [Target::Local, Target::Def(0)]);
    }

    #[test]
    fn a_test_unit_gives_no_visibility() {
        let record = record();
        let index = NameIndex::new([("shop.test.aaaa", &record)]);
        let def = index.def_of("src/lib.rs", 0, 40, "f", false).unwrap();
        assert!(!def.public && !def.in_library && !def.outside_test);
        let units = index.place_units("src/lib.rs", 10, 12).unwrap();
        assert!(!units.library && !units.outside_test);
        assert_eq!(index.place_units("src/other.rs", 0, 1), None);
    }

    #[test]
    fn a_unit_with_no_test_build_marks_its_definitions_and_its_files() {
        let record = record();
        let index = NameIndex::new([("shop.test.aaaa", &record), ("shop.bin.bbbb", &record)]);
        let def = index.def_of("src/lib.rs", 0, 40, "f", false).unwrap();
        assert!(def.outside_test && !def.in_library);
        // A place outside each definition takes the file tables of the units.
        let units = index.place_units("src/lib.rs", 200, 201).unwrap();
        assert!(units.outside_test && !units.library);
    }

    #[test]
    fn an_offset_counts_characters() {
        let text = "ab\nçd\n";
        assert_eq!(offset(text, 2, 1), Some(5));
        assert_eq!(offset(text, 2, 2), Some(6));
        assert_eq!(offset(text, 1, 0), Some(0));
        assert_eq!(offset(text, 4, 0), None);
    }
}
