//! The parts of an item path: the owner, the name, the module, a twin number, and the target of
//! a name through the `use` items of a module (the syntax tree of one side).

use semilla_syntax::rs::UseTree;
use semilla_syntax::{ItemKind, Workspace};

mod paths;
pub(crate) use paths::{OwnPaths, head_change, one_item};

/// [R104.3-4] The rule of a refusal of the agent.
pub const RULE_REFUSED: &str = "R104.3-4";

/// The owner of an entity: the struct of a field, else the parent path.
pub(crate) fn owner(path: &str) -> &str {
    if let Some((owner, field)) = path.rsplit_once('.').filter(|(_, field)| !field.contains("::")) {
        let _ = field;
        return owner;
    }
    path.rsplit_once("::").map_or("", |(parent, _)| parent)
}

pub(crate) fn name(path: &str) -> &str {
    let last = path.rsplit("::").next().unwrap_or(path);
    last.rsplit_once('.').map_or(last, |(_, field)| field)
}

/// The module of an item: the nearest owner that is a module or a crate root.
pub(crate) fn module_of<'a>(path: &'a str, workspace: &Workspace) -> Option<&'a str> {
    let mut current = owner(path);
    while !current.is_empty() {
        if workspace.items.get(current).is_some_and(|item| item.kind == ItemKind::Mod) || workspace.crates.iter().any(|krate| krate.name == current) {
            return Some(current);
        }
        current = owner(current);
    }
    None
}

/// The names that a `use` item gives to its module: the name and the path segments.
pub(crate) fn use_names(tree: &UseTree, prefix: &[String], out: &mut Vec<(String, Vec<String>)>) {
    let with = |ident: &str| -> Vec<String> {
        // `a::b::{self}` is `a::b`.
        if ident == "self" {
            prefix.to_vec()
        } else {
            prefix.iter().cloned().chain([ident.to_string()]).collect()
        }
    };
    match tree {
        UseTree::Path(ident, tree) => use_names(tree, &with(ident), out),
        UseTree::Name(ident) => {
            let path = with(ident);
            if let Some(last) = path.last().cloned() {
                out.push((last, path));
            }
        }
        UseTree::Rename(ident, rename) => out.push((rename.clone(), with(ident))),
        UseTree::Group(items) => items.iter().for_each(|tree| use_names(tree, prefix, out)),
        // A glob import gives no name that the text shows.
        UseTree::Glob => {}
    }
}

/// The item of the workspace that the name `name` points to in the module `module`: an item of
/// the module, or a `use` of the module with the full path (also through a re-export with the
/// full path). `None` when these rules do not give one item of the workspace.
pub(crate) fn target_in(module: &str, name: &str, workspace: &Workspace, depth: usize) -> Option<String> {
    let direct = format!("{module}::{name}");
    if workspace
        .items
        .get(&direct)
        .is_some_and(|item| !matches!(item.kind, ItemKind::Use | ItemKind::Impl))
    {
        return Some(direct);
    }
    if depth == 0 {
        return None;
    }
    let mut found: Vec<Vec<String>> = Vec::new();
    for import in workspace
        .items
        .values()
        .filter(|item| item.kind == ItemKind::Use && owner(&item.path) == module)
    {
        let parsed = semilla_syntax::rs::parse_use(&import.source)?;
        let mut names = Vec::new();
        use_names(&parsed.tree, &[], &mut names);
        found.extend(names.into_iter().filter(|(local, _)| local == name).map(|(_, path)| path));
    }
    // More than one import of the name (two name spaces, or a `cfg`): no clear target.
    let [path] = found.as_slice() else { return None };
    let (first, rest) = path.split_first()?;
    let root = module.split("::").next()?.to_string();
    let mut start = match first.as_str() {
        "crate" => root,
        "self" => module.to_string(),
        "super" => owner(module).to_string(),
        other if workspace.crates.iter().any(|krate| krate.name == other) => other.to_string(),
        other
            if workspace
                .items
                .get(&format!("{module}::{other}"))
                .is_some_and(|item| item.kind == ItemKind::Mod) =>
        {
            format!("{module}::{other}")
        }
        // A crate outside the workspace.
        _ => return None,
    };
    let (last, middle) = rest.split_last()?;
    for segment in middle {
        start = if segment == "super" {
            owner(&start).to_string()
        } else {
            format!("{start}::{segment}")
        };
        if start.is_empty() {
            return None;
        }
    }
    target_in(&start, last, workspace, depth - 1)
}

/// The plain path of a twin key (`a::f#1` → `a::f`), or `None` for a path with no twin number.
pub(crate) fn twin_base(path: &str) -> Option<&str> {
    let (base, number) = path.rsplit_once('#')?;
    (!number.is_empty() && number.chars().all(|c| c.is_ascii_digit()) && !base.is_empty()).then_some(base)
}
