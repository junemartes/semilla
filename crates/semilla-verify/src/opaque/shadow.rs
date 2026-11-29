//! The `derive` names of the allow list that can have a different meaning (`Shadow::of`).

use std::collections::{BTreeMap, BTreeSet};

use ast::HasName;
use semilla_syntax::rs::{AstNode, ast};
use semilla_syntax::{Item, ItemKind, Workspace};

use super::{Import, Shadow, TRUSTED_CRATES, last_name, plain_path, segments, use_imports};

impl Import {
    /// `use serde::{self, Serialize}` gives the name `serde` from the path `serde`: the name
    /// keeps its meaning.
    fn gives(&self, name: &str) -> bool {
        self.leaf.as_deref() == Some(name) && self.first != name
    }
}

/// The paths, the crates, and the imports of the two sides of the workspace, and the trusted
/// crate names.
struct ImportScan {
    /// The paths of the items and the modules of the workspace.
    paths: BTreeSet<String>,
    crates: BTreeSet<String>,
    /// The imports of each module.
    imports: BTreeMap<String, Vec<Import>>,
    trusted: BTreeSet<String>,
}

/// The imports that pass names on from a scope of the workspace.
#[derive(Default)]
struct Passes {
    /// A glob `use` of a scope of the workspace: the module and the scopes.
    globs: Vec<(String, Vec<String>)>,
    /// An import of a name from a scope of the workspace: the scopes and the name.
    named: Vec<(Vec<String>, String)>,
    /// An import with a prefix that Semilla cannot follow: a glob `use` in the module, or the
    /// name that the import gives.
    loose: (BTreeSet<String>, BTreeSet<String>),
    /// A `macro_use` of a different crate of the workspace: the crate and the used crate.
    edges: Vec<(String, String)>,
}

impl Shadow {
    pub(crate) fn of(before: &Workspace, after: &Workspace) -> Shadow {
        let mut shadow = Shadow::default();
        let scan = ImportScan::of(before, after, &mut shadow);
        let mut passes = scan.passes(&mut shadow);
        passes.edges = scan.macro_edges(before, after, &mut shadow);
        shadow.spread(&passes);
        shadow
    }

    /// A `macro_use` gives the macros of the root of the crate. A glob `use` and an import of
    /// a name pass on the names of their scope. The loop stops when no name is new.
    fn spread(&mut self, passes: &Passes) {
        let Passes { globs, named, loose, edges } = passes;
        loop {
            let full = |shadow: &Shadow, scope: &String| shadow.modules.contains(scope) || shadow.crates.contains(segments(scope)[0]);
            let any = !self.modules.is_empty() || !self.crates.is_empty() || !self.names.is_empty();
            let more_crates: Vec<String> = edges
                .iter()
                .filter(|(from, to)| full(self, to) && !self.crates.contains(from))
                .map(|(from, _)| from.clone())
                .collect();
            let more_modules: Vec<String> = globs
                .iter()
                .filter(|(_, scopes)| scopes.iter().any(|scope| full(self, scope)))
                .map(|(module, _)| module)
                .chain(loose.0.iter().filter(|_| any))
                .filter(|module| !self.modules.contains(*module))
                .cloned()
                .collect();
            let more_names: Vec<String> = named
                .iter()
                .filter(|(scopes, _)| scopes.iter().any(|scope| full(self, scope)))
                .map(|(_, leaf)| leaf)
                .chain(loose.1.iter().filter(|_| any))
                .filter(|leaf| !self.names.contains(*leaf))
                .cloned()
                .collect();
            if more_crates.is_empty() && more_modules.is_empty() && more_names.is_empty() {
                break;
            }
            self.crates.extend(more_crates);
            self.modules.extend(more_modules);
            self.names.extend(more_names);
        }
    }
}

impl ImportScan {
    /// The paths, the crates, and the imports of the items of the two sides. A `use` that
    /// Semilla cannot read puts its crate in `shadow` (the safe side). A trusted name that an
    /// item or a `use` of the workspace gives is not trusted: a glob `use` can pass that name
    /// to a different module.
    fn of(before: &Workspace, after: &Workspace, shadow: &mut Shadow) -> ImportScan {
        let module_of = |item: &Item| {
            let path = plain_path(&item.path);
            let parts = segments(&path);
            parts[..parts.len() - 1].join("::")
        };
        let mut paths: BTreeSet<String> = BTreeSet::new();
        let mut crates: BTreeSet<String> = BTreeSet::new();
        let mut imports: BTreeMap<String, Vec<Import>> = BTreeMap::new();
        for item in [before, after].into_iter().flat_map(|ws| ws.items.values()) {
            let path = plain_path(&item.path);
            let parts = segments(&path);
            crates.insert(parts[0].to_string());
            match item.kind {
                ItemKind::Use => match use_imports(&item.text) {
                    Some(found) => imports.entry(module_of(item)).or_default().extend(found),
                    // A text that Semilla cannot read: the safe side.
                    None => drop(shadow.crates.insert(parts[0].to_string())),
                },
                ItemKind::Other => {}
                _ => {
                    for count in 1..=parts.len() {
                        paths.insert(parts[..count].join("::"));
                    }
                }
            }
        }
        let masked: BTreeSet<&str> = TRUSTED_CRATES
            .iter()
            .copied()
            .filter(|name| paths.iter().any(|path| last_name(path) == *name) || imports.values().flatten().any(|import| import.gives(name)))
            .collect();
        let trusted: BTreeSet<String> = TRUSTED_CRATES
            .iter()
            .copied()
            .filter(|name| !masked.contains(name))
            .map(str::to_string)
            .chain(crates.iter().cloned())
            .collect();
        ImportScan {
            paths,
            crates,
            imports,
            trusted,
        }
    }

    /// A first segment is foreign if it can be the name of a crate that is not in the
    /// trusted list. An item of the same module, a crate of the workspace, and a name that a
    /// `use` of the same module gives from a path that is not foreign are not.
    fn foreign(&self, module: &str, first: &str, depth: usize) -> bool {
        if ["crate", "self", "super"].contains(&first) || self.paths.contains(&format!("{module}::{first}")) {
            return false;
        }
        let given: Vec<&String> = self
            .imports
            .get(module)
            .into_iter()
            .flatten()
            .filter(|import| import.gives(first))
            .map(|import| &import.first)
            .collect();
        if !given.is_empty() {
            return depth == 0 || given.iter().any(|from| self.foreign(module, from, depth - 1));
        }
        !self.trusted.contains(first)
    }

    /// The scopes of the workspace that the prefix of an import can mean. `None`: a trusted
    /// crate that is not of the workspace, or a prefix that Semilla cannot follow (`unsure`).
    /// An empty list: the prefix is not a path of the workspace (an `extern crate` item, an
    /// import with a new name). That import has the rule of a foreign import. A test target
    /// is a module of its package in the paths of Semilla. Thus `crate` can be each module
    /// above the import.
    fn targets(&self, module: &str, first: &str, prefix: &[String], rooted: bool, depth: usize, unsure: &mut bool) -> Option<Vec<String>> {
        let parts = segments(module);
        let above = |count: usize| parts[..count].join("::");
        let join = |base: String, rest: &[String]| std::iter::once(base).chain(rest.iter().cloned()).collect::<Vec<_>>().join("::");
        let found: Vec<String> = match first {
            _ if rooted && self.crates.contains(first) => vec![prefix.join("::")],
            _ if rooted => return None,
            "crate" => (1..=parts.len()).map(|count| join(above(count), &prefix[1..])).collect(),
            "self" => vec![join(module.to_string(), &prefix[1..])],
            "super" => {
                let supers = prefix.iter().take_while(|part| *part == "super").count();
                if supers >= parts.len() {
                    return Some(Vec::new());
                }
                vec![join(above(parts.len() - supers), &prefix[supers..])]
            }
            _ if self.paths.contains(&format!("{module}::{first}")) => vec![join(module.to_string(), prefix)],
            // A `use` of the same module gives the first segment: follow its path.
            _ if self.imports.get(module).into_iter().flatten().any(|other| other.gives(first)) => {
                if depth == 0 {
                    *unsure = true;
                    return None;
                }
                let mut found = Vec::new();
                for other in self.imports.get(module).into_iter().flatten().filter(|other| other.gives(first)) {
                    let full: Vec<String> = other.prefix.iter().chain([&other.source]).chain(prefix.iter().skip(1)).cloned().collect();
                    found.extend(self.targets(module, &other.first, &full, other.rooted, depth - 1, unsure)?);
                }
                return Some(found);
            }
            _ if self.crates.contains(first) => vec![prefix.join("::")],
            _ => return None,
        };
        Some(
            found
                .into_iter()
                .filter(|path| self.paths.contains(path) || self.crates.contains(path))
                .collect(),
        )
    }

    /// The glob imports and the imports of a name from a scope of the workspace. A foreign
    /// import puts its name or its module in `shadow`.
    fn passes(&self, shadow: &mut Shadow) -> Passes {
        let mut passes = Passes::default();
        for (module, found) in &self.imports {
            for import in found {
                let outside = if import.rooted {
                    !self.trusted.contains(&import.first)
                } else {
                    self.foreign(module, &import.first, 8)
                };
                let mut unsure = false;
                let scopes = if outside {
                    Some(Vec::new())
                } else {
                    self.targets(module, &import.first, &import.prefix, import.rooted, 8, &mut unsure)
                };
                match (&import.leaf, scopes) {
                    (Some(leaf), Some(scopes)) if scopes.is_empty() => drop(shadow.names.insert(leaf.clone())),
                    (Some(leaf), Some(scopes)) => passes.named.push((scopes, leaf.clone())),
                    (Some(leaf), None) if unsure => drop(passes.loose.1.insert(leaf.clone())),
                    (None, Some(scopes)) if scopes.is_empty() => drop(shadow.modules.insert(module.clone())),
                    (None, Some(scopes)) => passes.globs.push((module.clone(), scopes)),
                    (None, None) if unsure => drop(passes.loose.0.insert(module.clone())),
                    (_, None) => {}
                }
            }
        }
        passes
    }

    /// The `macro_use` edges between the crates of the workspace. A `macro_use` of a foreign
    /// crate, and a trusted name that `extern crate` gives to a different crate, put the crate
    /// in `shadow`.
    fn macro_edges(&self, before: &Workspace, after: &Workspace, shadow: &mut Shadow) -> Vec<(String, String)> {
        let crates = &self.crates;
        let mut edges: Vec<(String, String)> = Vec::new();
        for item in [before, after]
            .into_iter()
            .flat_map(|ws| ws.items.values())
            .filter(|item| item.kind == ItemKind::Other)
        {
            let own = segments(&item.path)[0].to_string();
            let Some(ast::Item::ExternCrate(value)) = semilla_syntax::rs::parse_item(&item.text) else {
                continue;
            };
            let Some(name) = value.name_ref().map(|name| name.text().to_string()) else {
                continue;
            };
            let macro_use = semilla_syntax::load::attribute_texts(value.syntax())
                .iter()
                .any(|(path, _)| path == "macro_use")
                || item.attrs.iter().any(|attr| attr.contains("macro_use"));
            // `extern crate x as serde;` gives a trusted name to a different crate.
            let rename = value
                .rename()
                .map(|rename| rename.name().map_or_else(|| "_".into(), |name| name.text().to_string()));
            let renamed = rename.is_some_and(|rename| rename != name && TRUSTED_CRATES.contains(&rename.as_str()));
            if renamed || (macro_use && !TRUSTED_CRATES.contains(&name.as_str()) && !crates.contains(&name)) {
                shadow.crates.insert(own);
            } else if macro_use && crates.contains(&name) && name != own {
                edges.push((own, name));
            }
        }
        edges
    }
}
