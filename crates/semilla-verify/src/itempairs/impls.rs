//! [R104.3-3] The impl blocks that move to another module with an equal header.

use semilla_core::{EntryKind, Fact, Position};
use semilla_syntax::{Item, ItemKind, Workspace};

use super::{RULE_IMPL, RULE_STATE, block_of, changed_in, impl_header};
use crate::checks::BodyIndex;
use crate::{StepInput, StepOutcome};

/// [R104.3-3] An impl block that the step removes from one module and adds to another module
/// with an equal header (the type and the trait as the text names them) is a pair that Semilla
/// derives, when it is the only candidate of the two blocks: its methods keep their compiled
/// names, so the compare reads them. The two entries become one move: each changed line of the
/// two blocks (and a blank changed line next to one) is a line of the move; each other
/// difference keeps its own entry. With two candidates, the two entries stay, with a note.
pub(crate) fn impl_moves(input: &StepInput, outcome: &mut StepOutcome) {
    let moves = ImplMoves::new([input.before, input.after], outcome);
    let body_index = BodyIndex::new(&outcome.bodies, input.after, input.before);
    for (old_fact, old_path) in &moves.removed {
        let Some((new_fact, new_path)) = moves.partner(outcome, old_path) else {
            continue;
        };
        moves.join(outcome, &body_index, (*old_fact, old_path), (new_fact, &new_path));
    }
}

/// The header of a block: the text of the block before its first `{` (with the generic
/// arguments of the trait and of the type), else the header of its path.
fn header_of(block: &Item) -> Option<String> {
    match block.text.split_once('{') {
        Some((head, _)) if head.contains("impl") => Some(head.split_whitespace().collect::<String>()),
        _ => impl_header(&block.path),
    }
}

/// The key of an impl block, or of a method of an impl block, in a tree: the header of the
/// block (and the name of the method), and the module and the file.
fn key(tree: &Workspace, path: &str) -> Option<(String, String)> {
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
}

/// The removed and the added impl blocks (and their methods) of a step, with their facts.
struct ImplMoves<'a> {
    trees: [&'a Workspace; 2],
    removed: Vec<(usize, String)>,
    added: Vec<(usize, String)>,
}

impl<'a> ImplMoves<'a> {
    fn new(trees: [&'a Workspace; 2], outcome: &StepOutcome) -> Self {
        // An impl block, or a method of an impl block: the key is the header of the block (and
        // the name of the method).
        let side_of = |fact: &Fact, tree: &Workspace| {
            fact.at
                .as_ref()
                .and_then(|at| tree.items.get(&at.item))
                .filter(|item| item.kind == ItemKind::Impl || (item.kind == ItemKind::Fn && block_of(tree, item).is_some()))
                .map(|item| item.path.clone())
        };
        let side = |kind: EntryKind, at: usize| -> Vec<(usize, String)> {
            outcome
                .report
                .facts
                .iter()
                .enumerate()
                .filter(|(_, fact)| fact.kind == Some(kind) && fact.at.as_ref().is_some_and(|at| at.path.is_empty()))
                .filter_map(|(index, fact)| {
                    side_of(fact, trees[at])
                        .filter(|path| !trees[1 - at].items.contains_key(path))
                        .map(|path| (index, path))
                })
                .collect()
        };
        let removed = side(EntryKind::Delete, 0);
        let added = side(EntryKind::Add, 1);
        Self { trees, removed, added }
    }

    /// The one added block with the header of the removed block in another module, when the
    /// removed block is the only one with its header. A tie of added blocks gives a note.
    fn partner(&self, outcome: &mut StepOutcome, old_path: &str) -> Option<(usize, String)> {
        let trees = self.trees;
        let (header, old_module) = key(trees[0], old_path)?;
        let partners: Vec<&(usize, String)> = self
            .added
            .iter()
            .filter(|(_, path)| key(trees[1], path).is_some_and(|(other, module)| other == header && module != old_module))
            .collect();
        let rivals = self
            .removed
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
            return None;
        }
        Some(partners[0].clone())
    }

    /// Makes the two entries of a removed block and its added partner one move.
    fn join(&self, outcome: &mut StepOutcome, body_index: &BodyIndex, (old_fact, old_path): (usize, &str), (new_fact, new_path): (usize, &str)) {
        let trees = self.trees;
        let (Some(old_item), Some(new_item)) = (trees[0].items.get(old_path), trees[1].items.get(new_path)) else {
            return;
        };
        let Some(state) = move_state(outcome, body_index, (old_path, new_path), (old_item, new_item)) else {
            return;
        };
        let check = format!("{RULE_IMPL}, an impl block with an equal header moves to another module (the only candidate); {state}");
        let mut lines: Vec<Position> = Vec::new();
        for (tree, item, old) in [(trees[0], old_item, true), (trees[1], new_item, false)] {
            lines.extend(
                changed_in(&outcome.report, tree, &item.file, old, item.line_start, item.line_end)
                    .into_iter()
                    .map(|line| Position {
                        file: item.file.clone(),
                        old,
                        start: line,
                        end: line,
                    }),
            );
        }
        let (old_id, new_id) = (outcome.report.facts[old_fact].id.clone(), outcome.report.facts[new_fact].id.clone());
        for (index, other) in [(new_fact, old_id.clone()), (old_fact, new_id.clone())] {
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

/// The state of the move of a block: the compiled code of its methods, or equal tokens. `None`
/// if the compare does not pair a method and the token texts differ.
fn move_state(
    outcome: &StepOutcome,
    body_index: &BodyIndex,
    (old_path, new_path): (&str, &str),
    (old_item, new_item): (&Item, &Item),
) -> Option<String> {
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
        return None;
    }
    Some(if methods.is_empty() {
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
    })
}
