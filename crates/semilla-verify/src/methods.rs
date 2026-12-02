//! Design 105: the statements of the method form in the check of a step.
//!
//! - [R105.3-2] Each item argument names the definition that rustc resolves (R103.6-1): the
//!   statement of a call gets the definition path in place of a path through a re-export.
//! - [R105.3-8] A string names a thing that is present on its side: `added` in the new tree only,
//!   `removed` in the old tree only, each other method in one of the two trees.
//! - [R105.5-1] The behavior of a statement against its check: `confirmed`, `not confirmed`,
//!   `contradicted` (a `Same` with a case that changes), or `false`. A contradicted or a false
//!   statement is a false statement of the step: the step is rejected.
//! - [R105.6-2] Each call has one statement of the report: no statement goes away with no
//!   message.
//!
//! The statements of a call are the attribute statements of today (R105.4-1): each result here
//! reads the facts of the agent and the claims that the one check of the step gives.

use std::collections::BTreeMap;

use semilla_core::report::MethodStatement;
use semilla_core::{IntentResult, StepReport};
use semilla_intent::methods::Call;
use semilla_syntax::Workspace;

use crate::{StepInput, StepOutcome};

/// The labels of the case table that keep the behavior (R105.5-1).
const KEEPS: [&str; 2] = ["equal code", "undefined on the two sides"];

/// [R105.3-2] The full text of a file of the method form with the definition path of each item
/// argument in its statement (the link of rustc, R78.1-3 and R103.6-1). Each other file, and each
/// path with no link or with a link to the same text, stays.
pub fn definition_paths(path: &str, text: &str, links: &BTreeMap<String, Option<String>>) -> String {
    let Some(lowered) = semilla_intent::methods::lower(path, text) else {
        return text.to_string();
    };
    let mut text_lines: Vec<String> = lowered.text.lines().map(str::to_string).collect();
    for call in &lowered.calls {
        for item in &call.items {
            if item.starts_with('"') || item.contains('<') || item.contains(' ') {
                continue;
            }
            let Some(Some(resolved)) = links.get(item.as_str()) else { continue };
            if resolved == item || resolved.contains('<') || !(resolved.starts_with("before::") || resolved.starts_with("after::")) {
                continue;
            }
            // [R121-1] The lowered text is Rust code: a definition path that is no path of the
            // language (a made name of the item tree) never goes into it, and the statement keeps
            // the path of the writer. The compiler resolves that path for the version.
            let range = call.lines.0.saturating_sub(1)..call.lines.1.min(text_lines.len());
            let changed: Vec<String> = text_lines[range.clone()].iter().map(|line| replace_path(line, item, resolved)).collect();
            if semilla_intent::methods::is_rust(&changed.join("\n")) {
                text_lines.splice(range, changed);
            }
        }
    }
    let mut out = text_lines.join("\n");
    out.push('\n');
    out
}

/// [R110.2-4] The definition of each path of the statements of the method form by the item tree
/// of its version (a `use` line, a glob import, a qualified trait path): the links of pass A.
pub(crate) fn syntax_links(files: &[semilla_core::IntentFile], trees: [&Workspace; 2]) -> BTreeMap<String, Option<String>> {
    let full: Vec<semilla_core::IntentFile> = files
        .iter()
        .filter(|file| semilla_intent::methods::is_method_form(&file.text))
        .map(|file| semilla_core::IntentFile {
            text: semilla_intent::methods::full_text(&file.path, &file.text),
            ..file.clone()
        })
        .collect();
    // [R112.2-1] A path that names an item of a macro call keeps its text: the node of the call
    // is no path of the language.
    let mut links = crate::astmap::SyntaxClaims::new(trees).claims(&full).links;
    links.retain(|_, item| {
        item.as_ref()
            .is_none_or(|item| !item.rsplit("::").next().is_some_and(|last| last.contains('!')))
    });
    links
}

/// The text with each whole occurrence of the path `from` replaced (a path is whole when no
/// name character or `::` goes on after it).
fn replace_path(text: &str, from: &str, to: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find(from) {
        let after = &rest[at + from.len()..];
        let before_ok = rest[..at].chars().last().is_none_or(|c| !(c.is_alphanumeric() || c == '_' || c == ':'));
        let after_ok = after.chars().next().is_none_or(|c| !(c.is_alphanumeric() || c == '_' || c == ':'));
        out.push_str(&rest[..at]);
        out.push_str(if before_ok && after_ok { to } else { from });
        rest = after;
    }
    out.push_str(rest);
    out
}

/// The record text of a scope (no version prefix).
fn plain(scope: &str) -> String {
    semilla_intent::heads::string_value(scope).unwrap_or_else(|| semilla_intent::heads::record_text(scope))
}

/// The texts of the fact of the agent that a call gives: the reader of R90.4-1 and R67.4-1 on
/// the attribute statement of the call (with the definition paths of R105.3-2).
fn fact_texts(call: &Call, file: &semilla_intent::File) -> Vec<String> {
    let mut out = Vec::new();
    for claim in file.claims().filter(|claim| claim.func.name == call.function) {
        if let Some(text) = crate::intent::same_text(claim) {
            out.push(text);
        } else if claim.kind == semilla_intent::ClaimKind::Change {
            let names: Vec<String> = claim.targets.iter().map(semilla_intent::Target::name).collect();
            out.push(format!("{}={}", names.join(","), claim.options.reason.clone().unwrap_or_default()));
        }
    }
    // Two targets of one `change` statement are one fact (R90.4-1).
    if out.len() > 1 && out.iter().all(|text| text.contains('=')) {
        let reason = out[0].split_once('=').map_or_default(|(_, reason)| reason.to_string());
        let names: Vec<String> = out
            .iter()
            .filter_map(|text| text.split_once('=').map(|(names, _)| names.to_string()))
            .collect();
        out.push(format!("{}={reason}", names.join(",")));
    }
    out
}

/// [R107.3-1] The fact texts of each statement of the intent files, in the order of the files
/// and of the statements in each file (the order of `statements_of`).
pub(crate) fn statement_texts(intent: &[semilla_core::IntentFile]) -> Vec<Vec<String>> {
    let mut out = Vec::new();
    for file in intent {
        let parsed = semilla_intent::heads::as_file(&file.path, &semilla_intent::methods::full_text(&file.path, &file.text));
        for (call, _) in statements_of(file) {
            if call.kind != "intent" && call.error.is_none() {
                out.push(fact_texts(&call, &parsed));
            }
        }
    }
    out
}

/// [R107.3-1] True if a fact of the agent is the fact of a statement with these fact texts (the
/// match of `apply`).
pub(crate) fn is_fact_of(fact: &semilla_core::report::AgentFact, texts: &[String]) -> bool {
    fact.options
        .iter()
        .any(|option| texts.iter().any(|text| text.split_whitespace().eq(option.split_whitespace())))
        || texts.iter().any(|text| text.split_whitespace().eq(fact.text.split_whitespace()))
}

/// [R107.3-1] The order of the numbers of the facts of the agent: the facts of the statements of
/// the intent files first, in the order of the statements in the files; then each other fact
/// (an option of the command) in its order. The result has the index of each fact in the order
/// of its number.
pub(crate) fn number_order(facts: &[&semilla_core::report::AgentFact], intent: &[semilla_core::IntentFile]) -> Vec<usize> {
    let statements = statement_texts(intent);
    let rank = |fact: &semilla_core::report::AgentFact| statements.iter().position(|texts| is_fact_of(fact, texts)).unwrap_or(usize::MAX);
    let mut order: Vec<usize> = (0..facts.len()).collect();
    order.sort_by_key(|&index| (rank(facts[index]), index));
    order
}

/// [R105.3-8] True if the thing of a string is present in a tree: a file, a manifest key
/// (`FILE: TABLE.KEY`), or an item path of the syntax tree (a module, an impl block, a test).
fn present(tree: &Workspace, text: &str) -> bool {
    if let Some((file, key)) = text.split_once(": ") {
        let Some(content) = tree.other_files.get(file.trim()).or_else(|| tree.rust_files.get(file.trim())) else {
            return false;
        };
        return manifest_has(content, key.trim());
    }
    let name = text.trim().trim_start_matches("./");
    tree.files.contains_key(name) || tree.items.get(name).is_some_and(|item| item.kind != semilla_syntax::ItemKind::Use)
}

/// True if a manifest text has the key `TABLE.KEY` (a line `KEY …` in the table `[TABLE]`, or
/// a table `[TABLE.KEY]`).
fn manifest_has(content: &str, key: &str) -> bool {
    let (table, name) = key.rsplit_once('.').unwrap_or(("", key));
    let mut current = String::new();
    for line in content.lines() {
        let line = line.trim();
        if let Some(head) = line.strip_prefix('[').and_then(|rest| rest.strip_suffix(']')) {
            current = head.trim_matches(['[', ']']).trim().to_string();
            if current == key {
                return true;
            }
            continue;
        }
        let word = line.split(['=', '.', ' ']).next().unwrap_or("").trim().trim_matches('"');
        if current == table && word == name {
            return true;
        }
    }
    false
}

/// The paths that a text calls (each path right before a `(`), with no generic arguments:
/// `RefMut::<'_, K, V>::reserve_entries(&mut m, n)` calls `RefMut::reserve_entries`.
fn callees(text: &str) -> Vec<String> {
    let mut plain = String::new();
    let mut depth = 0usize;
    for c in text.chars() {
        match c {
            '<' => depth += 1,
            '>' if depth > 0 => depth -= 1,
            _ if depth == 0 => plain.push(c),
            _ => {}
        }
    }
    let mut out = Vec::new();
    let mut word = String::new();
    for c in plain.chars() {
        if c.is_alphanumeric() || c == '_' || c == ':' {
            word.push(c);
            continue;
        }
        let bare = word.trim_start_matches(':');
        if c == '(' && bare.chars().next().is_some_and(|first| first.is_alphabetic() || first == '_') && bare != "const" {
            let mut name = word.clone();
            while name.contains(":::") {
                name = name.replace("::::", "::").replace(":::", "::");
            }
            out.push(name.trim_matches(':').to_string());
        }
        word.clear();
    }
    out
}

/// [R105.5-1] The class of one case line of the table: `None` when the case keeps the behavior;
/// `Some(Ok(()))` for a difference that the form shows for sure (a case with no partner,
/// "accepts more", "accepts less", a result or an effect that differs with the same calls, an
/// end of another kind); `Some(Err(cause))` for a case that the form cannot decide (the two
/// sides call other functions, or only the drops differ).
fn case_class(label: &str, text: &str) -> Option<Result<(), String>> {
    if KEEPS.contains(&label) {
        return None;
    }
    if label != "changed" {
        return Some(Ok(()));
    }
    // The parts of the line: `(the result: A → B; the effects: C → D; the drops: E → F)`.
    let inner = text.split_once(" (").map_or(text, |(_, rest)| rest.trim_end_matches(')'));
    let mut sure = false;
    let mut calls: Option<(Vec<String>, Vec<String>)> = None;
    let mut drops: Option<String> = None;
    for part in inner.split("; the ") {
        let part = part.trim_start_matches("the ");
        let Some((name, sides)) = part.split_once(": ") else { continue };
        if name == "drops" {
            drops = Some(sides.to_string());
        }
        let Some((old, new)) = sides.split_once(" → ") else { continue };
        match name {
            "end" => sure = true,
            "result" | "effects" => {
                let (a, b) = (callees(old), callees(new));
                if a == b {
                    sure = true;
                } else if calls.is_none() {
                    calls = Some((a, b));
                }
            }
            _ => {}
        }
    }
    let list = |names: &[String]| {
        if names.is_empty() {
            "no function".to_string()
        } else {
            names.iter().map(|name| format!("`{name}`")).collect::<Vec<_>>().join(", ")
        }
    };
    match (sure, calls) {
        (true, _) => Some(Ok(())),
        // [R107.5-4] The callees of each side apart: the old code, then the new code.
        (false, Some((old, new))) => Some(Err(format!(
            "the form cannot decide; the old code calls {}, and the new code calls {}",
            list(&old),
            list(&new)
        ))),
        // [R107.5-4] The drops of the two sides: the value and the two drop places.
        (false, None) => Some(Err(match drops {
            Some(drops) => format!("the form cannot decide; only the drops differ (the drops: {drops})"),
            None => "the form cannot decide; only the drops differ".into(),
        })),
    }
}

/// The short form of the case table of the entries of a statement: the labels, the first case
/// that differs for sure, the first case that the form cannot decide, and the binding of the
/// holes at the first site.
fn cases_of(report: &StepReport, id: &str) -> (Vec<String>, Option<String>, Option<String>, String) {
    let mut labels: Vec<String> = Vec::new();
    let mut first_other = None;
    let mut undecided = None;
    let mut binding = String::new();
    // The entries of the statement: its own list (the facts of the agent fact), or the source of
    // the entry.
    let own: Vec<String> = report
        .agent_facts
        .iter()
        .filter(|fact| fact.id == id)
        .flat_map(|fact| {
            fact.facts
                .iter()
                .chain(&fact.partial)
                .map(|text| text.split([' ', ':']).next().unwrap_or("").to_string())
        })
        .collect();
    for fact in report
        .facts
        .iter()
        .filter(|fact| own.contains(&fact.id) || fact.source.iter().any(|source| source == id))
    {
        if binding.is_empty()
            && let Some((_, rest)) = fact.check.split_once("at the first site ")
        {
            binding = rest.split("; ").next().unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" ");
        }
        for line in &fact.cases {
            let Some((_, rest)) = line.split_once("): ") else { continue };
            let label = KEEPS
                .iter()
                .chain(["changed", "accepts more", "accepts less", "new", "removed"].iter())
                .find(|label| rest.starts_with(*label))
                .copied()
                .unwrap_or("");
            if label.is_empty() {
                continue;
            }
            labels.push(label.to_string());
            match case_class(label, rest) {
                Some(Ok(())) if first_other.is_none() => first_other = Some(format!("{}: {line}", fact.id)),
                Some(Err(cause)) if undecided.is_none() => {
                    undecided = Some(format!("{cause} ({}: {})", fact.id, line.split(" (").next().unwrap_or(line)));
                }
                _ => {}
            }
        }
    }
    (labels, first_other, undecided, binding)
}

fn count_text(labels: &[String]) -> String {
    let mut order: Vec<&String> = Vec::new();
    for label in labels {
        if !order.contains(&label) {
            order.push(label);
        }
    }
    order
        .iter()
        .map(|label| format!("{} {label}", labels.iter().filter(|known| known == label).count()))
        .collect::<Vec<_>>()
        .join(", ")
}

/// [R105.6-2] A statement whose form does not hold for a cause that its fact of the agent does
/// not have (a string that is not present, an error of the compiler at its call): its claim is
/// false, so the step is rejected as for each false statement.
fn reject(report: &mut StepReport, place: &str, cause: &str) {
    for claim in report.intent_claims.iter_mut().filter(|claim| claim.place == place) {
        claim.result = IntentResult::False;
        claim.detail = cause.to_string();
    }
}

/// A real edit of the new item of a pair: an entry of the item that is not the pair itself and
/// that can change the behavior.
fn other_edit(report: &StepReport, call: &Call) -> Option<String> {
    let new = plain(call.items.get(1)?);
    report
        .facts
        .iter()
        .find(|fact| {
            fact.at.as_ref().is_some_and(|at| at.item == new)
                && !matches!(
                    fact.kind,
                    Some(semilla_core::EntryKind::Rename | semilla_core::EntryKind::Move | semilla_core::EntryKind::SameCode)
                )
                && !fact.syntax_only
                && fact.category.can_change_behavior()
        })
        .map(|fact| {
            format!(
                "{} ({} at `{}`)",
                fact.id,
                fact.kind.map_or("an edit", semilla_core::EntryKind::name),
                fact.at.as_ref().map_or_default(std::string::ToString::to_string)
            )
        })
}

/// [R105.4-3] The judgment of a pair from its state (R104.1-3): "equal code", "different: N
/// other entries: …", or "not decided: not compared: CAUSE". `None`: the check has no state.
fn pair_state(check: &str) -> Option<String> {
    // The rule mark has the rule of the state, and [R106.3-1] also the rule of all maps together:
    // `(R104.1-3, R106.3-1)`.
    let at = check.find("(R104.1-3")?;
    let close = at + check[at..].find(')')?;
    let head = check[..at].rsplit("; ").next().unwrap_or("").trim();
    let rest = check[close + 1..].trim_start_matches(':').trim_start_matches(';').trim();
    // [R106.3-1] The pair is equal code under the name map and a pair of types (design 106).
    if head.starts_with("equal code under the maps") {
        return Some(format!("equal code under the maps ({rest})"));
    }
    if head.starts_with("equal code") {
        return Some(format!("equal code ({rest})"));
    }
    if head.starts_with("not compared") {
        return Some(format!("not decided: not compared: {rest}"));
    }
    if let Some(count) = head.strip_prefix("a pair with ").and_then(|tail| tail.strip_suffix(" other entries")) {
        let list = rest.split("; ").next().unwrap_or("");
        let code = rest.split_once("; ").map_or_default(|(_, code)| format!("; {code}"));
        return Some(format!("different: {count} other entries: {list}{code}"));
    }
    Some(format!("not decided: {head} ({rest})"))
}

/// [R105.4-4] The judgment of a map of code (R104.6-1, design 94) from its check: "equal code"
/// when each element place is moved code; "not decided" with the real edits inside the map
/// (R104.4-2), each with its own entry.
fn map_judgment(report: &StepReport, result: &str) -> String {
    let number = |marker: &str| {
        result
            .split(marker)
            .next()
            .filter(|head| head.len() < result.len())
            .and_then(|head| head.rsplit(' ').next())
            .map(str::to_string)
    };
    let moved = number(" element place(s) of moved code");
    let differ = number(" element place(s) differ");
    let edits: Vec<String> = report
        .facts
        .iter()
        .filter(|fact| fact.check.contains("a real edit inside the map"))
        .map(|fact| fact.id.clone())
        .collect();
    match (moved, differ) {
        (_, Some(count)) => format!(
            "not decided: {count} element place(s) differ: the real edits inside the map{}",
            if edits.is_empty() {
                String::new()
            } else {
                format!(" ({})", edits.join(", "))
            }
        ),
        (Some(count), None) => format!("equal code ({count} element place(s) are moved code, equal under the maps)"),
        (None, None) => "equal code (the moved code is equal code with the call put in)".into(),
    }
}

/// [R110.1-5] The judgment of a stated extract, inline, or map of code that holds by the syntax:
/// the map check of its compiled form (R104.6-1, R105.4-4), or "not decided: no compiled form
/// of the fact" when the compiled check does not hold or does not run (the fast run).
fn moved_judgment(report: &StepReport, plan: &crate::transforms::Plan, option: &str) -> String {
    let mut words = option.split_whitespace();
    let inline = words.next() == Some("inline");
    let (body, callee) = (words.next().unwrap_or_default(), words.next().unwrap_or_default());
    match plan.translation(inline, body, callee) {
        Ok(text) => map_judgment(report, &text),
        Err(cause) => format!("not decided: no compiled form of the fact: {cause}"),
    }
}

/// [R105.6-1] The statements of one intent file: the calls of the method form, or each claim of
/// the attribute form as a call (the head line names it as the file writes it).
fn statements_of(file: &semilla_core::IntentFile) -> Vec<(Call, String)> {
    if let Some(lowered) = semilla_intent::methods::lower(&file.path, &file.text) {
        return lowered
            .calls
            .into_iter()
            .map(|call| {
                let label = format!("s.{}", call.method);
                (call, label)
            })
            .collect();
    }
    let Ok(parsed) = crate::intent::parse_files(std::slice::from_ref(file)) else {
        return Vec::new();
    };
    let mut out: Vec<(Call, String)> = Vec::new();
    for item in parsed.iter().flat_map(|file| &file.items) {
        let blank = |kind: &str, function: &str, line: usize| Call {
            group: String::new(),
            method: String::new(),
            function: function.to_string(),
            kind: kind.to_string(),
            line,
            column: 1,
            start: 0,
            end: 0,
            end_line: line,
            why: String::new(),
            items: Vec::new(),
            strings: Vec::new(),
            one_side: Vec::new(),
            lines: (0, 0),
            sentence: String::new(),
            error: None,
            construct: String::new(),
            code: Vec::new(),
        };
        match item {
            semilla_intent::Item::Intent(_, place) => out.push((blank("intent", "", place.line), "intent!(…)".to_string())),
            semilla_intent::Item::Claim(claim) => {
                if let Some((known, label)) = out
                    .iter_mut()
                    .find(|(known, _)| !known.function.is_empty() && known.function == claim.func.name && known.kind == claim.attribute)
                {
                    known.items.extend(claim.targets.iter().map(semilla_intent::Target::text));
                    *label = format!("#[{}({})] fn {}", claim.attribute, known.items.join(", "), claim.func.name);
                    continue;
                }
                let mut call = blank(&claim.attribute, &claim.func.name, claim.place.line);
                call.items = claim.targets.iter().map(semilla_intent::Target::text).collect();
                let label = if call.items.is_empty() {
                    format!("#[{}] fn {}", claim.attribute, claim.func.name)
                } else {
                    format!("#[{}({})] fn {}", claim.attribute, call.items.join(", "), claim.func.name)
                };
                out.push((call, label));
            }
            semilla_intent::Item::Relation(_) => {}
        }
    }
    // A statement of the attribute form ends at the line before the next statement.
    let lines = file.text.lines().count();
    let starts: Vec<usize> = out.iter().map(|(call, _)| call.line).collect();
    for (call, _) in &mut out {
        call.end_line = starts
            .iter()
            .copied()
            .filter(|line| *line > call.line)
            .min()
            .map_or(lines, |next| next - 1);
    }
    out
}

/// [R105.5-1] The judgment of a pair of code: from its case table only.
fn table_judgment(report: &StepReport, id: &str) -> (String, String) {
    let (labels, sure, undecided, binding) = cases_of(report, id);
    let judgment = match (labels.is_empty(), sure, undecided) {
        (true, _, _) => {
            let cause = report
                .facts
                .iter()
                .filter(|fact| fact.source.iter().any(|source| source == id))
                .flat_map(|fact| fact.cases.iter())
                .find_map(|line| line.strip_prefix("no case table: "))
                .map(str::to_string);
            format!("not decided: no case table{}", cause.map_or_default(|cause| format!(" ({cause})")))
        }
        (false, Some(case), _) => format!("different: {case}"),
        (false, None, Some(cause)) => format!("not decided: {cause}"),
        (false, None, None) => format!("equal code (case table: {})", count_text(&labels)),
    };
    (judgment, binding)
}

/// [R105.5-1] [R105.6-1] [R105.6-2] The statement of each call of the method form and of each
/// claim of the attribute form, with the result of its form check and the judgment that Semilla
/// derives. A judgment never makes a statement false: only a form that does not hold does.
/// [R110.1-2] [R110.2-5] The kinds of statement whose result comes from the syntax trees only (a
/// `change` with a sentence, not with a property): a compiler error of the intent file gives
/// only their judgment.
const SYNTAX_KINDS: [&str; 9] = ["rewrite", "relation", "new", "removed", "extract", "inlined", "rename", "moved", "change"];

/// [R110.1-4] The result of an added or a removed item comes from the item trees.
const RULE_ONE_SIDE: &str = "R110.1-4";

/// [R110.1-4] [R110.2-3] The item that an added (`added`) or a removed statement names, by the
/// item tree of each version (a `use` line, a glob import, also behind a `cfg` condition). The
/// item is in the tree of its side only. A name that no tree has is an error with the nearest
/// names of the two trees.
/// [R112.2-5] The result of a statement that pass A does not place: "waits for the front end"
/// when its name needs the record of the compiler that the check does not have yet, else "not
/// placed".
fn placed_result(cause: &str) -> &'static str {
    if semilla_core::front::waits(cause) {
        semilla_core::front::WAITS
    } else {
        "not placed"
    }
}

/// The judgment of an added or a removed thing.
fn one_side_judgment(added: bool) -> String {
    format!(
        "not decided: {} code with no {} partner",
        if added { "new" } else { "removed" },
        if added { "old" } else { "new" }
    )
}

/// [R119-11] The node of a field that a string names by the path of its item and its name
/// (`shop::Point.y`): the record of the compiler names the item, and the field is a member of
/// its node in the item tree. `None`: no such field.
/// [R119-16] A parameter is the node that the parser names `param[NAME]` in the signature of its
/// function (`shop::scale/sig/param[k]`, the form of a place in the output): the record of the
/// compiler names the function, and the parameter is a node of its signature.
fn member_node(input: &StepInput, side: usize, text: &str) -> Option<String> {
    let tree = if side == 0 { input.before } else { input.after };
    let resolver = crate::astmap::SyntaxClaims::new([input.before, input.after]);
    if let Some((function, part)) = text.trim().split_once("/sig/param[") {
        let anchor: semilla_core::Anchor = format!("{}/sig/param[{part}", resolver.found(side, function)?).parse().ok()?;
        return semilla_syntax::resolve_node(tree, &anchor).map(|_| anchor.to_string());
    }
    let (parent, field) = text.trim().rsplit_once('.')?;
    let node = format!("{}.{field}", resolver.found(side, parent)?);
    tree.items
        .get(&node)
        .filter(|item| item.kind == semilla_syntax::ItemKind::Field)
        .map(|_| node)
}

/// [R119-11] The check of an `added` or a `removed` statement whose strings each name an item
/// or a member of the item tree (not a file, not a manifest key), on its side only (the check
/// of R105.3-8 holds). `None`: another statement.
fn member_check(input: &StepInput, call: &Call) -> Option<String> {
    let (added, side) = match call.method.as_str() {
        "added" => (true, 1),
        "removed" => (false, 0),
        _ => return None,
    };
    let tree = if added { input.after } else { input.before };
    let nodes: Option<Vec<String>> = call
        .strings
        .iter()
        .map(|text| {
            let own = tree.items.get(text.trim()).filter(|item| item.kind != semilla_syntax::ItemKind::Use);
            own.map(|item| item.path.clone()).or_else(|| member_node(input, side, text))
        })
        .collect();
    nodes.filter(|nodes| !nodes.is_empty()).map(|nodes| {
        format!(
            "the step {} `{}` (R105.3-8, R119-11)",
            if added { "adds" } else { "removes" },
            nodes.join("`, `")
        )
    })
}

/// [R134-3] The check of a claim: pass A places it by its anchors, and the compiled check gives
/// its result.
const CLAIM_PLACED: &str = "the anchors of the claim place it (R134-3); the compiled check";

fn one_side(input: &StepInput, item: &str, added: bool) -> Result<String, String> {
    let resolver = crate::astmap::SyntaxClaims::new([input.before, input.after]);
    // [R112.2-1] Before the front end record, the name waits: no tree path places it.
    let near = resolver.nearest(&format!("{}{item}", if added { "after::" } else { "before::" }));
    if near.contains(crate::astmap::WAITS) {
        return Err(format!("not placed: `{item}` has no item yet{near}"));
    }
    let [old, new] = [0, 1].map(|side| resolver.found(side, item));
    let (own, other, side, other_side) = if added { (new, old, "new", "old") } else { (old, new, "old", "new") };
    match (own, other) {
        (Some(found), None) => Ok(found),
        (Some(found), Some(_)) => Err(format!(
            "`{found}` is in the {other_side} tree too: it is not an item that the step {} ({RULE_ONE_SIDE})",
            if added { "adds" } else { "removes" }
        )),
        // [R112.2-1] A name in code that the compiler did not see is not placed.
        (None, _) if near.contains(crate::astmap::UNSEEN) => Err(format!("not placed: `{item}` has no item of the compiler{near}")),
        // [R110.2-3] [R112.2-1] The nearest names come from the record of the compiler.
        (None, _) => Err(format!(
            "`{item}` is not in the {side} tree: it is not an item that the step {} ({RULE_ONE_SIDE}){near}",
            if added { "adds" } else { "removes" }
        )),
    }
}

/// [R110.1-3] The judgment of a pair of types that holds by the syntax: the compiled conversion
/// and the uses that follow it (R103.3-1), or "not decided" with no compiled form.
fn relation_judgment(pair: &crate::typepair::Checked) -> String {
    match &pair.untranslated {
        Some(cause) => format!("not decided: no compiled form of the fact: {cause}"),
        None => format!(
            "equal code under the map for each use that follows (R103.3-1): `{}` → `{}`, {} field line(s), {} node(s) follow in {} body(ies); not decided for each other use",
            pair.old,
            pair.new,
            pair.lines.len(),
            pair.follows.len(),
            pair.bodies.len()
        ),
    }
}

pub(crate) fn apply(input: &StepInput, bodies: &impl crate::BodyOracle, outcome: &mut StepOutcome) {
    if input.step.agent.intent.is_empty() {
        return;
    }
    // [R105.7-3] The messages of an error of the compiler in the intent crate: the output prints
    // them, a statement at their place is false, and a statement that needs the compiled file is
    // not checked.
    let broken = matches!(bodies.intent_anchors(input.step), Some(Err(_)));
    // [R121-3] An error at one statement leaves the file compiled: the messages come also then.
    let messages = bodies.intent_messages(input.step);
    // [R110.1-2] The cause of no compiled form of each pair of code that holds by the syntax.
    let untranslated: BTreeMap<String, String> = outcome
        .transforms
        .rewrites
        .statements
        .iter()
        .filter_map(|statement| Some((statement.text(), statement.untranslated.clone()?)))
        .collect();
    // [R110.1-3] The judgment of each pair of types that holds by the syntax.
    let relations: BTreeMap<String, String> = outcome
        .transforms
        .types
        .iter()
        .filter(|pair| !pair.derived && pair.error.is_none())
        .map(|pair| (pair.text(), relation_judgment(pair)))
        .collect();
    let moved = &outcome.transforms;
    let report = &mut outcome.report;
    report.intent_messages = messages.iter().map(|(_, _, text)| text.clone()).collect();
    let mut found: Vec<MethodStatement> = Vec::new();
    for file in &input.step.agent.intent {
        let method_form = semilla_intent::methods::is_method_form(&file.text);
        let parsed = semilla_intent::heads::as_file(&file.path, &semilla_intent::methods::full_text(&file.path, &file.text));
        for (call, label) in statements_of(file) {
            let call = &call;
            let mut entry = MethodStatement {
                method: label,
                file: file.path.clone(),
                line: call.line,
                column: call.column,
                group: call.group.clone(),
                construct: call.construct.clone(),
                ..Default::default()
            };
            for (name, old) in &call.one_side {
                entry.notes.push(format!(
                    "a hole of one side: the {} code reads `{name}` (R105.3-3)",
                    if *old { "old" } else { "new" }
                ));
            }
            let place = format!("{}:{}", file.path, call.line);
            if let Some(error) = &call.error {
                entry.result = "false".into();
                entry.cause = format!("{error} (an error of the form: the call has no statement)");
                found.push(entry);
                continue;
            }
            let claim = report.intent_claims.iter().position(|claim| {
                claim.place == place && (claim.kind == call.kind || (call.kind == "intent" && claim.result == IntentResult::Shown))
            });
            // [R106.4-3] The reason for a spotlight: the step reads it as the option `--reason`.
            if call.kind == "reason" {
                let key = call.strings.first().cloned().unwrap_or_default();
                let of_key = |fact: &&semilla_core::Fact| {
                    fact.spotlight
                        && (fact.reason_place() == key
                            || fact.reason_item.as_deref() == Some(key.as_str())
                            || key
                                .strip_prefix(semilla_core::report::KIND_KEY)
                                .is_some_and(|kind| fact.kind() == Some(kind)))
                };
                let known = report.facts.iter().any(|fact| of_key(&fact));
                // [R130-1] [R130-18] A reason on Rust code is no statement of the language: the
                // result `removed`, and the spotlight stays a proposal.
                let on_rust = report
                    .facts
                    .iter()
                    .filter(of_key)
                    .any(|fact| fact.on_rust_code(|file| [input.before, input.after].iter().any(|tree| tree.is_rust_file(file))));
                entry.result = "stated".into();
                entry.check = format!("the reason of the spotlight `{key}`: Semilla does not check it");
                if on_rust {
                    crate::textcover::Text::removed(&mut entry);
                }
                if !known {
                    entry.notes.push(format!("note: no spotlight of the step has the key `{key}`"));
                }
                found.push(entry);
                continue;
            }
            if call.kind == "intent" {
                entry.result = "shown".into();
                entry.id = claim.map_or_default(|at| report.intent_claims[at].id.clone());
                entry.check = "the intent of the step: Semilla does not check it".into();
                found.push(entry);
                continue;
            }
            let texts = fact_texts(call, &parsed);
            let agent = report.agent_facts.iter().position(|fact| is_fact_of(fact, &texts));
            entry.id = agent
                .map(|at| report.agent_facts[at].id.clone())
                .or_else(|| claim.map(|at| report.intent_claims[at].id.clone()))
                .unwrap_or_default();
            // [R105.7-3] A compiler error: a statement that needs the compiled file (a compare, a
            // property claim) is false at the call and not checked elsewhere. [R110.1-2]
            // [R110.2-5] A statement that is checked on the syntax keeps its result: an error at
            // its call gives only its judgment. A `change` claim with no body is on the syntax: a
            // text (`Stated`), or a form with a check of its own on the item trees (`Hint`: an
            // item string of `added`, a construct, a manifest fact).
            let error_here = messages
                .iter()
                .find(|(path, line, _)| *path == file.path && (call.line..=call.end_line.max(call.line)).contains(line))
                .map(|(_, _, text)| text.lines().next().unwrap_or("").to_string());
            let on_syntax = SYNTAX_KINDS.contains(&call.kind.as_str())
                && !(call.kind == "change"
                    && claim.is_some_and(|at| !matches!(report.intent_claims[at].result, IntentResult::Stated | IntentResult::Hint)));
            let facade_limit = error_here.is_some() && crate::astmap::facade_limit(input, &call.items);
            if (broken || error_here.is_some()) && !on_syntax {
                if facade_limit {
                    entry.result = "not checked".into();
                    entry.cause = crate::astmap::FACADE_LIMIT.into();
                    found.push(entry);
                    continue;
                }
                if let Some(text) = &error_here {
                    entry.result = "false".into();
                    entry.cause = format!("the compiler gives an error at this statement: {text}");
                    // A claim of the attribute form keeps its result of today (an error of the claim).
                    if method_form {
                        reject(report, &place, &entry.cause);
                    }
                    found.push(entry);
                    continue;
                }
                entry.result = "not checked".into();
                entry.cause = format!(
                    "the file has a compiler error (above), and this statement needs the compiled file: `semilla intent check {}` gives each error",
                    file.path
                );
                found.push(entry);
                continue;
            }
            match (agent, claim) {
                (Some(at), _) => {
                    let fact = &report.agent_facts[at];
                    let (holds, result, sentence) = (fact.holds, fact.result.clone(), fact.kind == "change");
                    let nearest: Vec<String> = fact.notes.iter().take(2).cloned().collect();
                    let removed = fact.removed();
                    // [R105.3-8] A string: present on its side only.
                    let mut side_cause = None;
                    for text in &call.strings {
                        let (old, new) = (
                            present(input.before, text) || member_node(input, 0, text).is_some(),
                            present(input.after, text) || member_node(input, 1, text).is_some(),
                        );
                        side_cause = match call.method.as_str() {
                            "added" if !new => Some(format!("`{text}` is not in the new tree")),
                            "added" if old => Some(format!(
                                "`{text}` is in the old tree too: an added thing has no old partner (state its edit with the form that its proposal prints)"
                            )),
                            "removed" if !old => Some(format!("`{text}` is not in the old tree")),
                            "removed" if new => Some(format!(
                                "`{text}` is in the new tree too: a removed thing has no new partner (state its edit with the form that its proposal prints)"
                            )),
                            // [R130-4] A new construct: the check of its place resolves the
                            // string and names the candidates. [R130-1] A removed text on Rust code
                            // rejects nothing, also when its place names nothing.
                            _ if !old && !new && !crate::textcover::Text::has_check(call) && !removed => {
                                Some(format!("`{text}` names nothing of the two trees"))
                            }
                            _ => None,
                        };
                        if side_cause.is_some() {
                            break;
                        }
                    }
                    if let Some(cause) = side_cause {
                        let fact = &mut report.agent_facts[at];
                        fact.holds = false;
                        fact.result = format!("false: {cause} (R105.3-8)");
                        entry.result = "false".into();
                        entry.cause = cause;
                    } else if let Some(cause) = result.strip_prefix("not placed: ").filter(|_| !holds) {
                        // [R110.2-2] A statement that the item tree cannot place. [R112.2-5] A
                        // statement whose name waits for the front end has no result yet.
                        entry.result = placed_result(cause).into();
                        entry.cause = cause.to_string();
                    } else if report.agent_facts[at].result == crate::agent::REMOVED
                        && !crate::textcover::Text::has_check(call)
                        && (crate::textcover::Text { input, call }).on_rust()
                    {
                        // [R130-1] A text on Rust code is no statement of the language: one result,
                        // no line, and no reject of the step, also when its place has no edit.
                        crate::textcover::Text::removed(&mut entry);
                    } else if !holds
                        && (!call.construct.is_empty() || crate::treeforms::Kind::of(&call.method).is_some())
                        && report.agent_facts[at].kept_only
                    {
                        // [R130-11] A new construct needs only an edit at its place: an edit that
                        // keeps the behavior is an edit too.
                        let agent = &mut report.agent_facts[at];
                        agent.holds = true;
                        agent.result = "holds: the place has an edit".into();
                        crate::textcover::Text { input, call }.result(agent, &mut entry, "the edits keep the behavior");
                    } else if !holds {
                        entry.result = "false".into();
                        entry.cause = std::iter::once(result.trim_start_matches("false: ").to_string())
                            .chain(nearest)
                            .collect::<Vec<_>>()
                            .join("; ");
                    } else if let Some(check) = member_check(input, call) {
                        // [R119-11] An added or a removed item or member of the item tree, named
                        // by a string: the check of R105.3-8 is its form.
                        entry.result = "the form holds".into();
                        entry.check = check;
                        entry.judgment = one_side_judgment(call.method == "added");
                    } else if sentence {
                        // [R130-1] A text: a note on Rust code, a statement of a file that is not
                        // Rust code, a fact of a manifest, or a new construct.
                        crate::textcover::Text { input, call }.result(&mut report.agent_facts[at], &mut entry, result.trim_start_matches("holds: "));
                    } else {
                        entry.result = "the form holds".into();
                        let id = entry.id.clone();
                        match call.kind.as_str() {
                            "rewrite" => {
                                let (judgment, binding) = table_judgment(report, &id);
                                let (labels, _, _, _) = cases_of(report, &id);
                                let binding = if binding.is_empty() {
                                    String::new()
                                } else {
                                    format!("; at the first site {binding}")
                                };
                                let table = if labels.is_empty() {
                                    String::new()
                                } else {
                                    format!("; case table: {}", count_text(&labels))
                                };
                                entry.check = format!("{}{binding}{table}", result.trim_start_matches("holds: "));
                                // [R110.1-2] A fact that pass B cannot translate is never equal code.
                                entry.judgment = match untranslated.get(&report.agent_facts[at].text) {
                                    Some(cause) => format!("not decided: no compiled form of the fact: {cause}"),
                                    None => judgment,
                                };
                            }
                            "rename" | "moved" => {
                                entry.check = result.trim_start_matches("holds: ").to_string();
                                // [R105.4-3] The state of the pair (R104.1-3) in the check of its entry.
                                let own: Vec<String> = report.agent_facts[at]
                                    .facts
                                    .iter()
                                    .map(|text| text.split([' ', ':']).next().unwrap_or("").to_string())
                                    .collect();
                                let state = report
                                    .facts
                                    .iter()
                                    .filter(|fact| {
                                        own.contains(&fact.id)
                                            && matches!(fact.kind, Some(semilla_core::EntryKind::Rename | semilla_core::EntryKind::Move))
                                    })
                                    .find_map(|fact| pair_state(&fact.check));
                                entry.judgment = match state {
                                    Some(judgment) => judgment,
                                    None => match other_edit(report, call) {
                                        Some(edit) => format!("not decided: the new item has another edit: {edit}"),
                                        None => "not decided: the entry of the pair has no state".into(),
                                    },
                                };
                            }
                            "extract" | "inlined" => {
                                entry.check = result.trim_start_matches("holds: ").to_string();
                                let option = report.agent_facts[at].options.first().cloned().unwrap_or_default();
                                entry.judgment = moved_judgment(report, moved, &option);
                            }
                            "relation" => {
                                entry.check = result.trim_start_matches("holds: ").to_string();
                                entry.judgment = relations.get(&report.agent_facts[at].text).cloned().unwrap_or_default();
                            }
                            _ => {
                                entry.check = result.trim_start_matches("holds: ").to_string();
                                entry.judgment = "not decided: no compare of this statement".into();
                            }
                        }
                    }
                }
                (None, Some(at)) if matches!(call.kind.as_str(), "new" | "removed") => {
                    // [R105.3-8] [R110.1-4] An added or a removed item: on its side only, by the
                    // item trees.
                    let added = call.kind == "new";
                    let item = call.items.first().map_or_default(|item| plain(item));
                    match one_side(input, &item, added) {
                        Ok(found) => {
                            entry.result = "the form holds".into();
                            entry.check = format!("the step {} `{found}` ({RULE_ONE_SIDE})", if added { "adds" } else { "removes" });
                            entry.judgment = one_side_judgment(added);
                        }
                        Err(cause) => {
                            // An error of the claim itself (an anchor of the wrong kind) stays.
                            // [R112.2-5] A name that waits for the front end gives no result yet:
                            // the check in the background gives it.
                            let claim = &mut report.intent_claims[at];
                            if claim.result != IntentResult::Error {
                                claim.result = if semilla_core::front::waits(&cause) {
                                    IntentResult::Pending
                                } else {
                                    IntentResult::False
                                };
                                claim.detail = format!("{cause} (R105.3-8)");
                            }
                            entry.result = if cause.starts_with("not placed") {
                                placed_result(&cause)
                            } else {
                                "false"
                            }
                            .into();
                            entry.cause = cause;
                        }
                    }
                }
                (None, Some(at)) => {
                    let claim = &mut report.intent_claims[at];
                    let detail = claim.detail.clone();
                    // [R134-3] A claim has no form on the syntax tree: pass A places it by its
                    // anchors, so its result is "stated" in each run. The compiled check (the
                    // compare, the solver, the compile of the intent crate) gives the judgment.
                    entry.result = "stated".into();
                    match claim.result {
                        IntentResult::Proved => {
                            entry.check = format!("the claim is proved ({detail})");
                            entry.judgment = if call.kind == "same" {
                                format!("equal code (the compare proves the two versions equal: {detail})")
                            } else {
                                "not decided: a property claim is not a compare".into()
                            };
                        }
                        IntentResult::False => {
                            entry.check = format!("{CLAIM_PLACED}: the claim is false");
                            entry.judgment = if call.kind == "same" {
                                format!("different: {detail}")
                            } else {
                                format!("false: {detail}")
                            };
                        }
                        IntentResult::Error => {
                            entry.check = format!("{CLAIM_PLACED}: no compiled form of the claim");
                            entry.judgment = format!("not decided: {detail}");
                        }
                        _ => {
                            entry.check = format!("{}: {detail}", claim.result.word());
                            entry.judgment = "not decided: the claim is not checked".into();
                        }
                    }
                }
                (None, None) => {
                    entry.result = "false".into();
                    entry.cause = "Semilla gives no result for this statement (a defect of Semilla: it has no fact and no claim)".into();
                }
            }
            if let Some(text) = error_here.filter(|_| matches!(entry.result.as_str(), "the form holds" | "stated")) {
                entry.judgment = if facade_limit {
                    format!("not decided: no compiled form of the fact: {}", crate::astmap::FACADE_LIMIT)
                } else {
                    format!("not decided: no compiled form of the fact: the compiler gives an error at this statement: {text}")
                };
            }
            found.push(entry);
        }
    }
    // [R107.5-3] A constant string shows as its string in the block (a text of the output only:
    // the judgment comes from the case table before this step).
    for entry in &mut found {
        entry.judgment = crate::cases::string_constants(&entry.judgment);
        entry.check = crate::cases::string_constants(&entry.check);
    }
    report.method_calls = found;
    crate::astmap::Named {
        trees: [input.before, input.after],
    }
    .report(report);
}

#[cfg(test)]
mod tests {
    use super::*;

    // rule+ R105.4-11
    // rule- R105.4-11
    #[test]
    fn the_judgment_of_a_pair_and_of_a_map_comes_from_their_checks() {
        let state = pair_state(
            "R90.2-5, the pair check holds; a pair with 2 other entries (R104.1-3): f2, f3; the compiled code of 1 of 1 body(ies) differs under the name map",
        );
        assert_eq!(
            state.as_deref(),
            Some("different: 2 other entries: f2, f3; the compiled code of 1 of 1 body(ies) differs under the name map")
        );
        assert_eq!(
            pair_state("the pair check holds; not compared (R104.1-3): the compare has 2 body(ies) of the pair on one side only").as_deref(),
            Some("not decided: not compared: the compare has 2 body(ies) of the pair on one side only")
        );
        assert_eq!(
            pair_state("the pair check holds; equal code (R104.1-3): the compiled code of 1 body(ies) is equal under the name map").as_deref(),
            Some("equal code (the compiled code of 1 body(ies) is equal under the name map)")
        );
        assert_eq!(pair_state("the pair check holds"), None);
        // [R106.3-1] The state of all maps together (design 106).
        assert_eq!(pair_state("the pair check holds; equal code under the maps (R104.1-3, R106.3-1): the compiled code of 1 body(ies) is equal under the name map and the pair of types `fn view`").as_deref(), Some("equal code under the maps (the compiled code of 1 body(ies) is equal under the name map and the pair of types `fn view`)"));
        let report = StepReport::default();
        assert_eq!(
            map_judgment(
                &report,
                "holds: the map check finds 3 element place(s) of moved code (equal under the maps); 2 element place(s) differ: real edits inside the map (R104.4-2) (R104.4-1)"
            ),
            "not decided: 2 element place(s) differ: the real edits inside the map"
        );
        assert_eq!(
            map_judgment(
                &report,
                "holds: the map check finds 4 element place(s) of moved code (equal under the maps) (R104.4-1)"
            ),
            "equal code (4 element place(s) are moved code, equal under the maps)"
        );
    }

    // rule+ R105.5-2
    // rule- R105.5-2
    #[test]
    fn a_case_with_other_calls_is_not_decided_and_a_case_with_other_values_is_a_difference() {
        let calls = "changed (the result: `RefMut::<'_, K, V>::reserve_entries(&mut IndexMapCore::<K, V>::borrow_mut(&mut (*m)), n)` → `IndexMapCore::<K, V>::reserve_entries(&mut (*m), n)`)";
        let found = case_class("changed", calls).unwrap().unwrap_err();
        // [R107.5-4] The callees of the two sides apart.
        assert!(
            found.contains(
                "the old code calls `RefMut::reserve_entries`, `IndexMapCore::borrow_mut`, and the new code calls `IndexMapCore::reserve_entries`"
            ),
            "{found}"
        );
        assert_eq!(
            case_class("changed", "changed (the drops: none → `const u32 = 0`)"),
            Some(Err(
                "the form cannot decide; only the drops differ (the drops: none → `const u32 = 0`)".into()
            ))
        );
        let clone = "changed (the result: `<T as Clone>::clone(&shared (*x))` → `<T as ToOwned>::to_owned(&shared (*x))`; the effects: call `<T as Clone>::clone(&shared (*x))` → call `<T as ToOwned>::to_owned(&shared (*x))`)";
        assert_eq!(callees("`<T as Clone>::clone(&shared (*x))`"), ["clone"]);
        assert_eq!(
            case_class("changed", clone),
            Some(Err(
                "the form cannot decide; the old code calls `clone`, and the new code calls `to_owned`".into()
            ))
        );
        // Negative: the same calls with another value, an end of another kind, and a case with no
        // partner are differences for sure.
        assert_eq!(
            case_class("changed", "changed (the result: `f(x, const 1_u32)` → `f(x, const 2_u32)`)"),
            Some(Ok(()))
        );
        assert_eq!(case_class("changed", "changed (the end: returns `x` → a panic (`fail()`))"), Some(Ok(())));
        assert_eq!(case_class("new", "new (after: returns `x`)"), Some(Ok(())));
        assert_eq!(case_class("equal code", "equal code (both returns `x`)"), None);
    }
}

#[cfg(test)]
mod tests107 {
    use super::*;

    #[test]
    fn the_number_of_a_fact_of_the_agent_is_the_order_of_its_statement_in_the_file() {
        let text = "/// Two.\nfn g(s: &mut Step) {\n    s.changed(after::shop::pick, \"Pick.\");\n    s.rewritten(|x: u32| before::shop::f(x), |x: u32| after::shop::g(x), \"Clamp.\");\n}\n";
        let file = semilla_core::IntentFile {
            path: "step.rs".into(),
            text: semilla_intent::methods::full_text("step.rs", text),
        };
        let texts = statement_texts(std::slice::from_ref(&file));
        assert_eq!(texts.len(), 2, "{texts:?}");
        // The check order: the `same` facts first, then the `change` facts, then an option.
        let rewrite = semilla_core::report::AgentFact {
            options: vec![texts[1][0].clone()],
            ..Default::default()
        };
        let change = semilla_core::report::AgentFact {
            options: vec![texts[0][0].clone()],
            ..Default::default()
        };
        let option = semilla_core::report::AgentFact {
            options: vec!["rename a b".into()],
            ..Default::default()
        };
        assert_eq!(number_order(&[&rewrite, &change, &option], std::slice::from_ref(&file)), [1, 0, 2]);
        // Negative: with no intent file the order of the check stays.
        assert_eq!(number_order(&[&rewrite, &change, &option], &[]), [0, 1, 2]);
    }
}
