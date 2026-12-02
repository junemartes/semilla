//! [R132-1] [R132-3] The printed forms with a check of their own on the syntax trees: the head of
//! an item, and a run of statements that a body gets or loses. Semilla checks each form with the
//! check of a pasted form before it prints it; a form that does not hold is never printed.

use std::collections::BTreeSet;

use semilla_core::Anchor;
use semilla_syntax::rs::{SyntaxKind, SyntaxNode};

use super::Proposals;
use crate::treeforms::code::{HOLE, Tokens, Version};
use crate::treeforms::{Kind, TreeForm};

/// The most characters of the two heads together that a form prints in full: a longer pair gets
/// a hole for the equal tokens at the start and at the end.
const LONG: usize = 160;
/// The fewest equal tokens at an end of two long heads that become a hole.
const EQUAL: usize = 3;
/// [R132-7] The most characters of the two codes of a printed body form: a longer pair is a new
/// construct (an output line stays short).
const BODY: usize = 400;
/// [R132-7] The fewest tokens of a run that is equal and in the same order in the two bodies and
/// becomes a hole.
const RUN: usize = 4;
/// [R132-7] The most cells of the table of the longest common run of tokens of two bodies.
const CELLS: usize = 4_000_000;

impl Proposals<'_> {
    /// [R132-1] [R132-3] The forms of the edits of one item that a form on the syntax trees
    /// states, each one checked: the runs of statements of one side, or the head of the item.
    pub(super) fn tree_forms(&self, edits: &BTreeSet<usize>) -> Vec<String> {
        let sides: [Vec<&Anchor>; 2] = [0, 1].map(|side| {
            edits
                .iter()
                .filter_map(|index| {
                    let edit = &self.outcome.edits[*index];
                    if side == 0 { edit.before.as_ref() } else { edit.after.as_ref() }
                })
                .collect()
        });
        match (sides[0].is_empty(), sides[1].is_empty()) {
            (true, false) => self.run_forms(1, &sides[1]).into_iter().collect(),
            (false, true) => self.run_forms(0, &sides[0]).into_iter().collect(),
            (false, false) => self.head_form(&sides).or_else(|| self.body_form(&sides)).into_iter().collect(),
            (true, true) => Vec::new(),
        }
    }

    /// The statement of a checked form, or `None` when the form does not hold.
    fn checked(&self, kind: Kind, place: &str, side: usize, code: &[String]) -> Option<String> {
        let trees = self.versions.trees();
        // A `use` line is no place of a statement: its file is (R130-5).
        let is_use = trees
            .iter()
            .any(|tree| tree.items.get(place).is_some_and(|item| item.kind == semilla_syntax::ItemKind::Use));
        (!is_use).then_some(())?;
        TreeForm { kind, trees, place, code }.check().ok()?;
        let plain = !place.is_empty() && place.chars().all(|c| c.is_alphanumeric() || c == '_' || c == ':');
        let place = if plain && trees[side].items.contains_key(place) {
            format!("{}{place}", crate::astmap::facade(side))
        } else {
            format!("{place:?}")
        };
        let arguments: Vec<String> = std::iter::once(place)
            .chain(code.iter().map(|text| format!("{text:?}")))
            .chain(std::iter::once("\"\"".to_string()))
            .collect();
        Some(format!("s.{}({});", kind.method(), arguments.join(", ")))
    }

    /// [R132-6] The doc test forms of the doc edits of a fact whose doc tests change, each one
    /// checked on the doc test record of rustdoc.
    pub(super) fn doc_forms(&self, fact: usize) -> Vec<String> {
        self.outcome
            .edits
            .iter()
            .enumerate()
            .filter(|(index, _)| self.outcome.fact_of.get(*index).copied().flatten() == Some(fact))
            .filter_map(|(_, edit)| {
                let Some(semilla_syntax::doc::DocTests::Change { what, .. }) = crate::facts::doc_test_change(edit) else {
                    return None;
                };
                let item = &edit.after.as_ref().or(edit.before.as_ref())?.item;
                self.checked(Kind::DocTest(*what), item, 1, &[])
            })
            .collect()
    }

    /// [R132-3] The forms of the statements of one side: one form for each run of statements
    /// that are next to each other in one block. `None` when an edit is not a full statement.
    fn run_forms(&self, side: usize, anchors: &[&Anchor]) -> Option<String> {
        let mut statements: Vec<(String, SyntaxNode)> = anchors
            .iter()
            .map(|anchor| Some((anchor.item.clone(), self.statement_at(side, anchor)?)))
            .collect::<Option<_>>()?;
        statements.sort_by_key(|(item, node)| (item.clone(), node.text_range().start()));
        statements.dedup_by(|second, first| second.1 == first.1);
        let kind = if side == 1 { Kind::Inserted } else { Kind::Deleted };
        let forms: Vec<String> = statements
            .chunk_by(|(item, node), (next_item, next)| item == next_item && node.next_sibling().as_ref() == Some(next))
            .map(|run| {
                let code = run
                    .iter()
                    .map(|(_, node)| Tokens::of_node(node, None).display)
                    .collect::<Vec<String>>()
                    .join(" ");
                self.checked(kind, &run[0].0, side, &[code])
            })
            .collect::<Option<_>>()?;
        Some(forms.join(" "))
    }

    /// The statement of a block at an anchor: the node of the anchor when its parent is a list
    /// of statements, or the statement of an expression.
    fn statement_at(&self, side: usize, anchor: &Anchor) -> Option<SyntaxNode> {
        let node = semilla_syntax::resolve_node(self.versions.trees()[side], anchor)?;
        self.versions.code(side).at(&anchor.item, node).nodes().into_iter().find_map(|found| {
            let parent = found.parent()?;
            let statement = if parent.kind() == SyntaxKind::EXPR_STMT { parent } else { found };
            (statement.parent()?.kind() == SyntaxKind::STMT_LIST).then_some(statement)
        })
    }

    /// [R132-1] The head form of an item whose edits are each outside its body: the same path in
    /// the two trees, or two items of one file (a `use` line has its place in its path).
    fn head_form(&self, sides: &[Vec<&Anchor>; 2]) -> Option<String> {
        let trees = self.versions.trees();
        let items = [sides[0].first()?.item.clone(), sides[1].first()?.item.clone()];
        let parsed = [0, 1].map(|side| Version { tree: trees[side] }.parse(trees[side].items.get(&items[side])?));
        let [Some(old), Some(new)] = parsed else { return None };
        let outside = [(0, &old), (1, &new)].iter().all(|(side, parsed)| {
            let body = parsed.body().map(|body| body.text_range());
            sides[*side].iter().all(|anchor| {
                let node = semilla_syntax::resolve_node(trees[*side], anchor);
                anchor.item == items[*side]
                    && node.is_none_or(|node| body.is_none_or(|body| u32::try_from(node.span.0).is_ok_and(|start| !body.contains(start.into()))))
            })
        });
        let place = if items[0] == items[1] && old.item.kind != semilla_syntax::ItemKind::Use {
            items[1].clone()
        } else if old.item.file == new.item.file {
            new.item.file.clone()
        } else {
            return None;
        };
        let [old, new] = [old.head(), new.head()];
        (outside && old.units() != new.units()).then_some(())?;
        self.checked(Kind::Head, &place, 1, &Self::head_texts(&old, &new))
    }

    /// [R132-7] The body form of an item whose edits are each in the body of the item of the same
    /// path in the two trees: the two bodies, with a hole for each run of equal tokens in the same
    /// order on the two sides. `None` for a long pair.
    fn body_form(&self, sides: &[Vec<&Anchor>; 2]) -> Option<String> {
        let trees = self.versions.trees();
        let item = &sides[1].first()?.item;
        sides.iter().flatten().all(|anchor| anchor.item == *item).then_some(())?;
        let parsed = [0, 1].map(|side| Version { tree: trees[side] }.parse(trees[side].items.get(item)?));
        let [Some(old), Some(new)] = parsed else { return None };
        let [(old, _), (new, _)] = [old.body_code(true)?, new.body_code(false)?];
        let code = Self::body_texts(&old, &new)?;
        (code[0].len() + code[1].len() <= BODY).then_some(())?;
        self.checked(Kind::Body, item, 1, &code)
    }

    /// [R132-7] The two codes of a body form: each run of at least `RUN` tokens of the longest
    /// common list of tokens of the two bodies is a hole.
    fn body_texts(old: &Tokens, new: &Tokens) -> Option<[String; 2]> {
        let (rows, columns) = (old.list.len(), new.list.len());
        ((rows + 1).checked_mul(columns + 1)? <= CELLS).then_some(())?;
        let same = |row: usize, column: usize| old.list[row].0 == new.list[column].0;
        let mut table = vec![vec![0_u32; columns + 1]; rows + 1];
        (0..rows).rev().for_each(|row| Self::common_row(&mut table, row, columns, &same));
        let walk = std::iter::successors(Some((0, 0)), |&(row, column)| {
            (row < rows && column < columns).then(|| match (same(row, column), table[row + 1][column] >= table[row][column + 1]) {
                (true, _) => (row + 1, column + 1),
                (false, true) => (row + 1, column),
                (false, false) => (row, column + 1),
            })
        });
        let pairs: Vec<(usize, usize)> = walk
            .filter(|&(row, column)| row < rows && column < columns && same(row, column))
            .collect();
        let runs: Vec<&[(usize, usize)]> = pairs
            .chunk_by(|first, second| second.0 == first.0 + 1 && second.1 == first.1 + 1)
            .filter(|run| run.len() >= RUN)
            .collect();
        let holes = |side: usize, length: usize| {
            let mut marks: Vec<Option<usize>> = vec![None; length];
            runs.iter()
                .enumerate()
                .flat_map(|(at, run)| run.iter().map(move |pair| (at, pair)))
                .for_each(|(at, pair)| {
                    marks[if side == 0 { pair.0 } else { pair.1 }] = Some(at);
                });
            marks
        };
        Some([(old, holes(0, rows)), (new, holes(1, columns))].map(|(tokens, marks)| {
            let indices: Vec<usize> = (0..marks.len()).collect();
            indices
                .chunk_by(|first, second| marks[*first] == marks[*second])
                .map(|chunk| match marks[chunk[0]] {
                    Some(_) => HOLE,
                    None => tokens.part(chunk[0], chunk[chunk.len() - 1] + 1),
                })
                .collect::<Vec<&str>>()
                .join(" ")
        }))
    }

    /// One row of the table of the longest common list of tokens, from the end.
    fn common_row(table: &mut [Vec<u32>], row: usize, columns: usize, same: &impl Fn(usize, usize) -> bool) {
        (0..columns).rev().for_each(|column| {
            table[row][column] = if same(row, column) {
                table[row + 1][column + 1].saturating_add(1)
            } else {
                table[row + 1][column].max(table[row][column + 1])
            };
        });
    }

    /// [R132-2] The two heads of a form: in full, or with a hole for the equal tokens at the start
    /// and at the end of two long heads (one equal token stays next to each hole).
    fn head_texts(old: &Tokens, new: &Tokens) -> [String; 2] {
        if old.display.len() + new.display.len() <= LONG {
            return [old.display.clone(), new.display.clone()];
        }
        let shorter = old.list.len().min(new.list.len());
        let prefix = old.list.iter().zip(&new.list).take_while(|(one, two)| one.0 == two.0).count();
        let suffix = old
            .list
            .iter()
            .rev()
            .zip(new.list.iter().rev())
            .take(shorter - prefix)
            .take_while(|(one, two)| one.0 == two.0)
            .count();
        let start = if prefix > EQUAL { prefix - 1 } else { 0 };
        let cut = if suffix > EQUAL { suffix - 1 } else { 0 };
        [old, new].map(|tokens| {
            let middle = tokens.part(start, tokens.list.len() - cut);
            [(start > 0).then_some(HOLE), Some(middle), (cut > 0).then_some(HOLE)]
                .into_iter()
                .flatten()
                .collect::<Vec<&str>>()
                .join(" ")
        })
    }
}
