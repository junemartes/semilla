//! The owner of each changed MIR body (design 8.16, invariants I1 and I2).
//!
//! Each MIR body with a different normal form, and each body on one side only, must have an
//! owner in the report:
//! 1. a fact of the step is the cause by evidence: the callee list, a named const,
//!    an included file, an expanded macro, or a new method;
//! 2. else each build input fact of the step that can reach the crate of the body owns the body
//!    (a build script, a manifest key, a cargo or toolchain configuration file, a file that a
//!    crate reads at build time);
//! 3. else a new fact "indirect change, cause not known" owns the body.
//!
//! The final assertion [`check`] makes sure that no path removes a changed body from the report.

use std::collections::{BTreeMap, BTreeSet};

use semilla_core::{Anchor, Fact, Step, StepFacts};
use semilla_syntax::{ItemKind, Workspace};

use crate::checks::BodyIndex;
use crate::{BodyComparison, BodyStatus, ItemFacts};

mod assign;

/// The inputs of the owner assignment.
pub struct Input<'a> {
    pub step: &'a Step,
    pub bodies: &'a [BodyComparison],
    pub body_index: &'a BodyIndex,
    pub before: &'a Workspace,
    pub after: &'a Workspace,
    pub callees: Option<&'a BTreeMap<String, ItemFacts>>,
    /// The definitions of the two sides (design 44), for the symbol links.
    pub defs: &'a [crate::DefMap; 2],
    /// The old path → the new path of each item that N1 maps.
    pub renames: &'a BTreeMap<String, String>,
    /// The changed expansions of the macro calls (the compiled mode, R73.2-1).
    pub expansions: &'a [crate::expand::Link],
}

/// True if the body is the `main` function of the test harness (see
/// [`crate::is_test_harness_main`]), and it exists on one side only.
///
/// Such a body needs no owner. It shows only that a test target starts or stops to exist. The
/// change of the files or of the manifest that causes this is a fact of the step, and each test
/// of the target has its own body with the full check. The record of the harness does not hold
/// the list of the tests, so an added or a removed test does not change it.
///
/// A harness with a different text on the two sides is not in this rule: its test runner
/// changed. It goes through the usual owner rules, and it gets a fact with no known cause.
fn is_harness(body: &BodyComparison) -> bool {
    crate::is_test_harness_main(&body.name) && matches!(body.status, BodyStatus::BeforeOnly | BodyStatus::AfterOnly)
}

/// The changed bodies: a different normal form, or a body on one side only.
fn changed(bodies: &[BodyComparison]) -> impl Iterator<Item = &BodyComparison> {
    bodies.iter().filter(|body| !matches!(body.status, BodyStatus::Equal { .. }))
}

/// The changed bodies with no edit for each item.
type NoEdit = BTreeMap<String, Vec<(String, BTreeSet<(usize, crate::mirmap::Mapped)>)>>;

/// Assigns an owner to each changed body. It adds the body to the `affected` list of its fact,
/// and adds the facts for the bodies with no known cause.
pub fn assign(input: &Input, report: &mut StepFacts) {
    assign::run(input, report);
}

/// The most bodies with no edit of one crate that get a fact each (design 40.3).
const CRATE_BODIES: usize = 3;

/// The most display texts in the fact of a body (design 40.3).
const BODY_TEXTS: usize = 3;

/// The fact of the nodes of the MIR elements with no owner in one body (design 40.3): the
/// outermost nodes, at most `BODY_TEXTS` display texts.
fn body_fact(report: &mut StepFacts, name: &str, nodes: &BTreeSet<(usize, crate::mirmap::Mapped)>) {
    let anchor = Anchor::item(name);
    // The outermost nodes of each side, and a node with the same text on the two sides one time
    // (the new side).
    let inside = |(side, node): &(usize, crate::mirmap::Mapped), (other_side, other): &(usize, crate::mirmap::Mapped)| {
        side == other_side && node != other && node.file == other.file && other.start <= node.start && node.end <= other.end
    };
    let outer: Vec<&(usize, crate::mirmap::Mapped)> = nodes.iter().filter(|node| !nodes.iter().any(|other| inside(node, other))).collect();
    let new_texts: BTreeSet<&str> = outer.iter().filter(|(side, _)| *side == 1).map(|(_, node)| node.text.as_str()).collect();
    let mut kept: Vec<&(usize, crate::mirmap::Mapped)> = outer
        .into_iter()
        .filter(|(side, node)| *side == 1 || !new_texts.contains(node.text.as_str()))
        .collect();
    kept.sort_by(|(a, x), (b, y)| b.cmp(a).then(x.start.cmp(&y.start)));
    let mut texts: Vec<String> = kept
        .iter()
        .map(|(side, node)| format!("`{}`{}", node.text, if *side == 0 { " (before the step)" } else { "" }))
        .collect();
    texts.dedup();
    let more = texts.len().saturating_sub(BODY_TEXTS);
    texts.truncate(BODY_TEXTS);
    let list = if more > 0 {
        format!("{}, and {more} more", texts.join(", "))
    } else {
        texts.join(", ")
    };
    report.facts.push(Fact {
        id: format!("f{}", report.facts.len() + 1),
        at: Some(anchor),
        file: kept.first().map(|(_, node)| node.file.clone()),
        part: "indirect change".into(),
        description: format!("the compiled code of `{name}` changes with no edit at its place: {list}"),
        affected: vec![name.to_string()],
        ..Default::default()
    });
}

/// Invariant I4: the compiler and the syntax tree must read the same code. A changed body whose
/// MIR span is in a Rust file of the tree that the loader did not parse (for example a file that
/// `include!` reads), or in another file than its syntax item, gets a fact.
pub fn source_files(input: &Input, report: &mut StepFacts) {
    for body in changed(input.bodies) {
        let Some((file, _)) = &body.span else { continue };
        let ws = if body.status == BodyStatus::BeforeOnly {
            input.before
        } else {
            input.after
        };
        // The file name does not decide: each file of the tree that the compiler reads is code.
        if !(ws.files.contains_key(file) || ws.rust_files.contains_key(file)) {
            continue;
        }
        let item = input.body_index.item_of(body);
        let name = item.clone().unwrap_or_else(|| body.name.clone());
        let moved = || item.as_ref().and_then(|item| ws.items.get(item)).is_some_and(|it| it.file != *file);
        if ws.parsed_files.contains(file) && !moved() {
            continue;
        }
        let anchor = Anchor::item(&name);
        report.facts.push(Fact {
            positions: Vec::new(),
            id: format!("f{}", report.facts.len() + 1),
            at: Some(anchor),
            file: Some(file.clone()),
            part: "source file".into(),
            description: format!("the compiler reads this item from another file: `{name}` ({file})"),
            affected: vec![name.clone()],
        });
    }
}

/// True for a body `<TYPE as TRAIT>::method` of a type that derives the trait.
fn is_derived(name: &str, ws: &Workspace) -> bool {
    let Some((ty, trait_path)) = name
        .strip_prefix('<')
        .and_then(|rest| rest.split_once(">::"))
        .and_then(|(inner, _)| inner.split_once(" as "))
    else {
        return false;
    };
    let trait_name = trait_path.rsplit("::").next().unwrap_or(trait_path);
    let ty = ty.split('<').next().unwrap_or(ty);
    ws.items.get(ty).is_some_and(|item| crate::facts::derives_trait(&item.attrs, trait_name))
}

/// Adds a body to the `affected` list of its owner.
fn record(report: &mut StepFacts, index: usize, name: &str) {
    let Some(fact) = report.facts.get_mut(index) else { return };
    if !fact.affected.iter().any(|known| known == name) {
        fact.affected.push(name.to_string());
        fact.affected.sort();
    }
}

/// The fact that causes the change of a body with no text edit, by evidence.
fn evidence(
    input: &Input,
    report: &StepFacts,
    body: &BodyComparison,
    name: &str,
    owned: &BTreeMap<String, usize>,
    assoc: &BTreeMap<String, (String, String)>,
    symbols: bool,
) -> Option<usize> {
    Evidence {
        input,
        report,
        body,
        name,
        owned,
        assoc,
        symbols,
    }
    .find()
}

/// The inputs of [`evidence`] for one body.
#[derive(Clone, Copy)]
struct Evidence<'a> {
    input: &'a Input<'a>,
    report: &'a StepFacts,
    body: &'a BodyComparison,
    name: &'a str,
    owned: &'a BTreeMap<String, usize>,
    assoc: &'a BTreeMap<String, (String, String)>,
    symbols: bool,
}

impl Evidence<'_> {
    /// The first rule that gives an owner, in the order of the rules.
    fn find(&self) -> Option<usize> {
        let Evidence {
            input,
            report,
            body,
            name,
            owned,
            assoc,
            symbols,
        } = *self;
        let item = input.after.items.get(name).or_else(|| input.before.items.get(name));
        // An associated constant has no item: its text comes from the impl or the trait.
        let text = item
            .map(|item| item.text.as_str())
            .or_else(|| assoc.get(name).map(|(_, text)| text.as_str()))
            .unwrap_or("");
        let words = crate::hints::words(text);

        // 0. The compiler reads the body from a changed file that the loader does not parse (a file
        //    that `include!` reads): the file fact owns it.
        if let Some((file, _)) = &body.span
            && let Some(index) = report.facts.iter().position(|fact| {
                fact.file.as_deref() == Some(file.as_str()) && fact.at.is_none() && !crate::files::is_mode_fact(input.before, input.after, fact)
            })
        {
            return Some(index);
        }

        // 1. A named const or static whose MIR changed: its value is inside this body. Since design
        //    44, only for a body with no symbol data (rules 1, 1b, and 4 are symbol links).
        for (other, owner) in owned.iter().filter(|_| !symbols) {
            let kind = input
                .after
                .items
                .get(other)
                .or_else(|| input.before.items.get(other))
                .map(|item| item.kind);
            if matches!(kind, Some(ItemKind::Const | ItemKind::Static)) || assoc.contains_key(other) {
                let short = other.rsplit("::").next().unwrap_or(other);
                if words.contains(&short) {
                    return Some(*owner);
                }
            }
        }
        if let Some(owner) = self.const_fn_owner(item, &words) {
            return Some(owner);
        }
        if let Some(owner) = item.and_then(|item| self.included_owner(item)) {
            return Some(owner);
        }
        if !input.expansions.is_empty()
            && let Some(owner) = self.expansion_owner()
        {
            return Some(owner);
        }

        None
    }

    /// Rule 1b: a constant or a static whose initializer runs a `const fn` that has an owner
    /// in this step. The compiler evaluates the initializer, so the MIR of the constant holds
    /// the value, and not the call. The path is: the text of the constant names a `const fn`,
    /// and the MIR callee lists go from that function to the changed function.
    fn const_fn_owner(&self, item: Option<&semilla_syntax::Item>, words: &[&str]) -> Option<usize> {
        let Evidence {
            input,
            name,
            owned,
            assoc,
            symbols,
            ..
        } = *self;
        let constant = item.is_some_and(|item| matches!(item.kind, ItemKind::Const | ItemKind::Static)) || assoc.contains_key(name);
        let map = input.callees.filter(|_| constant && !symbols)?;
        {
            let is_const_fn = |it: &semilla_syntax::Item| {
                it.kind == ItemKind::Fn
                    && it
                        .text
                        .split("fn ")
                        .next()
                        .is_some_and(|head| crate::hints::words(head).contains(&"const"))
            };
            let mut reached: Vec<&str> = input
                .after
                .items
                .values()
                .filter(|it| is_const_fn(it) && words.contains(&it.path.rsplit("::").next().unwrap_or(&it.path)))
                .map(|it| it.path.as_str())
                .collect();
            let mut next = 0;
            while let Some(current) = reached.get(next).copied() {
                if let Some(owner) = owned.get(current) {
                    return Some(*owner);
                }
                for callee in map.get(current).into_iter().flat_map(|facts| &facts.callees) {
                    if !reached.contains(&callee.as_str()) {
                        reached.push(callee);
                    }
                }
                next += 1;
            }
        }
        None
    }

    /// Rule 2: an included file that changed: `include_str!`, `include_bytes!`, `include!`.
    fn included_owner(&self, item: &semilla_syntax::Item) -> Option<usize> {
        let Evidence { input, report, .. } = *self;
        for file in included_files(&item.text, &item.file) {
            if let Some(index) = report.facts.iter().position(|fact| {
                fact.file.as_deref() == Some(file.as_str())
                    && fact.part != "indirect change"
                    && !crate::files::is_mode_fact(input.before, input.after, fact)
            }) {
                return Some(index);
            }
        }
        // A computed path (`concat!(env!("CARGO_MANIFEST_DIR"), "/notes.md")`) that has the name of
        // a changed file.
        if let Some(index) = report.facts.iter().position(|fact| {
            fact.at.is_none()
                && fact.part != "indirect change"
                && !crate::files::is_mode_fact(input.before, input.after, fact)
                && fact
                    .file
                    .as_deref()
                    .is_some_and(|file| !file.as_bytes().ends_with(b".rs") && reads_file(&item.text, &item.file, file))
        }) {
            return Some(index);
        }
        None
    }

    /// Rule 3: a changed expansion of a call that the body holds, or of the call that makes the
    /// body (R73.2-1). Its owner is a changed input of the call: a definition of its chain (the
    /// macro of the call, a macro that its code calls at each depth, also a call in its input)
    /// by its place in the tree, or a changed file that its code reads (R63.9-6). The expansion
    /// line of the fact shows the change of the code, so the body needs no reason of its own.
    fn expansion_owner(&self) -> Option<usize> {
        let Evidence { input, report, name, .. } = *self;
        // The body of the item that holds the call, or of an item or a closure inside it (a
        // constant of the code of the call: `shop::size::DATA`).
        let at_body = |link: &&crate::expand::Link| link.items.iter().any(|item| name == item || name.starts_with(&format!("{item}::")));
        let trees = [input.before, input.after];
        for link in input.expansions.iter().filter(at_body) {
            for (side, file, line, proc) in &link.defs {
                if crate::inputs::file_state(trees, file) != crate::inputs::State::Changed {
                    continue;
                }
                // The definition is an item of the tree: the step has no edit of it.
                if crate::inputs::item_at(trees[*side], file, *line).is_some() && !proc {
                    continue;
                }
                // A file that Semilla does not parse (a path dependency that is not a member), or
                // a proc macro: the fact of the file, else the fact of a changed file of its
                // package.
                let files = if *proc {
                    crate::inputs::changed_files(trees, &crate::inputs::package_dir(trees, file).unwrap_or_default())
                } else {
                    vec![file.clone()]
                };
                for changed in files {
                    if let Some(index) = report.facts.iter().position(|fact| {
                        fact.file.as_deref() == Some(changed.as_str())
                            && fact.at.is_none()
                            && fact.part != "indirect change"
                            && !crate::files::is_mode_fact(input.before, input.after, fact)
                    }) {
                        return Some(index);
                    }
                }
            }
            for file in &link.reads {
                if let Some(index) = report.facts.iter().position(|fact| {
                    fact.file.as_deref() == Some(file.as_str())
                        && fact.at.is_none()
                        && fact.part != "indirect change"
                        && !crate::files::is_mode_fact(input.before, input.after, fact)
                }) {
                    return Some(index);
                }
            }
        }
        None
    }
}

/// An associated constant (batch 5n, A2): a body with no item of its own whose MIR span is in an
/// impl or a trait that has a constant with the name. Returns the path of that parent item and
/// the text of the constant.
fn assoc_const(input: &Input, body: &BodyComparison) -> Option<(String, String)> {
    use ast::HasName;
    use semilla_syntax::rs::{ast, compare, parse_item};
    let (file, line) = body.span.as_ref()?;
    // A body in the constant (a closure, an inline constant) is not the constant.
    let short = body.name.rsplit("::").next().filter(|short| !short.starts_with('{'))?;
    let ws = if body.status == BodyStatus::BeforeOnly {
        input.before
    } else {
        input.after
    };
    let inside = |item: &&semilla_syntax::Item| {
        (file.ends_with(&item.file) || item.file.ends_with(file.as_str())) && item.line_start <= *line && *line <= item.line_end
    };
    let parent = ws
        .items
        .values()
        .filter(|item| matches!(item.kind, ItemKind::Impl | ItemKind::Trait))
        .filter(inside)
        .min_by_key(|item| item.line_end - item.line_start)?;
    let list = match parse_item(&parent.source)? {
        ast::Item::Impl(value) if parent.kind == ItemKind::Impl => value.assoc_item_list()?,
        ast::Item::Trait(value) if parent.kind == ItemKind::Trait => value.assoc_item_list()?,
        _ => return None,
    };
    let text = list.assoc_items().find_map(|member| match member {
        ast::AssocItem::Const(constant) if constant.name().is_some_and(|name| name.text() == short) => Some(compare(&constant)),
        _ => None,
    })?;
    Some((parent.path.clone(), text))
}

/// A callee of the body that has an owner in this step and a changed MIR signature (batch 5n,
/// A1). The MIR signature of a function shows the type behind an `impl Trait` return type. A
/// change of that type changes the MIR of each caller, with no edit of the text of the caller.
/// The MIR callee list of the body is the path from the body to the changed item.
///
/// A callee with the same MIR signature is not a cause: its body is not a part of the MIR of
/// the caller, so the body gets the fact "indirect change, cause not known".
fn changed_callee(input: &Input, name: &str, owner_map: &BTreeMap<String, usize>) -> Option<usize> {
    let map = input.callees?;
    map.get(name)?.callees.iter().find_map(|callee| {
        let owner = owner_map.get(callee)?;
        map.get(callee).filter(|facts| facts.signature_changed).map(|_| *owner)
    })
}

/// The build input facts of the step (brief 5f, B2), each with the crates that it can reach.
/// `None` is each crate. This is an allow list of fact kinds (invariant I3): a fact of another
/// kind is not a cause, and the body gets the fact "indirect change, cause not known".
///
/// - A manifest key that is not a descriptive package key: the package and the crates that depend
///   on it. A workspace manifest, `Cargo.lock`, a cargo configuration file, and a toolchain file
///   reach each crate.
/// - A build script: its package and the crates that depend on it.
/// - A file that a crate reads at build time: that crate and the crates that depend on it.
fn build_inputs(input: &Input, report: &StepFacts) -> Vec<(usize, Option<BTreeSet<String>>)> {
    let crates: Vec<&semilla_syntax::CrateInfo> = input.before.crates.iter().chain(&input.after.crates).collect();
    // A crate and the crates that depend on it.
    let dependents = |start: String| -> BTreeSet<String> {
        let mut found = BTreeSet::from([start]);
        loop {
            let more: Vec<String> = crates
                .iter()
                .filter(|krate| !found.contains(&krate.name) && krate.deps.iter().any(|dep| found.contains(dep)))
                .map(|krate| krate.name.clone())
                .collect();
            if more.is_empty() {
                return found;
            }
            found.extend(more);
        }
    };
    // The package of a file: the member crate with the longest folder that contains the file. A
    // file of no member folder (the workspace root) has no package.
    let package = |file: &str| {
        crates
            .iter()
            .filter(|krate| !krate.dir.is_empty() && krate.dir != "." && file.starts_with(&format!("{}/", krate.dir)))
            .max_by_key(|krate| krate.dir.len())
            .map(|krate| krate.name.clone())
    };
    let mut out = Vec::new();
    for (index, fact) in report.facts.iter().enumerate() {
        let Some(file) = fact.file.as_deref().filter(|_| fact.at.is_none() && fact.part != "indirect change") else {
            continue;
        };
        // A file mode changes no body (batch 6a, B4).
        if crate::files::is_mode_fact(input.before, input.after, fact) {
            continue;
        }
        let name = file.rsplit('/').next().unwrap_or(file);
        if semilla_syntax::datafiles::is_manifest(file) {
            let key = fact.part.split_once(':').map_or("", |(_, key)| key);
            let read = crate::files::package_key_reader(input.before, input.after, key).is_some();
            if fact.description.ends_with(": format only") || !(crate::files::is_build_key(&fact.part) || read) {
                continue;
            }
            match package(file).filter(|_| name == "Cargo.toml") {
                Some(krate) => out.push((index, Some(dependents(krate)))),
                None => out.push((index, None)),
            }
        } else if let Some(krate) = crate::files::build_script_of(input.after, file).or_else(|| crate::files::build_script_of(input.before, file)) {
            out.push((index, Some(dependents(krate))));
        } else if !file.as_bytes().ends_with(b".rs")
            && let Some((reader, _)) = build_reader(input.before, input.after, file)
        {
            out.push((index, package(&reader).map(dependents)));
        }
    }
    out
}

/// The files that an item includes, relative to the workspace root. The path of the macro is
/// relative to the folder of the file that contains the call.
#[must_use]
pub fn included_files(text: &str, file: &str) -> Vec<String> {
    let mut found = Vec::new();
    for name in ["include_str", "include_bytes", "include"] {
        for (start, _) in text.match_indices(name) {
            let before = text[..start].chars().next_back();
            if before.is_some_and(|c| c.is_alphanumeric() || c == '_') {
                continue;
            }
            let rest = text[start + name.len()..].trim_start();
            let Some(rest) = rest.strip_prefix('!') else { continue };
            let rest = rest.trim_start().trim_start_matches(['(', '[', '{']).trim_start();
            let Some(rest) = rest.strip_prefix('"') else { continue };
            let Some(end) = rest.find('"') else { continue };
            let relative = &rest[..end];
            let dir = file.rsplit_once('/').map_or("", |(dir, _)| dir);
            found.push(normalize(&if dir.is_empty() {
                relative.to_string()
            } else {
                format!("{dir}/{relative}")
            }));
        }
    }
    found
}

/// True if the Rust text reads `file` at build time with `include_str!`, `include_bytes!`, or
/// `include!`: a literal path that resolves to the file, or a macro call that has the file name
/// in a computed path (`concat!(env!("CARGO_MANIFEST_DIR"), "/notes.md")`).
fn reads_file(text: &str, path: &str, file: &str) -> bool {
    if included_files(text, path).iter().any(|found| found == file) {
        return true;
    }
    let name = file.rsplit('/').next().unwrap_or(file);
    text.match_indices("include").any(|(start, _)| {
        let rest = &text[start..];
        // The item text has a space between the tokens: `include_str ! (…)`.
        let Some(open) = rest.find('!').filter(|bang| semilla_core::names::reads_file(rest[..*bang].trim_end())) else {
            return false;
        };
        let call: String = rest[open..].chars().take(400).collect();
        let call = call.split(';').next().unwrap_or("");
        call.contains(&format!("/{name}\"")) || call.contains(&format!("\"{name}\""))
    })
}

/// The Rust file that reads `file` at build time, and the items that read it (brief 5f, A6). The
/// source is the text of the Rust files of the two trees.
pub fn build_reader(before: &Workspace, after: &Workspace, file: &str) -> Option<(String, BTreeSet<String>)> {
    let reader = [after, before].iter().find_map(|ws| {
        ws.rust_files
            .iter()
            .find(|(path, text)| reads_file(text, path, file))
            .map(|(path, _)| path.clone())
    })?;
    let items = [after, before]
        .iter()
        .flat_map(|ws| ws.items.values())
        .filter(|item| reads_file(&item.text, &item.file, file))
        .map(|item| item.path.clone())
        .collect();
    Some((reader, items))
}

/// The items that read `file` as Rust code with `include!` and a literal path, or `None` if no
/// Rust file of the two trees has such a call (batch 5w, D3). The compiler reads such a file as
/// code of the item, whatever the name of the file is. Semilla does not parse it.
pub fn code_readers(before: &Workspace, after: &Workspace, file: &str) -> Option<BTreeSet<String>> {
    fn reads(text: &str, path: &str, file: &str) -> bool {
        text.match_indices("include").any(|(start, _)| {
            if text[..start].chars().next_back().is_some_and(|c| c.is_alphanumeric() || c == '_') {
                return false;
            }
            // `include_str!` and `include_bytes!` read data, not code: the `!` must be the next token.
            let Some(rest) = text[start + "include".len()..].trim_start().strip_prefix('!') else {
                return false;
            };
            let rest = rest.trim_start().trim_start_matches(['(', '[', '{']).trim_start();
            let Some(relative) = rest.strip_prefix('"').and_then(|rest| rest.split('"').next()) else {
                return false;
            };
            let dir = path.rsplit_once('/').map_or("", |(dir, _)| dir);
            normalize(&if dir.is_empty() {
                relative.to_string()
            } else {
                format!("{dir}/{relative}")
            }) == file
        })
    }
    [after, before]
        .iter()
        .find(|ws| ws.rust_files.iter().any(|(path, text)| reads(text, path, file)))?;
    Some(
        [after, before]
            .iter()
            .flat_map(|ws| ws.items.values())
            .filter(|item| reads(&item.text, &item.file, file))
            .map(|item| item.path.clone())
            .collect(),
    )
}

/// Removes the `.` and `..` parts of a relative path.
fn normalize(path: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    parts.join("/")
}

/// The final assertion (invariant I1): each changed body has an owner in the report. An owner is
/// a fact that lists the body in its `affected` list. Returns the bodies with no owner.
#[must_use]
pub fn check(input: &Input, report: &StepFacts) -> Vec<String> {
    let mut missing = Vec::new();
    for body in changed(input.bodies) {
        let item = input.body_index.item_of(body);
        if is_harness(body) {
            continue;
        }
        let name = item.unwrap_or_else(|| body.name.clone());
        if !report.facts.iter().any(|fact| fact.affected.contains(&name)) {
            missing.push(name);
        }
    }
    missing
}
