//! [R112.2-1] The front end record of the compiler (design 112): the reader and the index of
//! the exported names.
//!
//! The driver writes one record for each compiled unit at the end of the front end of the crate
//! (R112.1-1). The reader takes the names that each module exports. [`FrontIndex`] joins the
//! names of the units of one tree. The index copies no rule of the language: the compiler
//! resolved each `use` line, glob import, and re-export.

use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;

/// [R112.2-1] The words of a name that waits for the record of the compiler. A statement whose
/// cause has them has the result "waits for the front end": it is not false, and it does not
/// reject a step (R112.2-5).
pub const WAITS: &str = "waits for the front end";

/// [R112.2-1] The cause of a tree whose build gives no front end record.
pub const NO_RECORD: &str = "the build gives no front end record of the compiler (a record of an earlier driver, or an error of the driver)";

/// The record of one unit, in the form of the driver. The driver writes more parts than the
/// reader takes.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
pub struct Record {
    #[serde(default)]
    pub names: Vec<RecordName>,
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

/// The index of the front end records of the units of one tree.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FrontIndex {
    /// [R114-6] The names that each module of a unit of a library exports.
    exports: BTreeMap<String, BTreeSet<Export>>,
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

impl FrontIndex {
    /// The index of the records of the units of one tree, each one with the target of its unit
    /// (`<crate>.<kind>.<hash>`; an empty target is a library).
    pub fn of_units<'a>(records: impl IntoIterator<Item = (&'a str, &'a Record)>) -> FrontIndex {
        let mut index = FrontIndex::default();
        for (target, record) in records {
            if target.is_empty() || crate::namerec::library_unit(target) {
                index.add_exports(record);
            }
        }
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
}
