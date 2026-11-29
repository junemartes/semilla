//! [R94.4-2] [R94.4-3] [R95.1-1] The check that a change of a body is only a new order of its
//! parts.

use std::collections::{BTreeMap, BTreeSet};

use super::{CallFacts, Item, MOST_ELEMENTS, MOST_PAIRS, Num, Reorder, Text, depends, items, parse_text, places};
use crate::elements::{self, ElementDiff, Place, RecordElements};

/// [R94.4-2] [R94.4-3] The new order of the same parts of a body pair: `None` if the two texts
/// do not have the same elements under one map of the locals and of the chains of blocks (then
/// the change is not only a new order). The pairs of elements whose order changes are checked
/// for a dependence (R94.4-3).
#[must_use]
pub fn permutation(old: (&str, &RecordElements), new: (&str, &RecordElements)) -> Option<Reorder> {
    permutation_with(old, new, [None, None], None)
}

/// [R95.1-1] [R95.2-1] [`permutation`] that reads the region, not the whole body: with the element
/// diff of design 90 (`diff`), an element that differs and has no partner of its key is a part
/// of a real edit (the residue, `Reorder::residue`), and the rest of the body keeps the map. The
/// check reads the moved parts, the parts between their two places (also a part of a real edit
/// between them), and the dependences of these parts. `facts` gives the effect summary of each
/// call of the two sides (R95.2-1). With no diff, the whole body must be a new order.
#[must_use]
pub fn permutation_with(
    old: (&str, &RecordElements),
    new: (&str, &RecordElements),
    facts: [Option<&CallFacts>; 2],
    diff: Option<&ElementDiff>,
) -> Option<Reorder> {
    // A change that is only a new order keeps the check of the whole body (design 94).
    if diff.is_some()
        && let Some(found) = permutation_with(old, new, facts, None)
    {
        return Some(found);
    }
    let (old_parsed, new_parsed) = (parse_text(old.0, old.1)?, parse_text(new.0, new.1)?);
    if old_parsed.arg_types != new_parsed.arg_types || old_parsed.ret != new_parsed.ret || old_parsed.generics != new_parsed.generics {
        return None;
    }
    let (left, right) = (items(&old_parsed, facts[0]), items(&new_parsed, facts[1]));
    if left.len() > MOST_ELEMENTS || right.len() > MOST_ELEMENTS {
        return None;
    }
    if diff.is_none() && !same_keys(&left, &right) {
        return None;
    }
    let mut pairing = Pairing::new(left, right, diff);
    pairing.pair_by_keys()?;
    pairing.map_numbers(&old_parsed, &new_parsed)?;
    let residue = pairing.residue()?;
    let mut out = Reorder::default();
    let mut flipped: BTreeSet<usize> = BTreeSet::new();
    pairing.chain_flips(&mut out, &mut flipped);
    pairing.edit_passes(&residue, &mut out, &mut flipped);
    let (left, right) = (&pairing.left, &pairing.right);
    out.pure_calls = flipped.iter().filter(|at| left[**at].pure_call).count();
    out.residue = [0, 1].map(|side| {
        let own: &[Item] = if side == 0 { left } else { right };
        let mut list: Vec<Place> = residue[side].iter().filter_map(|at| own[*at].place.clone()).collect();
        list.sort();
        list.dedup();
        list
    });
    Some(out)
}

/// True when the two lists have the same count of each key.
fn same_keys(left: &[Item], right: &[Item]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    let mut sorted = [
        left.iter().map(|item| item.key.as_str()).collect::<Vec<_>>(),
        right.iter().map(|item| item.key.as_str()).collect::<Vec<_>>(),
    ];
    sorted[0].sort_unstable();
    sorted[1].sort_unstable();
    sorted[0] == sorted[1]
}

/// Adds `x` to `y` in the map and in its inverse `back`. False when `x` or `y` has an other
/// partner.
fn bind(map: &mut BTreeMap<usize, usize>, back: &mut BTreeMap<usize, usize>, x: usize, y: usize) -> bool {
    match (map.get(&x), back.get(&y)) {
        (Some(found), _) if *found != y => false,
        (_, Some(found)) if *found != x => false,
        _ => {
            map.insert(x, y);
            back.insert(y, x);
            true
        }
    }
}

/// The type of the local `local` of `text` (a declared local or an argument).
fn typed(text: &Text, local: usize) -> Option<String> {
    text.locals
        .get(&local)
        .cloned()
        .or_else(|| local.checked_sub(1).and_then(|at| text.arg_types.get(at)).cloned())
}

/// The order of the source of the items of a list.
fn order(list: &[Item]) -> Vec<usize> {
    let mut indexes: Vec<usize> = (0..list.len()).collect();
    indexes.sort_by(|x, y| (&list[*x].order, *x).cmp(&(&list[*y].order, *y)));
    indexes
}

/// Adds `place` to the moved places of `out` one time.
fn note(out: &mut Reorder, place: Option<&Place>) {
    if let Some(place) = place
        && !out.moved.contains(place)
    {
        out.moved.push(place.clone());
    }
}

/// The items of the two sides (old 0, new 1) and the partner of each old item.
struct Pairing {
    left: Vec<Item>,
    right: Vec<Item>,
    /// True when the check has the element diff of design 90.
    with_diff: bool,
    /// [R95.1-1] The elements that differ in the map of design 90, on each side.
    differ: [BTreeSet<(Option<Place>, Option<Place>)>; 2],
    /// The partner in `right` of each item of `left`.
    partner: Vec<Option<usize>>,
    /// True for each item of `right` with a partner.
    taken: Vec<bool>,
    /// The items of `left` that pair with an item of an other place of the alignment.
    moved: BTreeSet<usize>,
}

impl Pairing {
    fn new(left: Vec<Item>, right: Vec<Item>, diff: Option<&ElementDiff>) -> Self {
        let differ = match diff {
            Some(diff) => [places(&diff.old), places(&diff.new)],
            None => [BTreeSet::new(), BTreeSet::new()],
        };
        Self {
            partner: vec![None; left.len()],
            taken: vec![false; right.len()],
            left,
            right,
            with_diff: diff.is_some(),
            differ,
            moved: BTreeSet::new(),
        }
    }

    fn differs(&self, side: usize, item: &Item) -> bool {
        self.with_diff && self.differ[side].contains(&(item.place.clone(), item.call.clone()))
    }

    /// The pairs of the alignment of the keys in the order of the source, then the pairs of
    /// the elements left by their keys. `None`: an element with no partner and no diff.
    fn pair_by_keys(&mut self) -> Option<()> {
        let (order_a, order_b) = (order(&self.left), order(&self.right));
        let keys_a: Vec<String> = order_a.iter().map(|at| self.left[*at].key.clone()).collect();
        let keys_b: Vec<String> = order_b.iter().map(|at| self.right[*at].key.clone()).collect();
        for (i, j) in elements::align(&keys_a, &keys_b, |_, _| false) {
            self.partner[order_a[i]] = Some(order_b[j]);
            self.taken[order_b[j]] = true;
        }
        let open: Vec<usize> = order_a.iter().copied().filter(|at| self.partner[*at].is_none()).collect();
        for at in open {
            // An element that differs pairs with an element of its key that differs (a moved part).
            let found = order_b.iter().copied().find(|other| {
                !self.taken[*other] && self.right[*other].key == self.left[at].key && (!self.with_diff || self.differs(1, &self.right[*other]))
            });
            match found {
                Some(found) if !self.with_diff || self.differs(0, &self.left[at]) => {
                    self.partner[at] = Some(found);
                    self.taken[found] = true;
                    self.moved.insert(at);
                }
                _ if !self.with_diff => return None,
                _ => {}
            }
        }
        Some(())
    }

    /// One map of the locals (the return local and the arguments map to themselves, with equal
    /// types) and one map of the chains. A pair that does not fit the maps loses its partners.
    /// `None`: no new order.
    fn map_numbers(&mut self, old_parsed: &Text, new_parsed: &Text) -> Option<()> {
        let args = old_parsed.args();
        let mut locals: BTreeMap<usize, usize> = (0..=args).map(|local| (local, local)).collect();
        let mut back: BTreeMap<usize, usize> = locals.clone();
        let mut chains: BTreeMap<usize, usize> = BTreeMap::new();
        let mut chains_back: BTreeMap<usize, usize> = BTreeMap::new();
        let entry = (old_parsed.blocks.first()?.0, new_parsed.blocks.first()?.0);
        if !bind(&mut chains, &mut chains_back, entry.0, entry.1) {
            return None;
        }
        // The elements with a symmetric operation come last: their operands can go in two orders.
        // Before them, the pairs that the map of design 90 keeps come first (their locals agree with
        // its map), then the pairs of the elements that differ. [R95.1-1] A pair of elements that differ whose
        // locals do not agree with the map is a part of a real edit (with a diff), else no new order.
        let mut pairs: Vec<(usize, usize)> = self.partner.iter().enumerate().filter_map(|(x, y)| Some((x, (*y)?))).collect();
        pairs.sort_by_key(|(x, y)| {
            (
                !self.left[*x].swaps.is_empty(),
                self.differs(0, &self.left[*x]) || self.differs(1, &self.right[*y]),
            )
        });
        for (x, y) in pairs {
            let (p, q) = (&self.left[x], &self.right[y]);
            let attempt = |numbers: &[Num], maps: &mut [BTreeMap<usize, usize>; 4]| -> bool {
                let [locals, back, chains, chains_back] = maps;
                bind(chains, chains_back, p.chain, q.chain)
                    && p.numbers.iter().zip(numbers).all(|(m, n)| match (m, n) {
                        (Num::Local(m), Num::Local(n)) => typed(old_parsed, *m) == typed(new_parsed, *n) && bind(locals, back, *m, *n),
                        (Num::Block(m), Num::Block(n)) => bind(chains, chains_back, *m, *n),
                        _ => false,
                    })
            };
            let mut maps = [locals.clone(), back.clone(), chains.clone(), chains_back.clone()];
            let mut fits = p.numbers.len() == q.numbers.len() && attempt(&q.numbers, &mut maps);
            if !fits && p.numbers.len() == q.numbers.len() && !q.swaps.is_empty() {
                let mut swapped = q.numbers.clone();
                for (i, j) in &q.swaps {
                    swapped.swap(*i, *j);
                }
                maps = [locals.clone(), back.clone(), chains.clone(), chains_back.clone()];
                fits = attempt(&swapped, &mut maps);
            }
            if !fits {
                if !self.with_diff {
                    return None;
                }
                self.partner[x] = None;
                self.taken[y] = false;
                self.moved.remove(&x);
                continue;
            }
            [locals, back, chains, chains_back] = maps;
        }
        Some(())
    }

    /// [R95.1-1] The residue: each element with no partner. Each one must be an element that
    /// differs in the map of design 90 (else the two alignments do not agree: no new order).
    fn residue(&self) -> Option<[Vec<usize>; 2]> {
        let residue: [Vec<usize>; 2] = [
            (0..self.left.len()).filter(|at| self.partner[*at].is_none()).collect(),
            (0..self.right.len()).filter(|at| !self.taken[*at]).collect(),
        ];
        if residue[0].iter().any(|at| !self.differs(0, &self.left[*at])) || residue[1].iter().any(|at| !self.differs(1, &self.right[*at])) {
            return None;
        }
        Some(residue)
    }

    /// [R94.4-3] The pairs whose order changes in a chain, and their dependence. Each pair of
    /// one chain is compared (the order of the source and the order of a run can differ), up to
    /// `MOST_PAIRS` pairs; above it, only the pairs of an element that the alignment moved.
    fn chain_flips(&self, out: &mut Reorder, flipped: &mut BTreeSet<usize>) {
        let (left, right, partner) = (&self.left, &self.right, &self.partner);
        let mut by_chain: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for (at, element) in left.iter().enumerate() {
            by_chain.entry(element.chain).or_default().push(at);
        }
        let all = by_chain.values().map(|list| list.len() * list.len()).sum::<usize>() <= MOST_PAIRS;
        for list in by_chain.values() {
            for (i, x) in list.iter().enumerate() {
                for y in &list[i + 1..] {
                    if !all && !self.moved.contains(x) && !self.moved.contains(y) {
                        continue;
                    }
                    let (Some(x_new), Some(y_new)) = (partner[*x], partner[*y]) else {
                        continue;
                    };
                    if (left[*x].position < left[*y].position) == (right[x_new].position < right[y_new].position) {
                        continue;
                    }
                    out.flips += 1;
                    flipped.insert(*x);
                    flipped.insert(*y);
                    note(out, left[*x].place.as_ref());
                    note(out, left[*y].place.as_ref());
                    if let Some(cause) = depends(&left[*x], &left[*y])
                        && out.dependent.len() < 4
                    {
                        out.dependent.push((left[*x].place.clone(), left[*y].place.clone(), cause));
                    }
                }
            }
        }
    }

    /// [R95.1-1] A part that passes the code of a real edit: the residue elements of a chain on
    /// the two sides (old 0, new 1) are the edit. A part with a partner that is before each edit
    /// element on the two sides, or after each one on the two sides, keeps its order to the edit;
    /// each other part can pass it (a doubt counts as a pass), and it must be independent of each
    /// edit element of the two chains. An edit that only removes code (no new residue element in
    /// the chain) or only adds code (no old one) leaves the order of the other parts to their
    /// pairs: the removal or the addition is the real edit.
    fn edit_passes(&self, residue: &[Vec<usize>; 2], out: &mut Reorder, flipped: &mut BTreeSet<usize>) {
        let (left, right, partner) = (&self.left, &self.right, &self.partner);
        let mut residue_of: [BTreeMap<usize, Vec<usize>>; 2] = [BTreeMap::new(), BTreeMap::new()];
        for (side, own) in [(0usize, left), (1usize, right)] {
            for at in &residue[side] {
                residue_of[side].entry(own[*at].chain).or_default().push(*at);
            }
        }
        // A part with a partner at the place of a residue element is a part of the edit (an element
        // of a changed statement whose key did not change): its order to the moved parts is checked
        // by its pairs.
        let edit_places: [BTreeSet<&Place>; 2] = [
            residue[0].iter().filter_map(|at| left[*at].place.as_ref()).collect(),
            residue[1].iter().filter_map(|at| right[*at].place.as_ref()).collect(),
        ];
        let mut budget = MOST_PAIRS;
        for x in 0..left.len() {
            let Some(x_new) = partner[x] else { continue };
            if left[x].place.as_ref().is_some_and(|place| edit_places[0].contains(place))
                || right[x_new].place.as_ref().is_some_and(|place| edit_places[1].contains(place))
            {
                continue;
            }
            let (Some(old_edit), Some(new_edit)) = (residue_of[0].get(&left[x].chain), residue_of[1].get(&right[x_new].chain)) else {
                continue;
            };
            let before_old = old_edit.iter().all(|r| left[x].position < left[*r].position);
            let after_old = old_edit.iter().all(|r| left[x].position > left[*r].position);
            let before_new = new_edit.iter().all(|r| right[x_new].position < right[*r].position);
            let after_new = new_edit.iter().all(|r| right[x_new].position > right[*r].position);
            if (before_old && before_new) || (after_old && after_new) {
                continue;
            }
            out.flips += 1;
            flipped.insert(x);
            note(out, left[x].place.as_ref());
            budget = budget.saturating_sub(old_edit.len() + new_edit.len());
            if budget == 0 {
                out.dependent.push((
                    left[x].place.clone(),
                    None,
                    "a part of an other edit, and the check reads no more pairs (the limit of the order check)".into(),
                ));
                break;
            }
            // The places of `dependent` are places of the old side.
            let causes: Vec<(Option<Place>, String)> = old_edit
                .iter()
                .filter_map(|r| depends(&left[x], &left[*r]).map(|cause| (left[*r].place.clone(), cause)))
                .chain(
                    new_edit
                        .iter()
                        .filter_map(|r| depends(&right[x_new], &right[*r]).map(|cause| (None, cause))),
                )
                .collect();
            for (place, cause) in causes {
                if out.dependent.len() < 4 {
                    out.dependent
                        .push((left[x].place.clone(), place, format!("{cause}, with a part of an other edit")));
                }
            }
        }
    }
}
