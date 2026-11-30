//! [R103.3-1] [R103.3-3] The check of a body pair under a map of types.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use super::folding::fold;
use super::{BodyCheck, MOST_CELLS, Miss, TypeMap, check_body, lcs, masked};
use crate::MirTable;
use crate::rewrites::{Mir, locals_in, parse_mir};

impl TypeMap {
    /// [R106.3-3] A conversion from the new value to the old value: the old code in the new
    /// names, so the check reads the table with the two sides in the other order.
    pub(super) fn check_reversed(&self, table: &MirTable) -> BodyCheck {
        let swapped = MirTable {
            texts: [table.texts[1].clone(), table.texts[0].clone()],
            ranges: [table.ranges[1].clone(), table.ranges[0].clone()],
            pairs: table.pairs.iter().map(|(a, b, same)| (*b, *a, *same)).collect(),
            locals: table.locals.iter().map(|(a, b)| (*b, *a)).collect(),
            decls: [table.decls[1].clone(), table.decls[0].clone()],
            same: [table.same[1].clone(), table.same[0].clone()],
            moved: table.moved.iter().map(|(a, b)| (*b, *a)).collect(),
        };
        let forward = TypeMap {
            reversed: false,
            ..self.clone()
        };
        let mut found = check_body(&forward, &swapped);
        found.equal.swap(0, 1);
        found.differ.swap(0, 1);
        // A line of the table names an element of the old side here: no use of a new element.
        found.lines.clear();
        found
    }
}

/// The map of the locals of the old body to the locals of the new body, and the old locals
/// whose types are not equal under the map of types.
struct LocalMap {
    forward: BTreeMap<usize, usize>,
    bad: BTreeSet<usize>,
}

impl LocalMap {
    /// The old text in the new local numbers, or `None` if a local of it has no good partner.
    fn renamed(&self, old: &str) -> Option<String> {
        let mut out = String::new();
        let mut last = 0;
        let mut ok = true;
        for (start, end, local) in locals_in(old) {
            out.push_str(&old[last..start]);
            match self.forward.get(&local) {
                Some(partner) if !self.bad.contains(&local) => {
                    let _ = write!(out, "_{partner}");
                }
                _ => ok = false,
            }
            last = end;
        }
        out.push_str(&old[last..]);
        ok.then_some(out)
    }
}

/// The state of the check of a body pair in the forward direction.
pub(super) struct BodyPair<'a> {
    map: &'a TypeMap,
    table: &'a MirTable,
    mirs: [Mir; 2],
    /// The folded elements of each side, and the element indices of each folded element.
    sides: [(Vec<String>, Vec<Vec<usize>>); 2],
    /// The new folded elements in the old names, or the cause of a miss.
    back: Vec<Result<String, Miss>>,
    result: BodyCheck,
}

impl<'a> BodyPair<'a> {
    /// The check of a body pair: the parts, then the result.
    pub(super) fn check(map: &'a TypeMap, table: &'a MirTable) -> BodyCheck {
        let mirs = [parse_mir(&table.texts[0]), parse_mir(&table.texts[1])];
        let result = BodyCheck {
            mentions: table.texts[1].contains(&map.new_path),
            ..BodyCheck::default()
        };
        if !result.mentions {
            return result;
        }
        let refs = map.chains.iter().any(|chain| chain.borrow);
        let sides = [fold(&mirs[0], refs), fold(&mirs[1], refs)];
        let back: Vec<Result<String, Miss>> = sides[1].0.iter().map(|text| map.back(text)).collect();
        let mut pair = BodyPair {
            map,
            table,
            mirs,
            sides,
            back,
            result,
        };
        let candidates = pair.candidates();
        let locals = pair.locals(&candidates);
        let equal_folded = pair.compare(&candidates, &locals);
        pair.classify(&equal_folded);
        pair.signature();
        pair.result
    }

    /// The folded element of each element index of a side.
    fn folded_at(&self, side: usize) -> BTreeMap<usize, usize> {
        self.sides[side]
            .1
            .iter()
            .enumerate()
            .flat_map(|(folded, from)| from.iter().map(move |index| (*index, folded)))
            .collect()
    }

    /// The candidate pairs: the longest common subsequence of the texts with no local numbers
    /// (the new text in the old names), in the order of the text; for a large body, the pairs of
    /// the alignment after the fold.
    fn candidates(&self) -> Vec<(usize, usize)> {
        let at = [self.folded_at(0), self.folded_at(1)];
        let keys: [Vec<String>; 2] = [
            self.sides[0].0.iter().map(|text| masked(text)).collect(),
            self.back
                .iter()
                .enumerate()
                .map(|(index, found)| found.as_ref().map_or_else(|_| format!("\u{0}{index}"), |text| masked(text)))
                .collect(),
        ];
        if keys[0].len().saturating_mul(keys[1].len()) <= MOST_CELLS {
            lcs(&keys[0], &keys[1])
        } else {
            let mut list: Vec<(usize, usize)> = Vec::new();
            for (old, new, _) in &self.table.pairs {
                if let (Some(a), Some(b)) = (at[0].get(old), at[1].get(new))
                    && !list.contains(&(*a, *b))
                {
                    list.push((*a, *b));
                }
            }
            list
        }
    }

    /// The map of the locals: the arguments and the result, the map of the table, then each pair
    /// whose texts are equal with no local numbers. The types of the mapped locals: equal under
    /// the map.
    fn locals(&self, candidates: &[(usize, usize)]) -> LocalMap {
        let mirs = &self.mirs;
        let mut forward: BTreeMap<usize, usize> = (0..=mirs[0].args.min(mirs[1].args)).map(|local| (local, local)).collect();
        let mut reverse: BTreeMap<usize, usize> = forward.iter().map(|(a, b)| (*b, *a)).collect();
        for (a, b) in &self.table.locals {
            if !forward.contains_key(a) && !reverse.contains_key(b) {
                forward.insert(*a, *b);
                reverse.insert(*b, *a);
            }
        }
        for (a, b) in candidates {
            let Ok(new) = &self.back[*b] else { continue };
            let old = &self.sides[0].0[*a];
            if masked(old) != masked(new) {
                continue;
            }
            let (xs, ys) = (locals_in(old), locals_in(new));
            let mut trial = Vec::new();
            let fits = xs.iter().zip(&ys).all(|((_, _, x), (_, _, y))| match (forward.get(x), reverse.get(y)) {
                (Some(known), _) => known == y,
                (None, Some(_)) => false,
                (None, None) => {
                    if !trial.iter().any(|(p, q): &(usize, usize)| p == x || q == y) {
                        trial.push((*x, *y));
                    }
                    trial.iter().all(|(p, q)| (p == x) == (q == y))
                }
            });
            if fits {
                for (x, y) in trial {
                    forward.insert(x, y);
                    reverse.insert(y, x);
                }
            }
        }
        let bad: BTreeSet<usize> = forward
            .iter()
            .filter(|(a, b)| match (mirs[0].locals.get(a), mirs[1].locals.get(b)) {
                (Some(old), Some(new)) => *old != self.map.types_back(new),
                _ => false,
            })
            .map(|(a, _)| *a)
            .collect();
        LocalMap { forward, bad }
    }

    /// The folded elements of each side that are equal under the map of the locals. A new
    /// element that misses a line of the table records that line.
    fn compare(&mut self, candidates: &[(usize, usize)], locals: &LocalMap) -> [BTreeSet<usize>; 2] {
        let mut equal_folded: [BTreeSet<usize>; 2] = Default::default();
        for (a, b) in candidates {
            let old = &self.sides[0].0[*a];
            match &self.back[*b] {
                Ok(new) => {
                    if locals.renamed(old).as_deref() == Some(new.as_str()) {
                        equal_folded[0].insert(*a);
                        equal_folded[1].insert(*b);
                    }
                }
                Err(Miss::Line(line)) => {
                    for index in &self.sides[1].1[*b] {
                        self.result.lines.insert(*index, *line);
                    }
                }
                Err(Miss::Other) => {}
            }
        }
        equal_folded
    }

    /// The equal and the different element indices of each side, and the line of the table of
    /// each new element that uses one and has no partner.
    fn classify(&mut self, equal_folded: &[BTreeSet<usize>; 2]) {
        for side in 0..2 {
            for (folded, from) in self.sides[side].1.iter().enumerate() {
                let target = if equal_folded[side].contains(&folded) {
                    &mut self.result.equal[side]
                } else {
                    &mut self.result.differ[side]
                };
                target.extend(from.iter().copied());
            }
        }
        for (folded, found) in self.back.iter().enumerate() {
            if let Err(Miss::Line(line)) = found
                && !equal_folded[1].contains(&folded)
            {
                for index in &self.sides[1].1[folded] {
                    self.result.lines.entry(*index).or_insert(*line);
                }
            }
        }
    }

    /// [R103.3-3] The signature: the arguments and the result.
    fn signature(&mut self) {
        let sig = |mir: &Mir| -> Vec<String> { (0..=mir.args).map(|local| mir.locals.get(&local).cloned().unwrap_or_default()).collect() };
        let (old_sig, new_sig) = (sig(&self.mirs[0]), sig(&self.mirs[1]));
        self.result.signature_changes = old_sig != new_sig;
        self.result.signature = old_sig.len() == new_sig.len() && old_sig.iter().zip(&new_sig).all(|(old, new)| *old == self.map.types_back(new));
    }
}
