//! The pairs of the changed elements of a diff by the regions between the anchors (design 100).

use std::collections::{BTreeMap, BTreeSet};

use super::{Number, Pairs, Rest, callee_text, written};

/// The data of the region steps: the rest of the diff, the new locals that the map of the
/// locals reaches, the open elements of each region of each side, and the region of each open
/// element.
struct Anchored<'r, 'a> {
    rest: &'r Rest<'a>,
    back: BTreeSet<usize>,
    regions: Vec<[Vec<usize>; 2]>,
    region_of: [BTreeMap<usize, usize>; 2],
}

/// The pairs that the steps found: the taken elements of each side, the pairs, and the pairs
/// whose two elements are in two different regions.
#[derive(Default)]
struct Found {
    taken: [BTreeSet<usize>; 2],
    out: Pairs,
    moved: Pairs,
}

impl Found {
    fn take(&mut self, a: usize, b: usize) {
        self.taken[0].insert(a);
        self.taken[1].insert(b);
        self.out.push((a, b));
    }
}

/// [R90.1-1] The pairs of the elements that differ (design 90, changed by design 100).
///
/// The equal pairs of the alignment are the anchors. They are in the order of the source on
/// the two sides (the alignment is a common subsequence), so they cut the two element lists
/// into regions. An element with no partner after the three steps is new or removed code:
///
/// 1. [R100.1-1] two elements with an equal text (the key with the locals of the map; a local
///    with no partner is `?`) pair, in the order of the source, anywhere in the body pair, also
///    across regions. A text with a local that has no partner pairs only when it is the only one
///    of its text on each side. Then two elements with an equal key (the text with no numbers)
///    pair when each is the only open element of its key on its side. A pair of two regions is
///    "moved": the second list of the output.
/// 2. [R100.1-2] in each region, two elements that name the same definitions (an equal list of
///    symbols that is not empty), then two elements of one kind with the same callee (the text
///    in the braces of the operand: a callee of the standard library has no symbol), then two
///    elements of one kind that write the same place by the map of the locals;
/// 3. [R100.1-3] in each region, the elements that are left pair by their order with an element
///    of their own kind (`element_kind`, R98.1-3). [R100.2-1] Two calls of two callees pair only
///    when each is the only call that is left in the region on its side (the anchors on the two
///    sides of the call pair) and the values of the two calls have one type.
///
/// [R100.3-1] An element that the check of a transformation explains is in no step: it leaves
/// the region first. The cost is at most the product of the sizes of each region and the count
/// of the elements: no search.
pub(super) fn region_pairs(rest: &Rest) -> (Pairs, Pairs) {
    let regions = Anchored::of(rest);
    let mut found = Found::default();
    regions.equal_texts(&mut found);
    regions.equal_keys(&mut found);
    for region in &regions.regions {
        regions.region_steps(region, &mut found);
    }
    let Found { mut out, mut moved, .. } = found;
    out.sort_unstable();
    moved.sort_unstable();
    (out, moved)
}

impl<'r, 'a> Anchored<'r, 'a> {
    /// The anchors in the order of the source (the place in each order list), and the open
    /// elements of each region of each side, in the order of the source.
    fn of(rest: &'r Rest<'a>) -> Self {
        let Rest {
            order,
            partner,
            same,
            locals,
            explained,
            ..
        } = *rest;
        let back: BTreeSet<usize> = locals.values().copied().collect();
        let new_place: BTreeMap<usize, usize> = order[1].iter().enumerate().map(|(place, index)| (*index, place)).collect();
        let mut anchors: Vec<(usize, usize)> = Vec::new();
        for (place, index) in order[0].iter().enumerate() {
            let Some(found) = partner[*index].filter(|_| same[0][*index]).and_then(|b| new_place.get(&b)) else {
                continue;
            };
            if anchors.last().is_none_or(|(_, last)| found > last) {
                anchors.push((place, *found));
            }
        }
        let mut regions: Vec<[Vec<usize>; 2]> = Vec::with_capacity(anchors.len() + 1);
        let mut region_of: [BTreeMap<usize, usize>; 2] = [BTreeMap::new(), BTreeMap::new()];
        let mut start = (0, 0);
        for end in anchors.iter().copied().chain(std::iter::once((order[0].len(), order[1].len()))) {
            let at = regions.len();
            let mut region: [Vec<usize>; 2] = [Vec::new(), Vec::new()];
            for (side, (from, to)) in [(0usize, (start.0, end.0)), (1usize, (start.1, end.1))] {
                for index in order[side][from..to]
                    .iter()
                    .copied()
                    .filter(|index| !same[side][*index] && !explained[side].contains(index))
                {
                    region[side].push(index);
                    region_of[side].insert(index, at);
                }
            }
            regions.push(region);
            start = (end.0 + 1, end.1 + 1);
        }
        Self {
            rest,
            back,
            regions,
            region_of,
        }
    }

    /// The text of an element with the numbers of its locals by the map of the locals, and true
    /// when the map has no partner for a local.
    fn concrete(&self, side: usize, index: usize) -> Option<(String, bool)> {
        let (key, numbers) = self.rest.keys[side].get(index)?;
        let mut unknown = false;
        let numbers: Vec<String> = numbers
            .iter()
            .map(|number| match number {
                Number::Local(local) => {
                    let found = if side == 0 {
                        self.rest.locals.get(local).copied()
                    } else {
                        self.back.contains(local).then_some(*local)
                    };
                    found.map_or_else(
                        || {
                            unknown = true;
                            "?".to_string()
                        },
                        |found| found.to_string(),
                    )
                }
                Number::Block(_) => "b".to_string(),
            })
            .collect();
        Some((format!("{key}|{}", numbers.join(",")), unknown))
    }

    /// The open elements of a side in the order of the source.
    fn open(&self, side: usize) -> Vec<usize> {
        self.rest.order[side]
            .iter()
            .copied()
            .filter(|index| self.region_of[side].contains_key(index))
            .collect()
    }

    /// Takes a pair, and keeps it as moved when its two elements are in two regions.
    fn take_across(&self, found: &mut Found, a: usize, b: usize) {
        found.take(a, b);
        if self.region_of[0].get(&a) != self.region_of[1].get(&b) {
            found.moved.push((a, b));
        }
    }

    /// Step 1: the equal texts of the whole body pair.
    fn equal_texts(&self, found: &mut Found) {
        let mut texts_of: [BTreeMap<String, Vec<(usize, bool)>>; 2] = [BTreeMap::new(), BTreeMap::new()];
        for (side, texts) in texts_of.iter_mut().enumerate() {
            for index in self.open(side) {
                if let Some((text, unknown)) = self.concrete(side, index) {
                    texts.entry(text).or_default().push((index, unknown));
                }
            }
        }
        for (text, olds) in &texts_of[0] {
            let Some(news) = texts_of[1].get(text) else { continue };
            let unique = olds.len() == 1 && news.len() == 1;
            for ((a, unknown), (b, _)) in olds.iter().zip(news) {
                if *unknown && !unique {
                    break;
                }
                self.take_across(found, *a, *b);
            }
        }
    }

    /// The second part of step 1: an equal key (the text with no numbers) that is the only one
    /// of its key on each side among the open elements. The map of the locals can bind a local
    /// to a wrong partner when two parts swap (`&mut (*_1)` of the first call pairs with the one
    /// of the second call by its place), so the numbers can differ.
    fn equal_keys(&self, found: &mut Found) {
        let mut keys_of: [BTreeMap<&str, Vec<usize>>; 2] = [BTreeMap::new(), BTreeMap::new()];
        for (side, keys) in keys_of.iter_mut().enumerate() {
            for index in self.open(side).into_iter().filter(|index| !found.taken[side].contains(index)) {
                if let Some((key, _)) = self.rest.keys[side].get(index) {
                    keys.entry(key.as_str()).or_default().push(index);
                }
            }
        }
        for (key, olds) in &keys_of[0] {
            let (Some(news), [a]) = (keys_of[1].get(key), olds.as_slice()) else {
                continue;
            };
            let [b] = news.as_slice() else { continue };
            self.take_across(found, *a, *b);
        }
    }

    fn kind(&self, side: usize, index: usize) -> u8 {
        self.rest.kinds[side].get(index).copied().unwrap_or(0)
    }

    fn callee(&self, side: usize, index: usize) -> Option<&'a str> {
        (self.kind(side, index) == 8)
            .then(|| callee_text(self.rest.texts[side].get(index).copied().unwrap_or("")))
            .flatten()
    }

    fn writes(&self, side: usize, index: usize) -> Option<usize> {
        written(self.rest.texts[side].get(index).copied().unwrap_or(""))
    }

    /// Steps 2 and 3 in one region.
    fn region_steps(&self, region: &[Vec<usize>; 2], found: &mut Found) {
        let Rest { symbols, locals, types, .. } = *self.rest;
        // Step 2: the same definitions, the same callee, the same written place.
        pair_by(region, found, |a, b| {
            symbols[0].get(a).is_some_and(|list| !list.is_empty() && symbols[1].get(b) == Some(list))
        });
        pair_by(region, found, |a, b| {
            self.kind(0, a) == self.kind(1, b) && self.callee(0, a).is_some() && self.callee(0, a) == self.callee(1, b)
        });
        pair_by(region, found, |a, b| {
            self.kind(0, a) == self.kind(1, b) && self.writes(0, a).is_some_and(|x| locals.get(&x).copied() == self.writes(1, b))
        });
        // Step 3: the rest by order, with an element of its own kind.
        let (olds, news) = (left(region, 0, &found.taken), left(region, 1, &found.taken));
        let calls = |side: usize, list: &[usize]| -> Vec<usize> { list.iter().copied().filter(|index| self.kind(side, *index) == 8).collect() };
        // The value of the two calls has one type (the written locals), so the new call takes the
        // place of the old call.
        let one_call = match (calls(0, &olds).as_slice(), calls(1, &news).as_slice()) {
            ([a], [b]) => match (self.writes(0, *a), self.writes(1, *b)) {
                (Some(x), Some(y)) => types[0].get(&x).is_some() && types[0].get(&x) == types[1].get(&y),
                (None, None) => true,
                _ => false,
            },
            _ => false,
        };
        let mut by_kind: BTreeMap<u8, [Vec<usize>; 2]> = BTreeMap::new();
        for a in olds {
            by_kind.entry(self.kind(0, a)).or_default()[0].push(a);
        }
        for b in news {
            by_kind.entry(self.kind(1, b)).or_default()[1].push(b);
        }
        for (kind, [olds, news]) in by_kind {
            // [R100.2-1] Two calls of two callees: a changed call only in the same place.
            if kind == 8 && !one_call {
                continue;
            }
            found.out.extend(olds.into_iter().zip(news));
        }
    }
}

/// The elements of a region of a side that no step took.
fn left(region: &[Vec<usize>; 2], side: usize, taken: &[BTreeSet<usize>; 2]) -> Vec<usize> {
    region[side].iter().copied().filter(|index| !taken[side].contains(index)).collect()
}

/// Pairs each open old element of a region with the first open new element that passes the test.
fn pair_by(region: &[Vec<usize>; 2], found: &mut Found, test: impl Fn(usize, usize) -> bool) {
    let news = left(region, 1, &found.taken);
    for a in left(region, 0, &found.taken) {
        if let Some(b) = news.iter().copied().find(|b| !found.taken[1].contains(b) && test(a, *b)) {
            found.take(a, b);
        }
    }
}
