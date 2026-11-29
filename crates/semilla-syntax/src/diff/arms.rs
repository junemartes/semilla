//! The arms of a `match` pair: the pairs out of order, the places and the attributes of the
//! arms, and the arms with no pair.

use std::collections::BTreeSet;

use semilla_core::matcher::Key;

use super::{ArmEdit, ArmParts, Context, EditKind, arm_own_tokens, arms, source_between};
use crate::load::Item;
use crate::tree::{Node, Pos};

/// The arms of one side of a `match`, with the place and the attributes of each arm.
pub(super) struct ArmSide<'n> {
    pub(super) scrutinee: Option<&'n Node>,
    pub(super) arms: Vec<ArmParts<'n>>,
    places: Vec<(Pos, Pos)>,
    attributes: Vec<Option<String>>,
}

impl<'n> ArmSide<'n> {
    pub(super) fn new(node: &'n Node, source: &Item) -> ArmSide<'n> {
        let (scrutinee, arms) = arms(node);
        let places = arm_places(&arms, scrutinee);
        let attributes = arm_attribute_texts(node, &arms, source);
        ArmSide {
            scrutinee,
            arms,
            places,
            attributes,
        }
    }
}

/// A path with one more role.
pub(super) fn child_path(path: &[String], role: &str) -> Vec<String> {
    let mut path = path.to_vec();
    path.push(role.to_string());
    path
}

/// The last rung (the source order): an old arm and a new arm with no pair, each one
/// alone in one gap between two pairs in order, are at one place (a new pattern and a new
/// body, a binding with a new name). They pair, as the statements of a gap of batch 8b.
pub(super) fn pair_gaps(
    lens: (usize, usize),
    partner: &mut [Option<usize>],
    taken: &mut [bool],
    in_order: &mut BTreeSet<usize>,
    pairs: &mut Vec<(usize, usize, Key)>,
) {
    let anchors: Vec<(usize, usize)> = in_order.iter().map(|&i| (i, partner[i].unwrap_or(0))).collect();
    let mut start = (0usize, 0usize);
    for (end_i, end_j) in anchors.iter().copied().chain(std::iter::once(lens)) {
        let olds: Vec<usize> = (start.0..end_i).filter(|&i| partner[i].is_none()).collect();
        let news: Vec<usize> = (start.1..end_j).filter(|&j| !taken[j]).collect();
        if let ([i], [j]) = (olds.as_slice(), news.as_slice()) {
            partner[*i] = Some(*j);
            taken[*j] = true;
            in_order.insert(*i);
            pairs.push((*i, *j, Key::Order));
        }
        start = (end_i + 1, end_j + 1);
    }
}

/// The place of each arm: from the line after the end of the arm before it (or of the
/// scrutinee) to the end of its last part, so that its attributes and the comments above
/// it are in its place.
fn arm_places(list: &[ArmParts<'_>], scrutinee: Option<&Node>) -> Vec<(Pos, Pos)> {
    let mut out = Vec::new();
    let mut previous = scrutinee.map(|node| node.end);
    for arm in list {
        let start = arm.iter().map(|(_, node)| node.start).min().unwrap_or((0, 0));
        let end = arm.iter().map(|(_, node)| node.end).max().unwrap_or((0, 0));
        let from = match previous {
            Some(previous) if previous.0 > 0 && previous.0 < start.0 => (previous.0 + 1, 0),
            _ => start,
        };
        out.push((from, end));
        previous = Some(end);
    }
    out
}

/// The attributes of each arm (its own tokens before its first part), in the source form.
fn arm_attribute_texts(node: &Node, list: &[ArmParts<'_>], source: &Item) -> Vec<Option<String>> {
    let own = arm_own_tokens(node, list).unwrap_or_default();
    list.iter()
        .enumerate()
        .map(|(at, arm)| {
            own.get(at).filter(|own| own.starts_with('#'))?;
            let start = arm.iter().map(|(_, node)| node.start).min()?;
            let from = if at == 0 {
                node.children.iter().find(|child| child.role == "scrutinee").map(|child| child.end)?
            } else {
                list[at - 1].iter().map(|(_, node)| node.end).max()?
            };
            let text = source_between(source, from, start)?;
            let text = text.trim_start_matches(|c: char| c == ',' || c == '{' || c.is_whitespace());
            text.starts_with('#').then(|| crate::tree::one_line(text.trim_end()))
        })
        .collect()
}

/// The point of the other side where an arm with no pair comes in or goes out: the end of
/// the partner of the nearest arm before it in order, else the end of the scrutinee.
fn insertion_point(index: usize, partners: &[Option<usize>], other_places: &[(Pos, Pos)], other_scrutinee: Option<&Node>) -> Vec<(Pos, Pos)> {
    let end = (0..index)
        .rev()
        .find_map(|at| partners[at])
        .and_then(|at| other_places.get(at).map(|place| place.1))
        .or(other_scrutinee.map(|node| node.end));
    end.filter(|end| end.0 > 0).map_or_default(|end| vec![(end, end)])
}

impl Context<'_> {
    /// The edits of the arm pairs: a pair whose arms have different parts is one changed arm,
    /// a pair out of the order of the other pairs is a moved arm, and the parts of each pair
    /// compare as children.
    pub(super) fn arm_pair_edits(
        &mut self,
        (old, new): (&ArmSide<'_>, &ArmSide<'_>),
        pairs: &[(usize, usize, Key)],
        in_order: &BTreeSet<usize>,
        before_path: &[String],
        after_path: &[String],
    ) {
        for &(i, j, key) in pairs {
            let parts = |arm: &Vec<(&str, &Node)>| arm.iter().map(|(part, _)| part.to_string()).collect::<Vec<_>>();
            if parts(&old.arms[i]) != parts(&new.arms[j]) {
                self.arm_edit(ArmEdit {
                    kind: EditKind::Replaced,
                    old: Some(&old.arms[i]),
                    new: Some(&new.arms[j]),
                    before_path,
                    after_path,
                    note: None,
                    places: [vec![old.places[i]], vec![new.places[j]]],
                    passed: [Vec::new(), Vec::new()],
                });
                self.arm_attributes(old.attributes.get(i), new.attributes.get(j));
                continue;
            }
            if !in_order.contains(&i) {
                // The arms that the move passes over (the pairs whose order to this pair
                // changes) are places of the move, as for a moved statement (design 41.7).
                let crossed: Vec<(usize, usize)> = pairs
                    .iter()
                    .filter(|(a, b, _)| *a != i && (*a < i) != (*b < j))
                    .map(|(a, b, _)| (*a, *b))
                    .collect();
                let passed: [Vec<(Pos, Pos)>; 2] = [
                    crossed.iter().map(|(a, _)| old.places[*a]).collect(),
                    crossed.iter().map(|(_, b)| new.places[*b]).collect(),
                ];
                // R72.1-3: a moved arm of a pair by similarity says so.
                self.arm_edit(ArmEdit {
                    kind: EditKind::Moved,
                    old: Some(&old.arms[i]),
                    new: Some(&new.arms[j]),
                    before_path,
                    after_path,
                    note: key.weak().then(|| key.words()),
                    places: [vec![old.places[i]], vec![new.places[j]]],
                    passed,
                });
                self.arm_attributes(old.attributes.get(i), new.attributes.get(j));
            }
            for ((_, a), (_, b)) in old.arms[i].iter().zip(&new.arms[j]) {
                self.child(a, b, &child_path(before_path, &a.role), &child_path(after_path, &b.role));
            }
        }
    }

    /// The edits of the arms with no pair: a removed arm and an added arm.
    pub(super) fn unpaired_arm_edits(
        &mut self,
        (old, new): (&ArmSide<'_>, &ArmSide<'_>),
        (partner, taken): (&[Option<usize>], &[bool]),
        before_path: &[String],
        after_path: &[String],
    ) {
        let mut back: Vec<Option<usize>> = vec![None; new.arms.len()];
        for (i, j) in partner.iter().enumerate() {
            if let Some(j) = j {
                back[*j] = Some(i);
            }
        }
        for (i, arm) in old.arms.iter().enumerate().filter(|(i, _)| partner[*i].is_none()) {
            let region = [vec![old.places[i]], insertion_point(i, partner, &new.places, new.scrutinee)];
            self.arm_edit(ArmEdit {
                kind: EditKind::Deleted,
                old: Some(arm),
                new: None,
                before_path,
                after_path,
                note: None,
                places: region,
                passed: [Vec::new(), Vec::new()],
            });
            self.arm_attributes(old.attributes.get(i), None);
        }
        for (j, arm) in new.arms.iter().enumerate().filter(|(j, _)| !taken[*j]) {
            let region = [insertion_point(j, &back, &old.places, old.scrutinee), vec![new.places[j]]];
            self.arm_edit(ArmEdit {
                kind: EditKind::Inserted,
                old: None,
                new: Some(arm),
                before_path,
                after_path,
                note: None,
                places: region,
                passed: [Vec::new(), Vec::new()],
            });
            self.arm_attributes(None, new.attributes.get(j));
        }
    }
}
