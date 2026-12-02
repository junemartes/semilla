//! The owner of each changed MIR body (design 8.16, invariants I1 and I2).
//!
//! Each MIR body with a different normal form, and each body on one side only, must have an
//! owner in the report:
//! 1. an edit of its item (or of an item that contains it) gives the owner of that edit: a claim,
//!    a fact, or an uncovered entry;
//! 2. else a fact or a claim of the step is the cause by evidence: the callee list, a named const,
//!    an included file, an expanded macro, or a new method;
//! 3. else each build input fact of the step that can reach the crate of the body owns the body
//!    (a build script, a manifest key, a cargo or toolchain configuration file, a file that a
//!    crate reads at build time). One reason on the cause is sufficient;
//! 4. else a new fact "indirect change, cause not known" owns the body. It has the spotlight, so
//!    the agent must give a reason.
//!
//! The agent cannot name the affected bodies (the `affects` argument is retired). The final
//! assertion [`check`] makes sure that no path removes a changed body from the report.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use semilla_core::{Anchor, Category, ClaimStatus, Fact, Step, StepReport};
use semilla_syntax::{Edit, EditKind, ItemKind, Workspace};

use crate::checks::BodyIndex;
use crate::{BodyComparison, BodyStatus, ItemFacts};

mod assign;

/// The inputs of the owner assignment.
pub struct Input<'a> {
    pub step: &'a Step,
    pub edits: &'a [Edit],
    /// The claim of each edit.
    pub owners: &'a [Option<usize>],
    /// The fact of each edit.
    pub fact_of: &'a [Option<usize>],
    pub bodies: &'a [BodyComparison],
    pub body_index: &'a BodyIndex,
    pub before: &'a Workspace,
    pub after: &'a Workspace,
    /// The MIR names of the derived bodies that a verified identity claim owns (design 22.4).
    pub identity_owned: &'a BTreeSet<String>,
    /// The MIR names of the derived bodies of the identity claims, also when a claim is not
    /// verified. The unverified claim then owns them (it rejects the step).
    pub identity_derived: &'a BTreeSet<String>,
    /// The items that a rename claim names as targets.
    pub rename_targets: &'a BTreeSet<String>,
    /// The index of the first identity claim.
    pub identity_claim: Option<usize>,
    /// Each entry of the item rename map with the identity claim that gives it: the claim, the
    /// old path, the new path (design 36.1).
    pub identity_pairs: &'a [(usize, String, String)],
    pub callees: Option<&'a BTreeMap<String, ItemFacts>>,
    /// The def path of each `#[test]` function before the step and after it (batch 6a, B2).
    /// `None`: the oracle does not know the tests.
    pub tests: Option<&'a [BTreeSet<String>; 2]>,
    /// The expanded code before the step and after it (batch 6b, part 2). `None`: not known.
    pub made: Option<&'a [crate::made::Made; 2]>,
    /// The facts of the macro calls whose text lists the made items already.
    pub made_listed: &'a BTreeSet<usize>,
    /// The statement maps of the bodies (design 41), for the MIR check of each map.
    pub maps: &'a semilla_syntax::BodyMaps,
    /// The definitions of the two sides (design 44), for the symbol links.
    pub defs: &'a [crate::DefMap; 2],
    /// The old path → the new path of each item that N1 maps.
    pub renames: &'a BTreeMap<String, String>,
    /// The changed expansions of the macro calls (the compiled mode, R73.2-1).
    pub expansions: &'a [crate::expand::Link],
}

/// The owner of one changed body.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Owner {
    Claim(usize),
    Fact(usize),
    /// An edit with no claim and no fact: the report has an uncovered entry for it.
    Uncovered,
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
/// changed. It goes through the usual owner rules, and it gets the spotlight with no known cause.
fn is_harness(body: &BodyComparison) -> bool {
    crate::is_test_harness_main(&body.name) && matches!(body.status, BodyStatus::BeforeOnly | BodyStatus::AfterOnly)
}

/// The changed bodies: a different normal form, or a body on one side only.
fn changed(bodies: &[BodyComparison]) -> impl Iterator<Item = &BodyComparison> {
    bodies.iter().filter(|body| !matches!(body.status, BodyStatus::Equal { .. }))
}

/// The changed bodies with no edit for each item.
type NoEdit = BTreeMap<String, Vec<(String, BTreeSet<(usize, crate::mirmap::Mapped)>)>>;

/// The unowned edits of an item and the edits with no node.
type Unowned = BTreeMap<String, (BTreeSet<(usize, crate::mirmap::Mapped)>, BTreeSet<usize>)>;

/// Assigns an owner to each changed body. It adds the body to the `affected` list of its fact or
/// claim, and adds the facts for the bodies with no known cause.
pub fn assign(input: &Input, report: &mut StepReport) {
    assign::run(input, report);
}

/// [R90.2-1] The MIR evidence of the nodes that the element rule does not reach (design 90): a
/// node of a body on one side only, a node of a changed body with no element data (no unique
/// answer), and a node of an item whose bodies have equal MIR.
fn node_states(input: &Input, report: &mut StepReport) {
    for body in changed(input.bodies) {
        let name = input.body_index.item_of(body).unwrap_or_else(|| body.name.clone());
        let one_side = matches!(body.status, BodyStatus::BeforeOnly | BodyStatus::AfterOnly);
        let no_data = matches!(body.status, BodyStatus::Different { .. }) && body.elements.is_none();
        if !one_side && !no_data {
            continue;
        }
        for edit in text_edits(input, body, &name) {
            let entry = report.node_mir.entry(edit).or_default();
            entry.one_side |= one_side;
            entry.doubt |= no_data;
        }
    }
    for (index, edit) in input.edits.iter().enumerate() {
        if report.node_mir.contains_key(&index) {
            continue;
        }
        let Some(item) = edit.item() else { continue };
        if matches!(input.body_index.status(item), Some(BodyStatus::Equal { .. })) {
            report.node_mir.entry(index).or_default().equal = true;
        }
    }
}

/// The most bodies with no edit of one crate that get a fact each (design 40.3).
const CRATE_BODIES: usize = 3;

/// The most display texts in the fact of a body (design 40.3).
const BODY_TEXTS: usize = 3;

/// True for an edit of a form that can change the code at a different place (design 44, the
/// safety rule): a path, a type, a signature, a pattern, a callee, a parameter, a bound, a
/// generic parameter, or a `use` line. The old hint of design 40.3 used the same forms.
fn remote_form(edit: &Edit) -> bool {
    let kinds = [edit.node_before, edit.node_after];
    let role = edit
        .anchor()
        .and_then(|anchor| anchor.path.last())
        .map_or_default(std::string::ToString::to_string);
    let first = edit
        .anchor()
        .and_then(|anchor| anchor.path.first())
        .map_or_default(std::string::ToString::to_string);
    kinds
        .iter()
        .flatten()
        .any(|kind| matches!(*kind, "path" | "type" | "signature" | "pattern" | "use" | "generics" | "where"))
        || matches!(edit.kind, EditKind::Signature)
        || first == "sig"
        || role == "ty"
        || role == "pat"
        || role == "callee"
        || role.starts_with("param")
        || edit.attr_before.as_deref() == Some("use")
        || edit.attr_after.as_deref() == Some("use")
}

/// True for an edit of a binding whose whole value rule 3c (or 3d) of the normal form can move
/// into its uses, at other places (fix round 1 of design 46): a pattern (of a `let`, an `if
/// let`, a `for`), or a `let` statement or its init where the init is a place on one side (`t`,
/// `t.0`, `&t`). An init with a call or an operator keeps its own elements at its place.
fn binding_form(edit: &Edit) -> bool {
    let roles: Vec<String> = [edit.before.as_ref(), edit.after.as_ref()]
        .into_iter()
        .flatten()
        .flat_map(|anchor| anchor.path.iter())
        .map(std::string::ToString::to_string)
        .collect();
    if roles.iter().any(|role| role == "pat") {
        return true;
    }
    let statement = [edit.node_before, edit.node_after].into_iter().flatten().any(|kind| kind == "let");
    let texts = [
        edit.source_before.as_ref().or(edit.text_before.as_ref()),
        edit.source_after.as_ref().or(edit.text_after.as_ref()),
    ];
    (statement || roles.iter().any(|role| role == "init")) && texts.into_iter().flatten().any(|text| place_init(text))
}

/// True if the init of a `let` statement text, or an init text, is a place: a name with fields
/// (`t`, `t.0`, `self.a`), with a borrow or not. A part of an init (`0` of `t.0`, also a literal
/// such as `2`) counts too: a doubt is safe.
pub(crate) fn place_init(text: &str) -> bool {
    let text = text.trim().trim_end_matches(';').trim();
    let init = match text.strip_prefix("let ") {
        Some(rest) => match rest.split_once('=') {
            Some((_, init)) => init,
            None => return false,
        },
        None => text,
    };
    let init = init.trim();
    let init = init.strip_prefix("&mut ").or_else(|| init.strip_prefix('&')).unwrap_or(init);
    let init: String = init.chars().filter(|c| !c.is_whitespace()).collect();
    !init.is_empty()
        && init
            .split('.')
            .all(|part| !part.is_empty() && part.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
}

/// Adds the symbols of the links of a body to the facts of their edits (design 44).
fn note_through(input: &Input, own: &crate::mirmap::Ownership, body: &str, through_of: &mut BTreeMap<usize, BTreeMap<String, BTreeSet<String>>>) {
    for (edit, symbols) in &own.through {
        let Some(fact) = input.fact_of[*edit] else { continue };
        for symbol in symbols {
            through_of
                .entry(fact)
                .or_default()
                .entry(symbol.clone())
                .or_default()
                .insert(body.to_string());
        }
    }
}

/// The fact of the nodes of the MIR elements with no owner in one body (design 40.3): the
/// outermost nodes, at most `BODY_TEXTS` display texts, and the lines in a note. With
/// `spotlight`, the fact needs a reason (a body with no edit).
fn body_fact(input: &Input, report: &mut StepReport, name: &str, nodes: &BTreeSet<(usize, crate::mirmap::Mapped)>, spotlight: bool) {
    let anchor = Anchor::item(name);
    let place = anchor.to_string();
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
    let lines = |side: usize| -> Vec<String> {
        let mut lines: Vec<usize> = kept.iter().filter(|(found, _)| *found == side).map(|(_, node)| node.start.0).collect();
        lines.sort_unstable();
        lines.dedup();
        lines.iter().map(usize::to_string).collect()
    };
    let (new_lines, old_lines) = (lines(1), lines(0));
    let mut note = Vec::new();
    if !new_lines.is_empty() {
        note.push(format!("lines {}", new_lines.join(", ")));
    }
    if !old_lines.is_empty() {
        note.push(format!("lines before the step {}", old_lines.join(", ")));
    }
    let why = spotlight.then(|| "an indirect change that Semilla cannot explain: give the cause as the reason".to_string());
    report.facts.push(Fact {
        id: format!("f{}", report.facts.len() + 1),
        at: Some(anchor),
        file: kept.first().map(|(_, node)| node.file.clone()),
        part: "indirect change".into(),
        description: format!("the compiled code of `{name}` changes with no edit at its place: {list}"),
        status: "derived".into(),
        category: Category::Indirect,
        affected: vec![name.to_string()],
        spotlight,
        spotlight_why: why,
        reason: if spotlight { input.step.reasons.get(&place).cloned() } else { None },
        note: Some(note.join("; ")).filter(|note| !note.is_empty()),
        ..Default::default()
    });
}

/// The cause of a body that a `macro_rules!` macro makes (batch 6a, B2).
enum MacroCause {
    /// The fact of a macro call that the step adds, removes, or changes, and the name of the
    /// function that the call makes.
    Call(usize, String),
    /// The fact of a changed macro definition.
    Definition(usize),
}

/// True for the item of a `macro_rules!` definition.
pub(crate) fn is_macro_definition(item: &semilla_syntax::Item) -> bool {
    item.kind == semilla_syntax::ItemKind::Macro && item.macro_definition
}

/// The fact of a macro call item: the fact of the call, or the fact of an added or removed
/// module that has the call.
fn call_fact(report: &StepReport, item: &semilla_syntax::Item) -> Option<usize> {
    report.facts.iter().position(|fact| {
        let Some(at) = fact.at.as_ref().map(|at| at.item.as_str()) else {
            return false;
        };
        let whole = fact.description.starts_with("added `") || fact.description.starts_with("removed `");
        fact.part == "edit" && (at == item.path || (whole && item.path.starts_with(&format!("{at}::"))))
    })
}

/// The macro call item that makes a body, by the place of the call from the compiler (batch
/// 6b, part 2). `None`: the compiler gives no place. `Some(None)`: no call item is at the place.
// The doc comment gives the meaning of each of the three states.
#[allow(clippy::option_option)]
fn site_call<'a>(input: &'a Input, body: &BodyComparison, name: &str) -> Option<Option<&'a semilla_syntax::Item>> {
    let (ws, side) = if body.status == BodyStatus::BeforeOnly {
        (input.before, 0)
    } else {
        (input.after, 1)
    };
    let made = input.made?;
    let (file, line, col) = made[side].sites.get(&body.name).or_else(|| made[side].sites.get(name))?;
    Some(
        ws.items
            .values()
            .filter(|item| crate::made::is_call(item) && crate::made::in_range(item, (file, *line, *col)))
            .min_by_key(|item| item.line_end - item.line_start),
    )
}

/// [R102.9-4] The innermost item that holds the place of the macro call of a body (a call in the
/// body of a function has no call item), from the place of the compiler (D7).
fn site_holder<'a>(input: &'a Input, body: &BodyComparison, name: &str) -> Option<&'a semilla_syntax::Item> {
    let (ws, side) = if body.status == BodyStatus::BeforeOnly {
        (input.before, 0)
    } else {
        (input.after, 1)
    };
    let made = input.made?;
    let (file, line, col) = made[side].sites.get(&body.name).or_else(|| made[side].sites.get(name))?;
    ws.items
        .values()
        .filter(|item| item.kind != semilla_syntax::ItemKind::Use && crate::made::in_range(item, (file, *line, *col)))
        .min_by_key(|item| item.line_end - item.line_start)
}

/// Finds the macro that makes a body with no source item, and the fact that is the cause.
///
/// - The span of the body is in the text of a `macro_rules!` definition.
/// - A call of this macro in a module of the body has the name of the function in its text.
/// - A call with a fact of this step (added, removed, or changed; also the fact of an added or
///   removed module that has the call) is the cause.
/// - If no call has a fact, a changed definition is the cause.
fn macro_cause(input: &Input, report: &StepReport, body: &BodyComparison, name: &str) -> Option<MacroCause> {
    let (file, line) = body.span.as_ref()?;
    let (ws, other) = if body.status == BodyStatus::BeforeOnly {
        (input.before, input.after)
    } else {
        (input.after, input.before)
    };
    // The function of the body: the name with no closure part.
    let function = name.split("::{").next()?;
    let ident = function.rsplit("::").next()?;
    let fact_of = |item: &semilla_syntax::Item| call_fact(report, item);
    // The compiler gives the place of the macro call of the body (batch 6b, part 2): the call
    // item at this place is the call, with no search for the name in the text.
    let site_call = site_call(input, body, name);
    if let Some(index) = site_call.flatten().and_then(fact_of) {
        return Some(MacroCause::Call(index, ident.to_string()));
    }
    // [R102.9-4] A call in a body (no call item): the bodies that one macro call makes are in the
    // scope of that call, so the fact of the innermost item that holds the call is the cause (D7).
    if matches!(site_call, Some(None))
        && let Some(index) = site_holder(input, body, name).and_then(fact_of)
    {
        return Some(MacroCause::Call(index, ident.to_string()));
    }
    let definition = ws
        .items
        .values()
        .find(|item| is_macro_definition(item) && item.file == *file && (item.line_start..=item.line_end).contains(line))?;
    let macro_name = definition.path.rsplit("::").next()?.split('!').next()?;
    let has_ident = |text: &str| text.split(|c: char| !(c.is_alphanumeric() || c == '_')).any(|word| word == ident);
    let is_call = |item: &&semilla_syntax::Item| {
        let last = item.path.rsplit("::").next().unwrap_or("");
        let module = item.path.rsplit_once("::").map_or("", |(owner, _)| owner);
        item.kind == semilla_syntax::ItemKind::Macro
            && !is_macro_definition(item)
            && last.split('!').next() == Some(macro_name)
            && function.starts_with(&format!("{module}::"))
            && has_ident(&item.source)
    };
    // With no place from the compiler, the text of the call gives the call (batch 6a, B2).
    if site_call.is_none()
        && let Some(index) = ws.items.values().filter(is_call).find_map(fact_of)
    {
        return Some(MacroCause::Call(index, ident.to_string()));
    }
    let changed = other.items.get(&definition.path).is_none_or(|old| old.source != definition.source);
    let index = report
        .facts
        .iter()
        .position(|fact| fact.at.as_ref().is_some_and(|at| at.item == definition.path))?;
    changed.then_some(MacroCause::Definition(index))
}

/// Gives the bodies that a macro call makes to the fact of the call, or to the fact of the
/// changed macro definition (batch 6a, B2). Returns the bodies with no such cause.
///
/// - A call that the step adds, removes, or changes: the fact of the call lists the bodies.
///   The bodies get no fact and no spotlight of their own.
/// - A changed definition: one fact and one spotlight for the macro. The text gives the count
///   of the bodies, the bodies that no longer exist, and the tests that no longer exist.
fn macro_bodies<'a>(
    input: &Input,
    report: &mut StepReport,
    pending: Vec<(&'a BodyComparison, String)>,
    owned: &mut BTreeMap<String, Owner>,
) -> Vec<(&'a BodyComparison, String)> {
    let mut rest = Vec::new();
    let mut made: BTreeMap<usize, (BTreeSet<String>, bool)> = BTreeMap::new();
    let mut definitions: BTreeMap<usize, usize> = BTreeMap::new();
    for (body, name) in pending {
        match macro_cause(input, report, body, &name) {
            Some(MacroCause::Call(index, function)) => {
                record(report, Owner::Fact(index), &name);
                let entry = made.entry(index).or_default();
                entry.0.insert(function);
                entry.1 |= body.status == BodyStatus::BeforeOnly;
                owned.insert(name, Owner::Fact(index));
            }
            Some(MacroCause::Definition(index)) => {
                record(report, Owner::Fact(index), &name);
                *definitions.entry(index).or_default() += 1;
                owned.insert(name, Owner::Fact(index));
            }
            None => rest.push((body, name)),
        }
    }
    let list = |names: &BTreeSet<String>| {
        let mut text = names.iter().take(5).map(|name| format!("`{name}`")).collect::<Vec<_>>().join(", ");
        if names.len() > 5 {
            let _ = write!(text, ", and {} more", names.len() - 5);
        }
        text
    };
    for (index, (names, removed)) in made {
        // The text of the fact of a call lists the items already (batch 6b, part 2).
        if input.made_listed.contains(&index) {
            continue;
        }
        if let Some(fact) = report.facts.get_mut(index) {
            let _ = write!(fact.description, " ({}: {})", if removed { "made" } else { "makes" }, list(&names));
        }
    }
    for (index, count) in definitions {
        let Some(fact) = report.facts.get(index) else { continue };
        // The functions of the fact: the bodies with no closure part.
        let functions: BTreeSet<String> = fact
            .affected
            .iter()
            .filter_map(|name| name.split("::{").next())
            .map(str::to_string)
            .collect();
        let short = |names: Vec<&String>| {
            names
                .into_iter()
                .map(|name| name.rsplit("::").next().unwrap_or(name).to_string())
                .collect::<BTreeSet<String>>()
        };
        let gone = short(
            input
                .bodies
                .iter()
                .filter(|body| body.status == BodyStatus::BeforeOnly && functions.contains(&body.name))
                .map(|body| &body.name)
                .collect(),
        );
        let mut why = format!(
            "a changed macro: the MIR of {count} {} that the macro makes changed with no edit of the text of a call",
            if count == 1 { "body" } else { "bodies" }
        );
        if !gone.is_empty() {
            let _ = write!(why, "; {} of the bodies no longer exist: {}", gone.len(), list(&gone));
        }
        if let Some([before, after]) = input.tests {
            let lost_names = short(functions.iter().filter(|name| before.contains(*name) && !after.contains(*name)).collect());
            let new = short(functions.iter().filter(|name| !before.contains(*name) && after.contains(*name)).collect());
            if !lost_names.is_empty() {
                let _ = write!(why, "; {} test(s) no longer exist: {}", lost_names.len(), list(&lost_names));
            }
            if !new.is_empty() {
                let _ = write!(why, "; {} new test(s): {}", new.len(), list(&new));
            }
        }
        let Some(fact) = report.facts.get_mut(index) else { continue };
        fact.spotlight_why = Some(match fact.spotlight_why.take() {
            Some(known) => format!("{known}; {why}"),
            None => why,
        });
        if !fact.spotlight {
            fact.spotlight = true;
            fact.reason = input.step.reasons.get(&fact.reason_place()).cloned();
        }
    }
    rest
}

/// Invariant I4: the compiler and the syntax tree must read the same code. A changed body whose
/// MIR span is in a Rust file of the tree that the loader did not parse (for example a file that
/// `include!` reads), or in another file than its syntax item, gets a fact in the spotlight.
pub fn source_files(input: &Input, report: &mut StepReport) {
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
        let why = if !ws.parsed_files.contains(file) {
            format!("the compiler reads `{name}` from `{file}`, a file that Semilla does not parse")
        } else if let Some(other) = item.as_ref().and_then(|item| ws.items.get(item)).filter(|it| it.file != *file) {
            format!("the compiler reads `{name}` from `{file}`, but the syntax item is in `{}`", other.file)
        } else {
            continue;
        };
        let anchor = Anchor::item(&name);
        let place = anchor.to_string();
        report.facts.push(Fact {
            expanded: Vec::new(),
            kind: None,
            state: None,
            template: None,
            cases: Vec::new(),
            source: Vec::new(),
            check: String::new(),
            check_head: 0,
            nodes: Vec::new(),
            syntax_only: false,
            not_stated: false,
            order: None,
            comments: Vec::new(),
            positions: Vec::new(),
            build_code: None,
            build_code_change: false,
            causes: Vec::new(),
            reason_covers: 0,
            branches: None,
            through: BTreeMap::default(),
            test: false,
            unsafe_code: false,
            other_edits: 0,
            reason_key: None,
            reason_item: None,
            id: format!("f{}", report.facts.len() + 1),
            at: Some(anchor),
            file: Some(file.clone()),
            part: "source file".into(),
            description: format!("the compiler reads this item from another file: `{name}` ({file})"),
            status: "derived".into(),
            category: Category::File,
            compare: crate::Compare::default(),
            pair_bodies: None,
            affected: vec![name.clone()],
            spotlight: true,
            rust_code: false,
            file_cause: false,
            spotlight_why: Some(why),
            reason: input.step.reasons.get(&place).cloned(),
            sites: Vec::new(),
            content: None,
            equal_sites: Vec::new(),
            note: None,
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
fn record(report: &mut StepReport, owner: Owner, name: &str) {
    let list = match owner {
        Owner::Claim(index) => match report.claims.get_mut(index) {
            Some(claim) => &mut claim.affected,
            None => return,
        },
        Owner::Fact(index) => match report.facts.get_mut(index) {
            Some(fact) => &mut fact.affected,
            None => return,
        },
        Owner::Uncovered => return,
    };
    if !list.iter().any(|known| known == name) {
        list.push(name.to_string());
        list.sort();
    }
}

/// The identity claim of a pair whose old name is in the old text of an item, or whose new name
/// is in its new text, or whose type has the derive that makes the body. Only a rename counts: a
/// move keeps the name.
fn names_pair(input: &Input, name: &str) -> Option<usize> {
    let last = |path: &str| path.rsplit("::").next().unwrap_or(path).rsplit('.').next().unwrap_or(path).to_string();
    let has = |ws: &Workspace, word: &str| ws.items.get(name).is_some_and(|item| crate::hints::words(&item.text).contains(&word));
    // A body of a derive on the type of the pair (design 37.12): the derive puts the name of the
    // type in the code (`Debug` prints it), and the body has no item of its own in the source.
    let derived = |new: &str| {
        let ty = name
            .strip_prefix('<')
            .and_then(|rest| rest.split_once(" as "))
            .map(|(ty, _)| ty.split('<').next().unwrap_or(ty));
        ty == Some(new) && is_derived(name, input.after)
    };
    input
        .identity_pairs
        .iter()
        .find(|(_, old, new)| last(old) != last(new) && (has(input.before, &last(old)) || has(input.after, &last(new)) || derived(new)))
        .map(|(claim, _, _)| *claim)
}

/// The edits that can change the body: the edits of its item. For a body on one
/// side only, also the edits of an item that contains it (a removed impl, a `cfg` attribute on a
/// module, a new derive). A doc edit and a visibility edit never change a body. An attribute edit
/// counts only when the attribute is not in the allow list of harmless attributes.
fn text_edits(input: &Input, body: &BodyComparison, name: &str) -> Vec<usize> {
    let one_side = matches!(body.status, BodyStatus::BeforeOnly | BodyStatus::AfterOnly);
    let ws = if body.status == BodyStatus::BeforeOnly {
        input.before
    } else {
        input.after
    };
    let mut items: BTreeSet<String> = crate::containers(ws, body.span.as_ref()).into_iter().collect();
    items.insert(name.to_string());
    let mut prefix = name;
    while let Some((parent, _)) = prefix.rsplit_once("::") {
        items.insert(parent.to_string());
        prefix = parent;
    }
    let mut found = Vec::new();
    for (index, edit) in input.edits.iter().enumerate() {
        let Some(item) = edit.item() else { continue };
        // An edit with a place only before the step: its item can have a new path (design 36.1).
        let item = if edit.after.is_none() {
            input
                .identity_pairs
                .iter()
                .find(|(_, old, _)| old == item)
                .map_or(item, |(_, _, new)| new.as_str())
        } else {
            item
        };
        // [R92.6-1] A part of the definition of the body (a field of a tuple struct or of a
        // tuple variant, whose constructor is the body) is an edit of the body: one change of
        // one definition.
        let own = item == name || item.strip_prefix(name).is_some_and(|rest| rest.starts_with('.'));
        let can_change = match edit.kind {
            EditKind::Docs | EditKind::Comment | EditKind::Visibility | EditKind::FileAdded | EditKind::FileRemoved | EditKind::FileChanged => false,
            EditKind::Attrs => !crate::facts::harmless_attribute_edit(edit) && items.contains(item),
            _ => own || (one_side && items.contains(item)),
        };
        if can_change {
            found.push(index);
        }
    }
    found
}

/// A fact or a claim that causes the change of a body with no text edit, by evidence.
fn evidence(
    input: &Input,
    report: &StepReport,
    body: &BodyComparison,
    name: &str,
    owned: &BTreeMap<String, Owner>,
    assoc: &BTreeMap<String, (String, String)>,
    symbols: bool,
) -> Option<Owner> {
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
    report: &'a StepReport,
    body: &'a BodyComparison,
    name: &'a str,
    owned: &'a BTreeMap<String, Owner>,
    assoc: &'a BTreeMap<String, (String, String)>,
    symbols: bool,
}

impl Evidence<'_> {
    /// The first rule that gives an owner, in the order of the rules.
    fn find(&self) -> Option<Owner> {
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
            return Some(Owner::Fact(index));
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

        // 4. A new item that the body now calls (a new method that method selection picks, a new
        //    trait impl). The MIR callee list is the evidence.
        if let Some(facts) = input.callees.and_then(|map| map.get(name)).filter(|_| !symbols) {
            for callee in facts.callees.iter().chain(&facts.externals) {
                let new = input.edits.iter().position(|edit| {
                    edit.kind == EditKind::ItemAdded
                        && edit
                            .item()
                            .is_some_and(|added| added == callee || callee.starts_with(&format!("{added}::")))
                });
                if let Some(index) = new {
                    return Some(owner_of_edit(input, index));
                }
            }
        }

        // 5. A package key fact owns the bodies that read the package data with `env!`. The other
        //    build inputs come after the evidence, with their reach (`build_inputs`).
        let reads_package = text.contains("CARGO_PKG_");
        let manifest = report.facts.iter().position(|fact| {
            fact.file.as_deref().is_some_and(crate::files::is_manifest)
                && !fact.description.ends_with(": format only")
                && reads_package
                && fact.description.contains("package.")
        });
        manifest.map(Owner::Fact)
    }

    /// Rule 1b: a constant or a static whose initializer runs a `const fn` that has an owner
    /// in this step. The compiler evaluates the initializer, so the MIR of the constant holds
    /// the value, and not the call. The path is: the text of the constant names a `const fn`,
    /// and the MIR callee lists go from that function to the changed function.
    fn const_fn_owner(&self, item: Option<&semilla_syntax::Item>, words: &[&str]) -> Option<Owner> {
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
    fn included_owner(&self, item: &semilla_syntax::Item) -> Option<Owner> {
        let Evidence { input, report, .. } = *self;
        for file in included_files(&item.text, &item.file) {
            if let Some(index) = report.facts.iter().position(|fact| {
                fact.file.as_deref() == Some(file.as_str())
                    && fact.part != "indirect change"
                    && !crate::files::is_mode_fact(input.before, input.after, fact)
            }) {
                return Some(Owner::Fact(index));
            }
            if let Some(index) = input.edits.iter().position(|edit| edit.file.as_deref() == Some(file.as_str())) {
                return Some(owner_of_edit(input, index));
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
            return Some(Owner::Fact(index));
        }
        None
    }

    /// Rule 3: a changed expansion of a call that the body holds, or of the call that makes the
    /// body (R73.2-1). Its owner is a changed input of the call: a definition of its chain (the
    /// macro of the call, a macro that its code calls at each depth, also a call in its input)
    /// by its place in the tree, or a changed file that its code reads (R63.9-6). The expansion
    /// line of the fact shows the change of the code, so the body needs no reason of its own.
    fn expansion_owner(&self) -> Option<Owner> {
        let Evidence {
            input, report, body, name, ..
        } = *self;
        let call = site_call(input, body, name).flatten().map(|call| call.path.clone());
        // The body of the item that holds the call, or of an item or a closure inside it (a
        // constant of the code of the call: `shop::size::DATA`).
        let at_body = |link: &&crate::expand::Link| {
            link.items.iter().any(|item| name == item || name.starts_with(&format!("{item}::")))
                || call.as_ref().is_some_and(|call| link.items.contains(call))
        };
        let trees = [input.before, input.after];
        for link in input.expansions.iter().filter(at_body) {
            for (side, file, line, proc) in &link.defs {
                if crate::inputs::file_state(trees, file) != crate::inputs::State::Changed {
                    continue;
                }
                // The edit of the item at the place of the definition.
                if let Some(item) = crate::inputs::item_at(trees[*side], file, *line) {
                    let at_item = |anchor: &Option<Anchor>| anchor.as_ref().is_some_and(|anchor| anchor.item == item.path);
                    let found = input.edits.iter().position(|edit| {
                        !matches!(edit.kind, EditKind::Docs | EditKind::Comment | EditKind::Visibility)
                            && if *side == 0 { at_item(&edit.before) } else { at_item(&edit.after) }
                    });
                    if let Some(index) = found {
                        return Some(owner_of_edit(input, index));
                    }
                    if !proc {
                        continue;
                    }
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
                        return Some(Owner::Fact(index));
                    }
                    if let Some(index) = input.edits.iter().position(|edit| edit.file.as_deref() == Some(changed.as_str())) {
                        return Some(owner_of_edit(input, index));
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
                    return Some(Owner::Fact(index));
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

/// The owners of the edits of the text of an associated constant: the edits of its parent item
/// (the impl or the trait) that have the name of the constant in a changed text. An edit of
/// another member of the parent is not a cause.
fn assoc_text_owners(input: &Input, name: &str, parent: &str) -> Vec<Owner> {
    let short = name.rsplit("::").next().unwrap_or(name);
    let mut found = Vec::new();
    for (index, edit) in input.edits.iter().enumerate() {
        let names = |text: &Option<String>| text.as_deref().is_some_and(|text| crate::hints::words(text).contains(&short));
        let has_name = names(&edit.source_before) || names(&edit.source_after) || names(&edit.text_before) || names(&edit.text_after);
        if edit.item() != Some(parent) || matches!(edit.kind, EditKind::Docs | EditKind::Comment | EditKind::Visibility) || !has_name {
            continue;
        }
        let owner = owner_of_edit(input, index);
        if !found.contains(&owner) {
            found.push(owner);
        }
    }
    found
}

/// A callee of the body that has an owner in this step and a changed MIR signature (batch 5n,
/// A1). The MIR signature of a function shows the type behind an `impl Trait` return type. A
/// change of that type changes the MIR of each caller, with no edit of the text of the caller.
/// The MIR callee list of the body is the path from the body to the changed item.
///
/// A callee with the same MIR signature is not a cause: its body is not a part of the MIR of
/// the caller, so the body gets the fact "indirect change, cause not known".
fn changed_callee(input: &Input, name: &str, owner_map: &BTreeMap<String, Owner>) -> Option<(Owner, String)> {
    let map = input.callees?;
    map.get(name)?.callees.iter().find_map(|callee| {
        let owner = owner_map.get(callee)?;
        map.get(callee).filter(|facts| facts.signature_changed).map(|_| (*owner, callee.clone()))
    })
}

/// Adds the cause of the callers to the fact of a callee with a changed MIR signature.
fn note_signature(report: &mut StepReport, owner: Owner, callee: &str) {
    let Owner::Fact(index) = owner else { return };
    let Some(fact) = report.facts.get_mut(index) else { return };
    let note = format!("the MIR signature of `{callee}` changed (the type behind `impl Trait`), so the MIR of each caller changed");
    if !fact.description.contains(&note) {
        let _ = write!(fact.description, "; {note}");
    }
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
fn build_inputs(input: &Input, report: &StepReport) -> Vec<(usize, Option<BTreeSet<String>>)> {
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
        if crate::files::is_manifest(file) {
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

/// The owner of one edit.
fn owner_of_edit(input: &Input, index: usize) -> Owner {
    match (input.owners[index], input.fact_of[index]) {
        (Some(claim), _) => Owner::Claim(claim),
        (None, Some(fact)) => Owner::Fact(fact),
        (None, None) => Owner::Uncovered,
    }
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
/// a fact or a claim that lists the body in its `affected` list, an uncovered entry, or a
/// rejected claim. Returns the bodies with no owner.
#[must_use]
pub fn check(input: &Input, report: &StepReport) -> Vec<String> {
    let mut missing = Vec::new();
    for body in changed(input.bodies) {
        let item = input.body_index.item_of(body);
        if is_harness(body) || input.identity_owned.contains(&body.name) {
            continue;
        }
        let name = item.unwrap_or_else(|| body.name.clone());
        let by_fact = report.facts.iter().any(|fact| fact.affected.contains(&name));
        let by_claim = report.claims.iter().any(|claim| claim.affected.contains(&name));
        // An uncovered entry, an error, or an unverified claim rejects the step.
        let rejected = !report.uncovered.is_empty()
            || report
                .claims
                .iter()
                .any(|claim| matches!(claim.status, ClaimStatus::Refuted { .. } | ClaimStatus::Malformed { .. }));
        if !(by_fact || by_claim || rejected) {
            missing.push(name);
        }
    }
    missing
}
