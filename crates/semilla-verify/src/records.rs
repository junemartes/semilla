//! The rules of design 70 (batch 11b): the names and the identity of each fact and each spotlight
//! come from the name record of the compiler, never from the text.
//!
//! The syntax tree only finds the place of an edit: the file and the byte range of a node or of
//! an item. The record of the tree joins that place to the data of the compiler (R70.1-1). A
//! place that the compiler did not build (code under a false `cfg`, a macro definition, a tree
//! with no record) has no answer of the record: the text rules decide there (R70.1-1). When the
//! record and the text disagree, the line shows (the safe side), with the cause.

use semilla_core::Anchor;
use semilla_core::namerec::{Def, NameIndex, PlaceUnits, Target};
use semilla_syntax::{Edit, Item, Workspace, own_name};

/// The file and the byte range of the place of an anchor: its node, or its item.
pub(crate) fn anchor_place(workspace: &Workspace, anchor: &Anchor) -> Option<(String, usize, usize)> {
    let item = workspace.items.get(&anchor.item)?;
    if !anchor.path.is_empty()
        && let Some(node) = semilla_syntax::resolve_node(workspace, anchor)
    {
        return Some((item.file.clone(), node.span.0, node.span.1));
    }
    workspace.item_place(item)
}

/// The place of an edit in one tree, for a spotlight: the node of a statement edit (the item
/// for an edit of a full body); the full item of an added or a removed item; the head of the
/// item (its outer attributes, its qualifiers, and its name, not its body) for an edit of the
/// attributes, the visibility, the signature, or the members of the item. A comment and a doc
/// text are no code: `None` (the text rule).
fn edit_place(workspace: &Workspace, edit: &Edit, anchor: &Anchor, names: &NameIndex) -> Option<(String, usize, usize)> {
    use semilla_syntax::EditKind;
    match edit.kind {
        EditKind::Comment | EditKind::Docs => None,
        EditKind::Attrs | EditKind::Visibility | EditKind::Signature | EditKind::Members if anchor.path.is_empty() => {
            let item = workspace.items.get(&anchor.item)?;
            let (file, start, end) = workspace.item_place(item)?;
            let def = workspace.item_def(names, &anchor.item)?;
            let head = def.ident.or(def.span.map(|(s, _)| (s, s + 1)))?.1;
            Some((file, start, head.min(end)))
        }
        _ => anchor_place(workspace, anchor),
    }
}

/// The answer of the record of one tree for the place of an edit: `None` if the tree has no
/// record, or if the compiler did not build code at the place.
fn side_answer(workspace: &Workspace, edit: &Edit, anchor: Option<&Anchor>, ask: &impl Fn(&NameIndex, &str, usize, usize) -> bool) -> Option<bool> {
    let names = workspace.names.get()?;
    let (file, start, end) = edit_place(workspace, edit, anchor?, &names)?;
    if !names.built(&file, start, end) && !names.built(&file, start, start + 1) && !names.built(&file, end.saturating_sub(1), end) {
        return None;
    }
    Some(ask(&names, &file, start, end))
}

/// The decision of a spotlight from the record and from the text (R70.2-1 (a)).
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Decision {
    /// No line.
    No,
    /// The line, from the record or from the text where the tree has no record.
    Yes,
    /// The line, though the record of the built code has no such code: the text has it. The
    /// line keeps the safe side and says why.
    Text,
}

/// Decides a spotlight of an edit: the record of each tree for the place of the edit, and the
/// text answer of each tree (`text[0]`: before, `text[1]`: after). A tree whose place has no
/// record uses its text answer.
pub(crate) fn spotlight(edit: &Edit, trees: [&Workspace; 2], text: [bool; 2], ask: &impl Fn(&NameIndex, &str, usize, usize) -> bool) -> Decision {
    let answers = [
        side_answer(trees[0], edit, edit.before.as_ref(), ask),
        side_answer(trees[1], edit, edit.after.as_ref(), ask),
    ];
    if answers.contains(&Some(true)) {
        return Decision::Yes;
    }
    if answers.iter().zip(text).any(|(answer, text)| answer.is_none() && text) {
        return Decision::Yes;
    }
    if text.contains(&true) {
        return Decision::Text;
    }
    Decision::No
}

/// R70.2-1 (a): the `unsafe` state of a place: an `unsafe` block that the author wrote, or the name
/// of an `unsafe fn`, an `unsafe impl`, or an `unsafe trait`.
pub(crate) fn unsafe_at(names: &NameIndex, file: &str, start: usize, end: usize) -> bool {
    names.unsafe_in(file, start, end)
}

/// R70.2-1 (a): a `cfg` or a `cfg_attr` attribute that the compiler evaluated at a place. A
/// `cfg(test)` only selects test code: it is not a part of the rule.
pub(crate) fn cfg_at(names: &NameIndex, file: &str, start: usize, end: usize) -> bool {
    names.cfgs_in(file, start, end).any(|cfg| cfg.text != "test")
}

/// R70.2-1 (a): the `unsafe` state of an item with a body, for the line of a fact (design 36.5):
/// `Some` with the answer of the record, `None` if the tree has no record of the item.
pub(crate) fn item_unsafe(workspace: &Workspace, path: &str) -> Option<bool> {
    let names = workspace.names.get()?;
    let item = workspace.items.get(path)?;
    let (file, start, end) = workspace.item_place(item)?;
    if !names.built(&file, start, end) && workspace.item_def(&names, path).is_none() {
        return None;
    }
    Some(names.unsafe_in(&file, start, end))
}

/// Why the compiler gives no answer for an item (design 114).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Missing {
    /// The step has no record of the compiler: the fact waits for the build.
    NoRecord,
    /// The record has no such code: no checked unit builds it. The text is the cause, with the
    /// false `cfg` of the place if the record has one.
    Unseen(String),
}

/// The cause for an item that the record does not have: a false `cfg` in the place of the item,
/// or the false `cfg` that removes a module around it.
fn unseen(workspace: &Workspace, names: Option<&NameIndex>, item: &Item) -> Missing {
    let Some(names) = names else { return Missing::NoRecord };
    let false_cfg = |item: &Item, own: Option<&str>| {
        workspace.item_place(item).and_then(|(file, start, end)| {
            names
                .cfgs_in(&file, start, end)
                .find(|cfg| !cfg.value && cfg.kind == "cfg" && own.is_none_or(|own| cfg.removes == own))
                .map(|cfg| cfg.text.clone())
        })
    };
    let modules = std::iter::successors(item.path.rsplit_once("::").map(|(module, _)| module), |path| {
        path.rsplit_once("::").map(|(module, _)| module)
    });
    let off = false_cfg(item, None).or_else(|| {
        modules
            .filter_map(|module| workspace.items.get(module))
            .find_map(|module| false_cfg(module, Some(own_name(&module.path))))
    });
    Missing::Unseen(match off {
        Some(text) => format!("the compiler did not see the code: `cfg({text})` is false"),
        None => "the compiler did not see the code: no checked unit builds it".into(),
    })
}

/// The definition of an item by the compiler (design 114), or why it has none.
pub(crate) fn compiled(workspace: &Workspace, path: &str) -> Result<Def, Missing> {
    let item = workspace.items.get(path).ok_or(Missing::NoRecord)?;
    let names = workspace.names.get();
    names
        .as_deref()
        .and_then(|names| workspace.item_def(names, path))
        .ok_or_else(|| unseen(workspace, names.as_deref(), item))
}

/// [R114-1] True if an item is test code: a unit builds it, and each unit that builds it is a
/// test build (with the `cfg` atom `test`). The record of the compiler decides; with no
/// record, why not.
pub(crate) fn test_code(workspace: &Workspace, path: &str) -> Result<bool, Missing> {
    compiled(workspace, path).map(|def| !def.outside_test).or_else(|missing| {
        // A `use` line, a macro call, an `extern` block, and an `extern crate` line have no
        // definition with their name: the units that compile their place decide.
        use semilla_syntax::ItemKind;
        let item = workspace
            .items
            .get(path)
            .filter(|item| matches!(item.kind, ItemKind::Use | ItemKind::Macro | ItemKind::Other));
        item.map_or(Err(missing.clone()), |item| {
            place_units(workspace, item).map(|units| !units.outside_test).map_err(|_| missing)
        })
    })
}

/// [R114-8] True if each unit that compiles `file` is a test build, or a unit of a test, a
/// bench, or an example target: the root file of each unit (the unit record) is the root file
/// of a target of that kind (cargo). The cause when the tree has no record or no unit compiles
/// the file.
pub(crate) fn test_target_file(workspace: &Workspace, file: &str) -> Result<bool, Missing> {
    let names = workspace.names.get().ok_or(Missing::NoRecord)?;
    let units = names
        .file_units(file)
        .ok_or_else(|| Missing::Unseen("the compiler did not see the code: no checked unit builds it".into()))?;
    let kinds: Vec<&str> = names
        .roots(file)
        .into_iter()
        .flatten()
        .filter_map(|root| workspace.targets.iter().find(|target| target.file == *root))
        .map(|target| target.kind.as_str())
        .collect();
    Ok(!units.outside_test || (!kinds.is_empty() && kinds.iter().all(|kind| matches!(*kind, "test" | "bench" | "example"))))
}

/// [R114-8] True for code of a test, a bench, or an example: test code by the compiler
/// (R114-1), or an item of a file that only units of test, bench, and example targets compile.
/// With no record, false: the answer waits for the build.
pub(crate) fn test_target_code(workspace: &Workspace, path: &str) -> bool {
    test_code(workspace, path) == Ok(true)
        || workspace
            .items
            .get(path)
            .is_some_and(|item| test_target_file(workspace, &item.file) == Ok(true))
}

/// [R114-2] The kinds of the units that build the place of an item with no definition of its
/// own (a `use` line, a macro call): the innermost definition around it, or the file tables of
/// the units. The cause when no unit builds it.
pub(crate) fn place_units(workspace: &Workspace, item: &Item) -> Result<PlaceUnits, Missing> {
    let names = workspace.names.get();
    names
        .as_deref()
        .zip(workspace.item_place(item))
        .and_then(|(names, (file, start, end))| names.place_units(&file, start, end))
        .ok_or_else(|| unseen(workspace, names.as_deref(), item))
}

/// True if the compiler built code at the place of an item: a definition that is not a
/// module contains it.
pub(crate) fn built(workspace: &Workspace, item: &Item) -> bool {
    workspace
        .names
        .get()
        .zip(workspace.item_place(item))
        .is_some_and(|(names, (file, start, end))| names.built(&file, start, end))
}

/// The effective visibility of an associated constant or type of an impl, by the compiler: the
/// member with the name whose name is in the place of the impl. Two members with one name (two
/// twins of the impl) give `true` if one of them is public.
pub(crate) fn member_public(workspace: &Workspace, impl_path: &str, name: &str) -> Result<bool, Missing> {
    let item = workspace.items.get(impl_path).ok_or(Missing::NoRecord)?;
    let names = workspace.names.get();
    names
        .as_deref()
        .zip(workspace.item_place(item))
        .and_then(|(names, (file, start, end))| {
            names
                .defs_in(&file)
                .filter(|def| def.name == name && def.kind.starts_with("associated") && def.ident.is_some_and(|(s, e)| start <= s && e <= end))
                .map(|def| def.public)
                .reduce(|one, other| one || other)
        })
        .ok_or_else(|| unseen(workspace, names.as_deref(), item))
}

/// R70.2-1 (d): the trait reference of an impl of the syntax tree, by the compiler
/// (`<X as core::ops::arith::Add>`): the identity of the impl.
pub(crate) fn impl_trait_ref(workspace: &Workspace, path: &str) -> Option<String> {
    let names = workspace.names.get()?;
    workspace.item_def(&names, path)?.trait_ref
}

/// R70.2-1 (e): the item of the trait that an item of a trait impl gives, by the compiler: the
/// path of the item of the trait, and true if it has a default. `Ok(None)`: the item is not an
/// item of a trait impl. `Err`: the tree has no record of the item (the text rule decides).
pub(crate) fn trait_item_of(workspace: &Workspace, path: &str) -> Result<Option<(String, bool)>, ()> {
    let names = workspace.names.get().ok_or(())?;
    let def = workspace.item_def(&names, path).ok_or(())?;
    Ok(def.of.map(|of| (of, def.of_default)))
}

/// R70.2-1 (f): the last names of the attributes that the compiler keeps on the item of each anchor
/// with no meaning of its own (a derive helper attribute, a tool attribute): such an attribute
/// is no macro call. `None`: no tree has a record of the item (the name list decides).
pub(crate) fn inert_attributes(trees: [&Workspace; 2], anchors: [Option<&Anchor>; 2]) -> Option<std::collections::BTreeSet<String>> {
    let mut found = std::collections::BTreeSet::new();
    let mut answered = false;
    for (workspace, anchor) in trees.into_iter().zip(anchors) {
        let Some(anchor) = anchor else { continue };
        let Some(names) = workspace.names.get() else { continue };
        let Some(def) = workspace.item_def(&names, &anchor.item) else {
            continue;
        };
        answered = true;
        found.extend(def.inert);
    }
    answered.then_some(found)
}

/// R70.2-1 (e): true if the item of a trait with the def path has a default in the tree, by the
/// record. `None`: the record has no such definition with a place (a trait of another crate).
pub(crate) fn trait_default(workspace: &Workspace, def_path: &str) -> Option<bool> {
    let names = workspace.names.get()?;
    names
        .defs
        .iter()
        .find(|def| def.path == def_path && def.span.is_some())
        .map(|def| def.of_default)
}

/// The item of the syntax tree of a definition of the record, by its def path: the smallest item
/// with the name of the definition whose place has the name of the definition.
pub(crate) fn item_of_def(workspace: &Workspace, def_path: &str) -> Option<String> {
    let names = workspace.names.get()?;
    let def = names.defs.iter().find(|def| def.path == def_path && def.ident.is_some())?;
    let (file, (start, end)) = (def.file.as_ref()?, def.ident?);
    workspace
        .items
        .values()
        .filter(|item| &item.file == file && own_name(&item.path) == def.name)
        .filter(|item| workspace.item_place(item).is_some_and(|(_, s, e)| s <= start && end <= e))
        .min_by_key(|item| item.line_end - item.line_start)
        .map(|item| item.path.clone())
}

/// The count of the identifier tokens `word` in a token text (a comment and a doc comment are
/// no identifier). `None` if the text does not parse as tokens.
fn ident_count(text: &str, word: &str) -> Option<usize> {
    use semilla_syntax::tt::{TokenStream, TokenTree};
    fn walk(stream: TokenStream, word: &str) -> usize {
        stream
            .into_iter()
            .map(|tree| match tree {
                TokenTree::Ident(ident) => usize::from(ident.to_string().trim_start_matches("r#") == word),
                TokenTree::Group(group) => walk(group.stream(), word),
                _ => 0,
            })
            .sum()
    }
    Some(walk(text.parse::<TokenStream>().ok()?, word))
}

/// R70.2-1 (c): one use of the note "this body uses …, which Semilla did not check" of the item
/// `path` (design 35), by the name record of its tree. The note names the code under a `cfg`
/// that a body uses. A use that resolves to a definition that the configuration builds is code
/// that the check of this configuration has: it gives no note (`None`). A definition that the
/// configuration does not build cannot be the target of a resolved path, so a use of the text
/// stays only if the record does not resolve each use of its name in the item; the use then
/// says so. With no record, each use stays (the text rule, R70.1-1).
///
/// The uses with a name: "`NAME` (CAUSE)" and "static `NAME` (CAUSE)". A path with `::` comes
/// from the driver (the compiler resolved it in this configuration). A use with no name (a `cfg`
/// attribute or a macro call of the body, "code that …") stays: it is code of the body itself.
pub(crate) fn cfg_use(trees: [&Workspace; 2], path: &str, entry: &str) -> Option<String> {
    // The uses come from the two versions of the body: the tree whose item has the name in its
    // text decides (the tree after the step first).
    let [first, second] = trees;
    let named = |workspace: &Workspace| -> bool {
        let rest = entry.strip_prefix("static ").unwrap_or(entry);
        let name = rest
            .strip_prefix('`')
            .and_then(|tail| tail.split_once("` ("))
            .map_or("", |(name, _)| name);
        workspace
            .items
            .get(path)
            .is_some_and(|item| ident_count(&item.text, name).unwrap_or(0) > 0)
    };
    let workspace = if !named(first) && named(second) { second } else { first };
    cfg_use_in(workspace, path, entry)
}

/// [`cfg_use`] in one tree.
fn cfg_use_in(workspace: &Workspace, path: &str, entry: &str) -> Option<String> {
    let keep = || Some(entry.to_string());
    if workspace.names.get().is_none() {
        return keep();
    }
    let rest = entry.strip_prefix("static ").unwrap_or(entry);
    let Some((name, _)) = rest.strip_prefix('`').and_then(|tail| tail.split_once("` (")) else {
        return keep();
    };
    if name.is_empty() || name.contains(['!', '#', '(', '"']) {
        return keep();
    }
    let say = |why: &str| {
        Some(match entry.rfind(')') {
            Some(at) => format!("{}; {why}){}", &entry[..at], &entry[at + 1..]),
            None => format!("{entry} ({why})"),
        })
    };
    if name.contains("::") {
        // A definition that the driver resolved in this configuration. A type keeps its use if
        // the syntax tree has a part of it with a `cfg` that the record does not have: code
        // that this configuration does not build (an `impl Drop` under a false `cfg`).
        let names = workspace.names.get()?;
        return unbuilt_part(workspace, &names, name.split('<').next().unwrap_or(name).trim())
            .then(|| say("the configuration does not build a part of it"))
            .flatten();
    }
    let said = || say("the record of the compiler does not resolve each use of the name");
    let names = workspace.names.get()?;
    let Some(item) = workspace.items.get(path) else { return keep() };
    let Some((file, start, end)) = workspace.item_place(item) else {
        return said();
    };
    // The uses of the name in the text: its identifiers less the names of the definitions in
    // the item (the name of the item itself is no use).
    let defined = names
        .defs_in(&file)
        .filter(|def| def.name == name && def.ident.is_some_and(|(s, e)| start <= s && e <= end))
        .count();
    let count = ident_count(&item.text, name).unwrap_or(usize::MAX).saturating_sub(defined);
    if count == 0 {
        // No use in the text: the driver named code of the body (the type check or the
        // expansion gives it), so the compiler built it. The definitions of the record with the
        // name decide as a path of the driver: a part that the configuration does not build
        // keeps the use.
        let found: Vec<&Def> = names.defs.iter().filter(|def| def.name == name && def.span.is_some()).collect();
        if found.is_empty() {
            return said();
        }
        return found
            .iter()
            .any(|def| unbuilt_part(workspace, &names, &def.path))
            .then(|| say("the configuration does not build a part of it"))
            .flatten();
    }
    match meanings(workspace, &file, start, end, name) {
        Some(found) if found.len() >= count => None,
        _ => said(),
    }
}

/// True if the syntax tree has a part of the type `path` with a `cfg` attribute that the record
/// of the tree does not have (the configuration does not build it): an impl in the module of
/// the type whose self type has the name of the type, a field, or a variant. The syntax tree
/// only finds the place; the record decides if the compiler built it.
fn unbuilt_part(workspace: &Workspace, names: &NameIndex, path: &str) -> bool {
    let Some((module, name)) = path.rsplit_once("::") else { return false };
    let head = |impl_path: &str| -> Option<String> {
        let (owner, header) = impl_path.split_once("::impl ")?;
        let header = header.split('#').next().unwrap_or(header).trim_start_matches('<');
        let ty = header.split(" as ").next().unwrap_or(header);
        let ty = ty.split('<').next().unwrap_or(ty).trim();
        (owner == module).then(|| ty.rsplit("::").next().unwrap_or(ty).to_string())
    };
    workspace.items.values().any(|item| {
        let has_cfg = item.attrs.iter().any(|attr| crate::facts::attribute_name(attr).as_deref() == Some("cfg"));
        let part = match item.kind {
            semilla_syntax::ItemKind::Impl => head(&item.path).as_deref() == Some(name),
            _ => item
                .path
                .strip_prefix(path)
                .is_some_and(|rest| rest.starts_with('.') || rest.starts_with("::")),
        };
        has_cfg
            && part
            && workspace.item_def(names, &item.path).is_none()
            && workspace
                .item_place(item)
                .is_none_or(|(file, start, end)| !names.built(&file, start, end))
    })
}

/// R70.2-1 (c): what each name of a range means by the compiler: for each name with the text
/// `word`, the definition or a local binding. `None`: the tree has no record of the range.
pub(crate) fn meanings(workspace: &Workspace, file: &str, start: usize, end: usize, word: &str) -> Option<Vec<Option<Def>>> {
    let names = workspace.names.get()?;
    // The place of an item of the syntax tree starts at its doc comments and attributes; the
    // place of the definition starts after them.
    let inner = names
        .defs_in(file)
        .any(|def| def.kind != "module" && def.span.is_some_and(|(s, e)| start <= s && e <= end));
    if !names.built(file, start, end) && !names.built(file, start, start + 1) && !inner {
        return None;
    }
    let text = workspace.rust_files.get(file)?;
    Some(
        names
            .targets_in(file, start, end)
            .filter(|(s, e, _)| text.get(*s..*e).is_some_and(|name| name.trim_start_matches("r#") == word))
            .map(|(_, _, target)| match target {
                Target::Local => None,
                Target::Def(at) => Some(names.defs[at].clone()),
            })
            .collect(),
    )
}

/// A name record for a workspace of a test (design 70): one definition for each listed item at
/// the place of the item, with its fields.
#[cfg(test)]
pub(crate) mod testing {
    use semilla_core::namerec::{NameIndex, Record, RecordCfg, RecordDef};
    use semilla_syntax::{ItemKind, Workspace};

    /// The words of a text with their byte ranges.
    pub(crate) fn words(text: &str) -> Vec<(usize, usize, String)> {
        let bytes = text.as_bytes();
        let mut out = Vec::new();
        let mut at = 0;
        while at < bytes.len() {
            if bytes[at] == b'_' || bytes[at].is_ascii_alphabetic() {
                let start = at;
                while at < bytes.len() && (bytes[at] == b'_' || bytes[at].is_ascii_alphanumeric()) {
                    at += 1;
                }
                out.push((start, at, text[start..at].to_string()));
            } else {
                at += 1;
            }
        }
        out
    }

    /// [R116-3] The paths of a name record that a test wants the compiler to give for a text:
    /// each word of `locals` names a local (a binding or a use), in the file of index 0.
    pub(crate) fn local_paths(text: &str, locals: &[&str]) -> Vec<[i64; 4]> {
        words(text)
            .into_iter()
            .filter(|(_, _, word)| locals.contains(&word.as_str()))
            .map(|(start, end, _)| [0, crate::num::count_i64(start), crate::num::count_i64(end), -1])
            .collect()
    }

    /// [R116-3] The front end record of the item tree of `ws` (`give_front`) and the name record
    /// that a test wants the compiler to give for `src/lib.rs`: each word of `locals` names a
    /// local. The workspace gets the two indexes.
    pub(crate) fn give_locals(ws: &Workspace, locals: &[&str]) {
        give_front(ws, &[]);
        let text = ws.rust_files.get("src/lib.rs").cloned().unwrap_or_default();
        let record = Record {
            f: vec!["src/lib.rs".into()],
            p: local_paths(&text, locals),
            ..Record::default()
        };
        ws.names.set(Some(std::sync::Arc::new(NameIndex::new([("demo.lib.aaaa", &record)]))));
    }

    /// One definition of a test record.
    #[derive(Default)]
    pub(crate) struct TestDef<'a> {
        pub item: &'a str,
        pub public: bool,
        pub unsafe_def: bool,
        pub under_cfg: bool,
        pub trait_ref: Option<&'a str>,
        pub of: Option<(&'a str, bool)>,
        pub inert: &'a [&'a str],
        /// The units that compile the item.
        pub build: Build,
    }

    /// The units that compile an item of a test record.
    #[derive(Clone, Copy, Default, PartialEq, Eq)]
    pub(crate) enum Build {
        /// The library unit and its test build.
        #[default]
        Each,
        /// Only the test build of the library (a module under `cfg(test)`).
        TestOnly,
    }

    /// The answer of the compiler for the items of a test tree (the oracle of a test).
    #[derive(Clone, Copy, Default)]
    pub(crate) struct Compiled<'a> {
        /// The items whose effective visibility is public: a different crate can name them.
        pub public: &'a [&'a str],
        /// The effective visibility of each item is public, but for `private` and a macro (a
        /// `macro_rules` macro with no export).
        pub all_public: bool,
        /// The items that no different crate can name, each with the items in it.
        pub private: &'a [&'a str],
        /// The items that only the test build compiles, each with the items in it.
        pub test_only: &'a [&'a str],
        /// The items that no checked unit compiles (a false `cfg`), each with the items in it.
        pub unseen: &'a [&'a str],
        /// The unit is a binary: no unit of a library compiles the items.
        pub binary: bool,
        /// [R114-6] The names of the imports of the modules, in the front end record.
        pub exports: &'a [TestExport<'a>],
    }

    impl Compiled<'_> {
        /// True if `path` is one of `paths` or an item in one of them.
        fn within(paths: &[&str], path: &str) -> bool {
            paths.iter().any(|outer| {
                path.strip_prefix(outer)
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with("::") || rest.starts_with('.'))
            })
        }

        /// The record of each item of `ws` that has a definition of the compiler: each item but a
        /// `use` line and a macro call.
        pub(crate) fn give(self, ws: &Workspace) {
            let defs: Vec<TestDef> = ws
                .items
                .values()
                .filter(|item| item.kind != ItemKind::Use && (item.kind != ItemKind::Macro || item.macro_definition))
                .filter(|item| !Self::within(self.unseen, &item.path))
                .map(|item| TestDef {
                    item: &item.path,
                    public: ((self.all_public && item.kind != ItemKind::Macro) || self.public.contains(&item.path.as_str()))
                        && !Self::within(self.private, &item.path),
                    // An item of a trait impl gives an item of the trait.
                    of: (item.path.contains("::<") && item.path.contains(" as ")).then_some((item.path.as_str(), false)),
                    build: if Self::within(self.test_only, &item.path) {
                        Build::TestOnly
                    } else {
                        Build::Each
                    },
                    ..TestDef::default()
                })
                .collect();
            give_unit(ws, &defs, &[], if self.binary { "demo.bin.aaaa" } else { "demo.lib.aaaa" });
            // The front end record of the same build: the definitions, with no import.
            if ws.front.get().is_none() {
                give_exports(ws, &[], self.exports);
            }
        }
    }

    /// The kind of the definition of an item, as the compiler names it.
    fn kind_of(ws: &Workspace, item: &semilla_syntax::Item) -> &'static str {
        let in_module = item
            .path
            .rsplit_once("::")
            .is_none_or(|(owner, _)| !owner.contains("::") || ws.items.get(owner).is_some_and(|owner| owner.kind == ItemKind::Mod));
        match item.kind {
            ItemKind::Impl => "implementation",
            ItemKind::Fn => "function",
            ItemKind::Trait => "trait",
            ItemKind::Enum => "enum",
            ItemKind::Mod => "module",
            ItemKind::Field => "field",
            ItemKind::Variant => "variant",
            ItemKind::Static => "static",
            ItemKind::Macro => "macro",
            ItemKind::Const if !in_module => "associated constant",
            ItemKind::Type if !in_module => "associated type",
            ItemKind::Const => "constant",
            ItemKind::Type => "type alias",
            ItemKind::Struct | ItemKind::Use | ItemKind::Other => "struct",
        }
    }

    /// The record of one unit: the definitions `defs` of `ws`; `removed`: the names of the items
    /// that a false `cfg` removes.
    fn record<'a>(ws: &Workspace, defs: impl Iterator<Item = &'a TestDef<'a>>, removed: &[&str]) -> Record {
        let mut record = Record::default();
        for def in defs {
            let item = &ws.items[def.item];
            let (file, start, end) = ws.item_place(item).expect("the place of a test item");
            let f = crate::num::count_i64(if let Some(at) = record.f.iter().position(|known| *known == file) {
                at
            } else {
                record.f.push(file.clone());
                record.f.len() - 1
            });
            let mut entry = RecordDef {
                p: def.item.to_string(),
                n: super::own_name(def.item).to_string(),
                k: kind_of(ws, item).to_string(),
                s: Some([f, crate::num::count_i64(start), crate::num::count_i64(end)]),
                i: Some([f, crate::num::count_i64(start), crate::num::count_i64(end)]),
                v: if def.public { "e".into() } else { String::new() },
                u: def.unsafe_def,
                c: def.under_cfg,
                t: def.trait_ref.map(str::to_string),
                o: def.of.is_some_and(|(_, default)| default),
                h: def.inert.iter().map(std::string::ToString::to_string).collect(),
                ..RecordDef::default()
            };
            if let Some((of, _)) = def.of {
                record.d.push(RecordDef {
                    p: of.to_string(),
                    k: "associated function".into(),
                    ..RecordDef::default()
                });
                entry.r = Some(record.d.len() - 1);
            }
            record.d.push(entry);
        }
        record.c.extend(removed.iter().map(|name| RecordCfg {
            r: [0, 0, 0],
            v: false,
            k: "cfg".into(),
            t: "unix".into(),
            s: (*name).to_string(),
        }));
        if record.f.is_empty() {
            record.f.push("src/lib.rs".into());
        }
        record
    }

    /// The record of the items `defs` of `ws`; `removed`: the names of the items that a false
    /// `cfg` removes. The workspace gets the index of the record of the library unit, and of the
    /// test unit when a definition is test code.
    pub(crate) fn give(ws: &Workspace, defs: &[TestDef], removed: &[&str]) {
        give_unit(ws, defs, removed, "demo.lib.aaaa");
    }

    /// `give` with the target of the unit that is not a test build.
    fn give_unit(ws: &Workspace, defs: &[TestDef], removed: &[&str], target: &str) {
        let library = record(ws, defs.iter().filter(|def| def.build == Build::Each), removed);
        let index = if defs.iter().any(|def| def.build == Build::TestOnly) {
            let test = record(ws, defs.iter(), removed);
            NameIndex::new([(target, &library), ("demo.test.bbbb", &test)])
        } else {
            NameIndex::new([(target, &library)])
        };
        ws.names.set(Some(std::sync::Arc::new(index)));
    }

    /// [R114-7] The unit records of a test tree: one unit for each target of cargo, whose file
    /// table is its root file, with no definition. A test and a bench target are test builds.
    pub(crate) fn give_units(ws: &Workspace) {
        let units: Vec<(String, &str, Record)> = ws
            .targets
            .iter()
            .enumerate()
            .map(|(at, target)| {
                let kind = match target.kind.as_str() {
                    "test" | "bench" => "test",
                    "lib" => "lib",
                    _ => "bin",
                };
                let record = Record {
                    f: vec![target.file.clone()],
                    ..Record::default()
                };
                (format!("{}.{kind}.{at}", target.package), target.file.as_str(), record)
            })
            .collect();
        let index = NameIndex::rooted(units.iter().map(|(target, root, record)| (target.as_str(), *root, record)));
        ws.names.set(Some(std::sync::Arc::new(index)));
    }

    /// [R112.2-1] The front end record that a test wants the compiler to give for `ws`: each
    /// module, type, function, trait, and constant of the item tree outside an impl at its place,
    /// as the definition of its name in its module, and each name of `names` (a module, a name,
    /// and the def path of its item: the name of a `use` line). The workspace gets the index of
    /// the record.
    pub(crate) fn give_front(ws: &Workspace, names: &[(&str, &str, &str)]) {
        give_exports(ws, names, &[]);
    }

    /// [R114-6] One name that a test wants the resolver to give a module of a library: the
    /// module, the name, the def path of its item, the line of its import in `file`, the glob
    /// mark, and the visibility `pub`.
    #[derive(Clone, Copy)]
    pub(crate) struct TestExport<'a> {
        pub module: &'a str,
        pub name: &'a str,
        pub path: &'a str,
        pub file: &'a str,
        pub line: usize,
        pub glob: bool,
        pub public: bool,
    }

    /// `give_front` with the names `exports` of the imports of the modules.
    pub(crate) fn give_exports(ws: &Workspace, names: &[(&str, &str, &str)], exports: &[TestExport]) {
        use semilla_core::front::{FrontIndex, FrontState, Record, RecordItem, RecordName};
        use semilla_syntax::ItemKind;
        let mut record = Record::default();
        for item in ws.items.values().filter(|item| !item.path.contains(['<', '!', '.'])) {
            let (kind, space) = match item.kind {
                ItemKind::Mod => ("module", "t"),
                ItemKind::Struct | ItemKind::Enum | ItemKind::Type => ("struct", "t"),
                ItemKind::Trait => ("trait", "t"),
                ItemKind::Fn => ("function", "v"),
                ItemKind::Const | ItemKind::Static => ("constant", "v"),
                _ => continue,
            };
            record.items.push(RecordItem {
                p: item.path.clone(),
                k: kind.to_string(),
                s: (item.file.clone(), item.line_start, item.col_start),
                ..RecordItem::default()
            });
            if let Some((module, name)) = item.path.rsplit_once("::") {
                record.names.push(RecordName {
                    m: module.to_string(),
                    n: name.to_string(),
                    s: space.to_string(),
                    p: item.path.clone(),
                    w: "d".to_string(),
                    // The test gives no visibility of a definition: the visibility of its module.
                    v: Some(module.to_string()),
                    u: None,
                });
            }
        }
        record.names.extend(names.iter().map(|(module, name, path)| {
            RecordName {
                m: (*module).to_string(),
                n: (*name).to_string(),
                s: if path.rsplit("::").next().is_some_and(|last| last.starts_with(char::is_uppercase)) {
                    "t"
                } else {
                    "v"
                }
                .to_string(),
                p: (*path).to_string(),
                w: "u".to_string(),
                v: Some((*module).to_string()),
                u: None,
            }
        }));
        record.names.extend(exports.iter().map(|export| RecordName {
            m: export.module.to_string(),
            n: export.name.to_string(),
            s: "t".to_string(),
            p: export.path.to_string(),
            w: if export.glob { "g" } else { "u" }.to_string(),
            v: Some(if export.public { "pub".to_string() } else { export.module.to_string() }),
            u: Some((export.file.to_string(), export.line, 0)),
        }));
        ws.front.set(Some(std::sync::Arc::new(FrontState::Index(FrontIndex::new([&record])))));
    }
}
