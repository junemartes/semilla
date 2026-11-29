//! Design 104: a pair of items is a pair; each other difference is an entry inside it.
//!
//! - [R104.1-3] The state of a pair: "equal code" (a guarantee: the compare read each body of
//!   the pair and each one is equal under the name map), "a pair with N other entries" (each
//!   other difference is an entry of its own: a new gate, a changed signature, an edit of a
//!   body), or "not compared" (a body of the pair is on one side of the compare only). The pair
//!   holds in each state; only "equal code" is a guarantee of the compiled code.
//! - [R104.1-2] A new `cfg` gate on the path of a moved item is a difference inside the pair:
//!   the line names the gate and the entries of the attribute edits that make it.
//!
//! The pass reads the data of the step: the facts of the pairs, the compare of the bodies, and
//! the entries of the map. No search, no solver.

use semilla_core::{Category, EntryKind, Fact, Position};
use semilla_syntax::{ItemKind, Workspace};

use crate::{BodyStatus, StepInput, StepOutcome};

/// The name of the phase in the timing of a step.
pub const PHASE: &str = "the pairs of items (design 104)";

pub const RULE_GATE: &str = "R104.1-2";
pub const RULE_IMPL: &str = "R104.3-3";
/// [R106.3-1] All maps together (design 106).
pub const RULE_MAPS: &str = "R106.3-1";
pub const RULE_STATE: &str = "R104.1-3";
pub(crate) const RULE_PASS_A: &str = "R106.14-1";

/// True if `path` is `root` or an item in it.
fn under(path: &str, root: &str) -> bool {
    path == root
        || path
            .strip_prefix(root)
            .is_some_and(|rest| rest.starts_with("::") || rest.starts_with('.'))
}

/// The modules and the other owners of a path, from the nearest to the crate root.
fn owners(path: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut current = crate::identity::owner(path);
    while !current.is_empty() {
        out.push(current);
        current = crate::identity::owner(current);
    }
    out
}

/// [R104.1-2] [R104.1-3] The state of each pair of items of the step, in the check of its entry.
pub(crate) fn apply(input: &StepInput, outcome: &mut StepOutcome) {
    let body_index = crate::checks::BodyIndex::new(&outcome.bodies, input.after, input.before);
    let mut updates: Vec<(usize, String)> = Vec::new();
    // [R104.1-3] A pair whose bodies the compare did not pair has no compare word "code equal":
    // "equal code" is a guarantee only for compared code.
    let mut not_compared: Vec<usize> = Vec::new();
    for (index, fact) in outcome.report.facts.iter().enumerate().filter(|(_, fact)| fact.part == "identity") {
        let Some(old) = fact.at.as_ref().map(|at| at.item.clone()) else {
            continue;
        };
        let Some(new) = outcome.renames.items.get(&old).cloned() else { continue };
        // The bodies of the pair: each compiled body of an item of the new path (the compare
        // gives it the new name), and each body of the old path that the compare did not pair.
        let mut compared = 0usize;
        let mut differ: Vec<String> = Vec::new();
        let mut alone: Vec<String> = Vec::new();
        for body in &outcome.bodies {
            let Some(item) = body_index.item_of(body) else { continue };
            if !(under(&item, &new) || under(&item, &old)) {
                continue;
            }
            match &body.status {
                BodyStatus::Equal { .. } => compared += 1,
                BodyStatus::Different { .. } => {
                    compared += 1;
                    differ.push(body.name.clone());
                }
                BodyStatus::BeforeOnly | BodyStatus::AfterOnly => alone.push(body.name.clone()),
            }
        }
        // [R106.3-1] All maps together: a body of the pair whose compiled code differs under the
        // name map and is equal under the name map and a pair of types that holds with only
        // "maps" lines is equal code under the maps (a guarantee: the bodies are compared).
        let typed: Vec<&crate::typepair::Checked> = outcome.transforms.types.iter().filter(|pair| pair.guarantee()).collect();
        let under_types: Vec<String> = differ
            .iter()
            .filter(|body| typed.iter().any(|pair| pair.equal.contains(body)))
            .cloned()
            .collect();
        let by: Vec<String> = typed
            .iter()
            .filter(|pair| under_types.iter().any(|body| pair.equal.contains(body)))
            .map(|pair| pair.label())
            .collect();
        differ.retain(|body| !under_types.contains(body));
        let maps_text = if under_types.is_empty() {
            String::new()
        } else {
            format!(" and {}", by.join(", "))
        };
        // Each other entry of an item of the pair: an edit under the name map.
        // A line of the public API of the pair (R92.4-1) is a part of the pair, not a difference.
        let inside = |other: &Fact| {
            other.id != fact.id
                && other.part != "identity"
                && !matches!(other.category, Category::Move | Category::Rename)
                && other.at.as_ref().is_some_and(|at| under(&at.item, &new) || under(&at.item, &old))
        };
        // [R106.3-1] When each body of the pair is equal code under the maps, a change of the
        // compiled code with no edit at its place (R92.4-1) is the change that the maps explain.
        // [R106.15-2] An entry of the nodes of such a pair of types is a part of its map too:
        // the pair of types joins no entries, so its nodes in the bodies of the pair are
        // entries of their own.
        let typed_facts: std::collections::BTreeSet<usize> = typed
            .iter()
            .filter(|pair| under_types.iter().any(|body| pair.equal.contains(body)))
            .flat_map(|pair| &pair.edits)
            .filter_map(|edit| outcome.fact_of.get(*edit).copied().flatten())
            .collect();
        let explained = |at: usize, other: &Fact| differ.is_empty() && !under_types.is_empty() && (other.no_edit() || typed_facts.contains(&at));
        let mut others: Vec<String> = outcome
            .report
            .facts
            .iter()
            .enumerate()
            .filter(|(at, other)| inside(other) && !explained(*at, other))
            .map(|(_, other)| other.id.clone())
            .collect();
        // [R104.1-2] The new gate: the attribute edits of an owner of the new or the old path.
        let gate = outcome
            .pair_gates
            .iter()
            .find(|(from, to, _)| *from == old && *to == new)
            .map(|(_, _, text)| text.clone());
        let mut gate_text = String::new();
        if let Some(text) = &gate {
            let roots: Vec<&str> = owners(&new).into_iter().chain(owners(&old)).collect();
            let gates: Vec<String> = outcome
                .report
                .facts
                .iter()
                .filter(|other| other.category == Category::Attribute || other.category == Category::Added || other.category == Category::Removed)
                .filter(|other| other.at.as_ref().is_some_and(|at| roots.contains(&at.item.as_str())) && other.description.contains("cfg"))
                .map(|other| other.id.clone())
                .collect();
            let links = if gates.is_empty() {
                "the gate is an edit of a parent module".to_string()
            } else {
                format!("the entries of the gate: {}", gates.join(", "))
            };
            gate_text = format!("; a new gate ({RULE_GATE}): {text}; {links}");
            for id in gates {
                if !others.contains(&id) {
                    others.push(id);
                }
            }
        }
        others.sort_by_key(|id| id.trim_start_matches('f').parse::<usize>().unwrap_or(usize::MAX));
        if !alone.is_empty() {
            not_compared.push(index);
        }
        let state = if fact.compare == semilla_core::Compare::Pending {
            // [R106.14-1] A pair of the syntax with no compiled code: pass A gives no guarantee.
            format!("waits for the compiled check ({RULE_PASS_A}): the pair comes from the syntax, and no compiled code is compared")
        } else if !alone.is_empty() {
            let list: Vec<String> = alone.iter().take(3).map(|name| format!("`{name}`")).collect();
            format!(
                "not compared ({RULE_STATE}): the compare has {} body(ies) of the pair on one side only ({}), so the pair gives no guarantee of the compiled code",
                alone.len(),
                list.join(", ")
            )
        } else if differ.is_empty() && others.is_empty() && gate.is_none() {
            if compared == 0 {
                format!("equal code ({RULE_STATE}): no other difference, and the pair has no compiled body")
            } else if under_types.is_empty() {
                format!("equal code ({RULE_STATE}): the compiled code of {compared} body(ies) is equal under the name map")
            } else {
                format!(
                    "equal code under the maps ({RULE_STATE}, {RULE_MAPS}): the compiled code of {compared} body(ies) is equal under the name map{maps_text}"
                )
            }
        } else {
            let code = if differ.is_empty() {
                format!("the compiled code of {compared} body(ies) is equal under the name map{maps_text}")
            } else if under_types.is_empty() {
                format!("the compiled code of {} of {compared} body(ies) differs under the name map", differ.len())
            } else {
                format!(
                    "the compiled code of {} of {compared} body(ies) differs under the name map{maps_text}",
                    differ.len()
                )
            };
            if others.is_empty() && gate.is_some() {
                format!("a pair with a new gate and no other entry ({RULE_STATE}); {code}")
            } else if others.is_empty() {
                format!("a pair with no other entry ({RULE_STATE}); {code}")
            } else {
                format!("a pair with {} other entries ({RULE_STATE}): {}; {code}", others.len(), others.join(", "))
            }
        };
        updates.push((index, format!("{state}{gate_text}")));
    }
    for index in not_compared {
        let fact = &mut outcome.report.facts[index];
        if fact.compare == semilla_core::Compare::CodeEqual {
            fact.compare = semilla_core::Compare::NoCompare;
        }
    }
    for (index, state) in updates {
        let fact = &mut outcome.report.facts[index];
        let before = fact.check.len();
        let at = fact.check.find("the pair check holds");
        fact.check = match fact.check.split_once("the pair check holds") {
            Some((head, tail)) => format!("{head}the pair check holds; {state}{tail}"),
            None => format!("{}; {state}", fact.check),
        };
        // [R106.21-2] The state inside the start of the check makes the start longer.
        if at.is_some_and(|at| at < fact.check_head) {
            fact.check_head += fact.check.len().saturating_sub(before);
        }
    }
}

/// The header of an impl block in its path: the text after `impl ` with no module and no twin
/// number (`m::impl <&[u8] as Compare<Caseless<u8>>>#1` gives `<&[u8] as Compare<Caseless<u8>>>`).
fn impl_header(path: &str) -> Option<String> {
    let (_, header) = path.split_once("::impl ")?;
    let header = match header.rsplit_once('#') {
        Some((head, number)) if number.chars().all(|c| c.is_ascii_digit()) => head,
        _ => header,
    };
    Some(header.split_whitespace().collect::<String>())
}

/// The changed lines of a step in a range of lines of a file, on one side, and the blank changed
/// lines next to them.
fn changed_in(report: &semilla_core::StepReport, tree: &Workspace, file: &str, old: bool, start: usize, end: usize) -> Vec<usize> {
    let changed: Vec<usize> = report
        .hunks
        .iter()
        .filter(|hunk| hunk.file == file)
        .flat_map(|hunk| {
            let (from, to) = hunk.range(old);
            from..to
        })
        .collect();
    let text: Vec<&str> = tree.rust_files.get(file).map_or_default(|text| text.lines().collect());
    let blank = |line: usize| line >= 1 && text.get(line - 1).is_some_and(|text| text.trim().is_empty());
    let mut out: Vec<usize> = changed.iter().copied().filter(|line| start <= *line && *line <= end).collect();
    let more: Vec<usize> = changed
        .iter()
        .copied()
        .filter(|line| blank(*line) && (out.contains(&(line + 1)) || out.contains(&line.saturating_sub(1))))
        .collect();
    out.extend(more);
    out.sort_unstable();
    out.dedup();
    out
}

/// [R104.3-3] An impl block that the step removes from one module and adds to another module
/// with an equal header (the type and the trait as the text names them) is a pair that Semilla
/// derives, when it is the only candidate of the two blocks: its methods keep their compiled
/// names, so the compare reads them. The two entries become one move: each changed line of the
/// two blocks (and a blank changed line next to one) is a line of the move; each other
/// difference keeps its own entry. With two candidates, the two entries stay, with a note.
pub(crate) fn impl_moves(input: &StepInput, outcome: &mut StepOutcome) {
    let trees = [input.before, input.after];
    // An impl block, or a method of an impl block: the key is the header of the block (and the
    // name of the method).
    let side_of = |fact: &Fact, tree: &Workspace| {
        fact.at
            .as_ref()
            .and_then(|at| tree.items.get(&at.item))
            .filter(|item| item.kind == ItemKind::Impl || (item.kind == ItemKind::Fn && block_of(tree, item).is_some()))
            .map(|item| item.path.clone())
    };
    let removed: Vec<(usize, String)> = outcome
        .report
        .facts
        .iter()
        .enumerate()
        .filter(|(_, fact)| fact.kind == Some(EntryKind::Delete) && fact.at.as_ref().is_some_and(|at| at.path.is_empty()))
        .filter_map(|(index, fact)| {
            side_of(fact, trees[0])
                .filter(|path| !trees[1].items.contains_key(path))
                .map(|path| (index, path))
        })
        .collect();
    let added: Vec<(usize, String)> = outcome
        .report
        .facts
        .iter()
        .enumerate()
        .filter(|(_, fact)| fact.kind == Some(EntryKind::Add) && fact.at.as_ref().is_some_and(|at| at.path.is_empty()))
        .filter_map(|(index, fact)| {
            side_of(fact, trees[1])
                .filter(|path| !trees[0].items.contains_key(path))
                .map(|path| (index, path))
        })
        .collect();
    let body_index = crate::checks::BodyIndex::new(&outcome.bodies, input.after, input.before);
    for (old_fact, old_path) in &removed {
        // The header of a block: the text of the block before its first `{` (with the generic
        // arguments of the trait and of the type), else the header of its path.
        let header_of = |block: &semilla_syntax::Item| -> Option<String> {
            match block.text.split_once('{') {
                Some((head, _)) if head.contains("impl") => Some(head.split_whitespace().collect::<String>()),
                _ => impl_header(&block.path),
            }
        };
        let key = |tree: &Workspace, path: &str| -> Option<(String, String)> {
            let item = tree.items.get(path)?;
            if item.kind == ItemKind::Impl {
                return Some((header_of(item)?, format!("{} {}", crate::identity::owner(path), item.file)));
            }
            let block = block_of(tree, item)?;
            // The module of a method: the path of the method has its module and its type.
            Some((
                format!("{}::{}", header_of(block)?, crate::identity::name(path)),
                format!("{} {}", crate::identity::owner(crate::identity::owner(path)), item.file),
            ))
        };
        let Some((header, old_module)) = key(trees[0], old_path) else { continue };
        let partners: Vec<&(usize, String)> = added
            .iter()
            .filter(|(_, path)| key(trees[1], path).is_some_and(|(other, module)| other == header && module != old_module))
            .collect();
        let rivals = removed
            .iter()
            .filter(|(_, path)| key(trees[0], path).is_some_and(|(other, _)| other == header))
            .count();
        if partners.len() != 1 || rivals != 1 {
            if partners.len() > 1 {
                let list: Vec<String> = partners.iter().map(|(_, path)| format!("`{path}`")).collect();
                outcome.report.notes.push(format!(
                    "`{old_path}` → {}: a tie of {} impl blocks with an equal header ({RULE_IMPL}); Semilla derives no move",
                    list.join(", "),
                    partners.len()
                ));
            }
            continue;
        }
        let (new_fact, new_path) = partners[0];
        let (Some(old_item), Some(new_item)) = (trees[0].items.get(old_path), trees[1].items.get(new_path)) else {
            continue;
        };
        // The methods of the two blocks: their compiled bodies are on the two sides.
        let methods: Vec<&crate::BodyComparison> = outcome
            .bodies
            .iter()
            .filter(|body| {
                body_index.item_of(body).is_some_and(|item| {
                    item == *new_path || item == *old_path || item.starts_with(&format!("{new_path}::")) || item.starts_with(&format!("{old_path}::"))
                })
            })
            .collect();
        let alone = methods
            .iter()
            .filter(|body| matches!(body.status, crate::BodyStatus::BeforeOnly | crate::BodyStatus::AfterOnly))
            .count();
        let differ = methods
            .iter()
            .filter(|body| matches!(body.status, crate::BodyStatus::Different { .. }))
            .count();
        let flat = |text: &str| text.split_whitespace().collect::<String>();
        let same_tokens = flat(&old_item.text) == flat(&new_item.text);
        if (alone > 0 || methods.is_empty()) && !same_tokens {
            continue;
        }
        let state = if methods.is_empty() {
            format!(
                "equal tokens ({RULE_STATE}): the compare finds no compiled body of the blocks, and the token texts of the two blocks are equal; no guarantee of the compiled code"
            )
        } else if alone > 0 {
            format!(
                "equal tokens ({RULE_STATE}): the compare does not pair the {alone} body(ies) of the blocks (their compiled names have the module of the block), and the token texts of the two blocks are equal; no guarantee of the compiled code"
            )
        } else if differ == 0 {
            format!("equal code ({RULE_STATE}): the compiled code of {} body(ies) is equal", methods.len())
        } else {
            format!(
                "a pair with other entries ({RULE_STATE}): the compiled code of {differ} of {} body(ies) differs; each difference is an entry of its own",
                methods.len()
            )
        };
        let check = format!("{RULE_IMPL}, an impl block with an equal header moves to another module (the only candidate); {state}");
        let mut lines: Vec<Position> = Vec::new();
        for (tree, item, old) in [(trees[0], old_item, true), (trees[1], new_item, false)] {
            for line in changed_in(&outcome.report, tree, &item.file, old, item.line_start, item.line_end) {
                lines.push(Position {
                    file: item.file.clone(),
                    old,
                    start: line,
                    end: line,
                });
            }
        }
        let (old_id, new_id) = (outcome.report.facts[*old_fact].id.clone(), outcome.report.facts[*new_fact].id.clone());
        for (index, other) in [(*new_fact, old_id.clone()), (*old_fact, new_id.clone())] {
            let fact = &mut outcome.report.facts[index];
            fact.kind = Some(EntryKind::Move);
            fact.check = format!("{check}; one move with {other}");
            fact.check_head = 0;
            fact.description = format!("moved impl block `{old_path}` → `{new_path}`: {}", fact.description);
            fact.positions = Position::normal(fact.positions.iter().cloned().chain(lines.iter().cloned()).collect());
        }
        if let Some(map) = outcome.report.ast.as_mut() {
            for entry in map.entries.iter_mut().filter(|entry| entry.entry == old_id || entry.entry == new_id) {
                entry.kind = Some(EntryKind::Move);
            }
        }
    }
}

/// The impl block of a method: the innermost impl item of the tree whose lines hold the method.
fn block_of<'w>(tree: &'w Workspace, item: &semilla_syntax::Item) -> Option<&'w semilla_syntax::Item> {
    tree.items
        .values()
        .filter(|other| {
            other.kind == ItemKind::Impl && other.file == item.file && other.line_start <= item.line_start && item.line_end <= other.line_end
        })
        .min_by_key(|other| other.line_end - other.line_start)
}
