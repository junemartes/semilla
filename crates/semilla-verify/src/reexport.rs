//! [R114-6] The re-exports of a module come from the front end record of the compiler.
//!
//! The resolver gives each name that a module of a library exports: its item, its namespace,
//! its visibility, and the place of the import that gives it (a `use` line, a glob import, an
//! `extern crate` line, also from a macro call). No rule reads the text of a `use` line: a
//! changed re-export is the difference of the export tables of the two versions.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use semilla_core::front::{Export, FrontIndex, FrontState};
use semilla_syntax::{Item, ItemKind, Workspace};

use crate::{Reach, api_reach, records};

/// One change of a public name of a module.
pub(crate) struct NameChange {
    pub text: String,
    /// True if code of a different crate can stop to compile or get a different item.
    pub breaking: bool,
}

/// The public names of one module: each name with the def paths of its items.
type Table = BTreeMap<String, BTreeSet<String>>;

/// The export tables of one tree, from its front end record.
pub(crate) struct Exports<'a> {
    workspace: &'a Workspace,
    state: Option<Arc<FrontState>>,
}

impl<'a> Exports<'a> {
    pub(crate) fn of(workspace: &'a Workspace) -> Exports<'a> {
        Exports {
            workspace,
            state: workspace.front.get(),
        }
    }

    /// The index of the record, or the answer when the tree has none: the build has not run
    /// (waits), or the build gives no record (the compiler did not see the code).
    fn index(&self) -> Result<&FrontIndex, Reach> {
        match self.state.as_deref() {
            Some(FrontState::Index(index)) => Ok(index),
            Some(FrontState::Gap(cause)) => Err(Reach::Unseen(format!("the compiler did not see the code: {cause}"))),
            Some(FrontState::Waits) | None => Err(Reach::Waits),
        }
    }

    /// The names that the import at the place of `item` gives to its module: the import of a
    /// `use` line, or of a macro call that makes one.
    fn given<'i>(index: &'i FrontIndex, item: &Item) -> Vec<&'i Export> {
        index
            .exports(Self::module_of(item))
            .filter(|export| {
                export.import
                    && export
                        .at
                        .as_ref()
                        .is_some_and(|(file, line)| *file == item.file && (item.line_start..=item.line_end).contains(line))
            })
            .collect()
    }

    /// The module of an item: its path with no last name.
    fn module_of(item: &Item) -> &str {
        item.path.rsplit_once("::").map_or(item.path.as_str(), |(module, _)| module)
    }

    /// The answer to "can a different crate name the names of `module`?": a module with its
    /// definition, by its effective visibility. The index holds the exports of the units of a
    /// library only, so the root of a crate with an export is the root of a library.
    fn module_reach(&self, module: &str) -> Reach {
        if module.contains("::") {
            api_reach(self.workspace, module)
        } else {
            Reach::Yes
        }
    }

    /// [R114-6] The answer to "does the import of `item` give a name to a different crate?": a
    /// name of the import whose visibility is `pub`, in a module that a different crate can
    /// name.
    pub(crate) fn line_reach(&self, item: &Item) -> Reach {
        let index = match self.index() {
            Ok(index) => index,
            Err(reach) => return reach,
        };
        let module = Self::module_of(item);
        if index.exports(module).any(|export| export.public.is_none()) {
            return Reach::Unseen("the compiler did not see the code: the record gives no visibility of the names (an earlier driver)".into());
        }
        let given = Self::given(index, item);
        if given.is_empty() {
            // No name: a line that the compiler did not see, or a line that gives no name.
            return Reach::of(records::place_units(self.workspace, item).map(|_| false));
        }
        if given.iter().any(|export| export.public == Some(true)) {
            self.module_reach(module)
        } else {
            Reach::No
        }
    }

    /// The public names of a module, with the def paths of their items. A path in an item of
    /// the same name (the constructor of a tuple struct) is a part of that item.
    fn table(index: &FrontIndex, module: &str) -> Table {
        let mut table = Table::new();
        for export in index.exports(module).filter(|export| export.public == Some(true)) {
            table.entry(export.name.clone()).or_default().insert(export.path.clone());
        }
        for paths in table.values_mut() {
            let outer = paths.clone();
            paths.retain(|path| !outer.iter().any(|other| path.starts_with(&format!("{other}::"))));
        }
        table
    }

    /// The public names that the import of the item `path` gives, with the glob mark; `None`
    /// when the import gives no name to a different crate, or when the tree has no record.
    fn public_given(&self, path: Option<&str>) -> Option<BTreeMap<String, bool>> {
        let item = self.workspace.items.get(path?)?;
        if !matches!(item.kind, ItemKind::Use | ItemKind::Macro) || self.line_reach(item) != Reach::Yes {
            return None;
        }
        let index = self.index().ok()?;
        Some(
            Self::given(index, item)
                .into_iter()
                .filter(|export| export.public == Some(true))
                .map(|export| (export.name.clone(), export.glob))
                .collect(),
        )
    }

    /// [R114-6] The changes of the public names that a removed import (`old`, in `before`) and
    /// an added import (`new`, in `after`) of one module make: for each public name of the two
    /// imports, the items of the name in the export tables of the two versions. `None` if no
    /// import gives a name to a different crate.
    pub(crate) fn changes(before: &Workspace, after: &Workspace, old: Option<&str>, new: Option<&str>) -> Option<Vec<NameChange>> {
        let (before, after) = (Exports::of(before), Exports::of(after));
        let (old_names, new_names) = (before.public_given(old), after.public_given(new));
        if old_names.is_none() && new_names.is_none() {
            return None;
        }
        let module = old.or(new)?.rsplit_once("::").map(|(owner, _)| owner)?;
        let tables = [&before, &after].map(|side| side.index().map_or_else(|_| Table::new(), |index| Self::table(index, module)));
        let mut seen = BTreeSet::new();
        let names = old_names.into_iter().flatten().chain(new_names.into_iter().flatten());
        let changes = names
            .filter(|(name, _)| seen.insert(name.clone()))
            .filter_map(|(name, glob)| Self::change(module, &name, glob, [tables[0].get(&name), tables[1].get(&name)]))
            .collect();
        Some(changes)
    }

    /// The change of one public name of a module between its items in the two versions.
    fn change(module: &str, name: &str, glob: bool, sides: [Option<&BTreeSet<String>>; 2]) -> Option<NameChange> {
        let list = |paths: &BTreeSet<String>| paths.iter().map(|path| format!("`{path}`")).collect::<Vec<_>>().join(", ");
        let how = if glob { " through a glob import" } else { "" };
        let (text, breaking) = match sides {
            [None, Some(new)] => (format!("added the public name `{module}::{name}` ({}){how}", list(new)), false),
            [Some(old), None] => (format!("removed the public name `{module}::{name}` ({}){how}", list(old)), true),
            [Some(old), Some(new)] if old != new => (
                format!("the public name `{module}::{name}` now is {} (before: {}){how}", list(new), list(old)),
                true,
            ),
            _ => return None,
        };
        Some(NameChange { text, breaking })
    }

    /// [R114-6] The items that the old path `path` names in this tree through a public import,
    /// when a different crate can name its module. `Err`: the tree has no record.
    pub(crate) fn kept(&self, path: &str) -> Result<BTreeSet<String>, Reach> {
        let index = self.index()?;
        let Some((module, name)) = path.rsplit_once("::") else {
            return Ok(BTreeSet::new());
        };
        if self.module_reach(module) != Reach::Yes {
            return Ok(BTreeSet::new());
        }
        Ok(Self::table(index, module).remove(name).unwrap_or_default())
    }
}
