//! The derived identity (design 24.2, rule 4).
//!
//! In a step with no identity claim, Semilla finds the candidate pairs: a removed and an added
//! entity of the same kind. A rename keeps the owner and changes the name. A move keeps the name
//! and changes the owner. The two texts must be similar ([`crate::PAIR_THRESHOLD`]): the score
//! does not count a doc comment, an attribute, and a visibility.
//!
//! [R90.8-1] (design 90, rule M8) The pairs come from the hints of the agent first (`#[rename]`,
//! `#[moved]`, and their short forms), then from the one map of the matcher of G2 over the other
//! candidates (a minimum-cost assignment by the score). Semilla makes the pairs into `rename` and
//! `move-item` claims and checks the step one time with them (R90.8-2). It does not try a second
//! map. A pair that passes gives the facts "renamed `A` → `B`" or "moved `A` → `B`" with the
//! compare result (design 35), and the forced edits fold under the fact.
//!
//! The step can have other changes (design 36.1). Each difference of a pair that the new name
//! does not force is an edit under the name map, and it has its own fact at the new path. A
//! changed body goes to the fact of its edit. A changed body with no such fact goes to the
//! identity fact, which then has `code different` and the mismatch mark.
//!
//! Limits: at most 4 removed and 4 added entities of one kind in one owner. Above the limit,
//! Semilla derives nothing and gives a note. A pair that does not pass shows as removed and
//! added, with a note that gives the cause and a template (R90.8-3).

use semilla_syntax::rs::UseTree;
use semilla_syntax::{ItemKind, Workspace};

mod paths;
pub(crate) use paths::{OwnPaths, head_change, one_item, same_identity, same_impl_head};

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

/// The text of a twin that a step adds or removes (design 38.3): "(a twin of `P` under
/// `cfg(…)`) with the body: `{ … }`". `None` if `path` is not such a twin: the tree must have
/// the plain path `P` too, which only [`twin_keys`] makes.
pub(crate) fn twin_text(ws: &Workspace, path: &str) -> Option<(String, Option<String>)> {
    let base = twin_base(path)?;
    let item = ws.items.get(path)?;
    // [R128-15] A type with the name of a function is no twin of it: the two are in two
    // namespaces.
    ws.items
        .get(base)
        .filter(|plain| plain.kind.is_type_space() == item.kind.is_type_space())?;
    // The `cfg` attributes of the item, as the source writes them. They come from the
    // attribute nodes of the item, and the body comes from the body node (design 57.2): a
    // filter of the source lines is never the text of a fact.
    let condition = |display: &String| {
        let inner = display.trim().strip_prefix('#')?.trim_start().strip_prefix('[')?.strip_suffix(']')?;
        Some(format!("`{}`", inner.trim()))
    };
    let conditions: Vec<String> = item
        .attrs
        .iter()
        .zip(&item.display.attrs)
        .filter(|(text, _)| crate::facts::attribute_name(text).as_deref() == Some("cfg"))
        .filter_map(|(_, display)| condition(display))
        .collect();
    let under = if conditions.is_empty() {
        String::new()
    } else {
        format!(" under {}", conditions.join(" and "))
    };
    let body = item.body.as_ref().map(|body| {
        let source = ws.rust_files.get(&item.file).and_then(|file| file.get(body.span.0..body.span.1));
        source.map_or_else(|| body.text.clone(), semilla_syntax::tree::one_line)
    });
    let (body_text, content) = match body {
        // Design 54.7: a long body shows its full text, with its lines.
        Some(body) if body.chars().count() > BODY_TEXT => (format!(" with the body: `{}`", semilla_syntax::tree::full(&body)), None),
        Some(body) => (format!(" with the body: `{body}`"), None),
        None => (String::new(), None),
    };
    Some((format!(" (a twin of `{base}`{under}){body_text}"), content))
}

/// The most characters of a twin body in a fact text. The report content has the full body.
const BODY_TEXT: usize = 200;
