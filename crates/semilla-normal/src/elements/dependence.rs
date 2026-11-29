//! The dependence rule of design 45: the sources of each element that differs.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use super::{
    Bijection, Group, LOCAL_TEMPORARY, LOCAL_USER, Number, Place, Side, Source, Stripped, Unwind, Users, align, key, near, place_of, projected,
    shape, symmetric_order, unprojected, unwind_of, written,
};

/// The sources of each element that differs (design 45). A local is changed if it has no
/// partner in the map of the locals, or a partner of a different type (a parameter and the
/// return place map to themselves). The sources of a changed local (one group): its declaration
/// ranges, the changed elements that write it, and for a local that gets its type by inference
/// (a temporary, a user variable with no type annotation) also the changed elements that read
/// it (fix round 1).
/// An element gets the sources only if one exact test passes:
/// 1. the alignment paired it with an element of the same key, and each local that does not
///    agree with the map is changed on one side (its targets follow rule 7);
/// 2. it has no such pair, and its key is equal to the key of an element that differs on the
///    other side after the types of the changed locals of each are replaced (and the unwind
///    action: an unwind edge that one side has and the other side has not needs a first
///    element of the cleanup block that differs, and takes its causes);
///    2b. it has no such pair, and its key is equal to the key of an element that differs on the
///    other side after each field or downcast projection of a changed local is removed, with
///    at least one removed projection, and with equal projections where both sides have one
///    (fix round 1 of design 46: rule 3c forwards a binding that copies a place on one side
///    only); then the checks of test 1 apply;
/// 3. it has no counterpart, and it writes a changed temporary that a changed element reads,
///    or it drops a changed local, or it borrows or dereferences a changed local (an auto-ref):
///    the element exists for that local.
pub(super) fn dependence(sides: &[Side; 2], locals: &Bijection, partner: &[Option<usize>], candidates: &[(usize, usize)]) -> [Vec<Vec<Group>>; 2] {
    if sides.iter().all(|side| side.same.iter().all(|same| *same)) {
        return [vec![Vec::new(); sides[0].keys.len()], vec![Vec::new(); sides[1].keys.len()]];
    }
    let mut rule = Dependence::new(sides, locals, partner);
    rule.pair_candidates(candidates);
    rule.pair_by_shape();
    rule.pair_by_stripped();
    rule.cover_users();
    rule.finish()
}

/// The key of an element in the order of the source.
type SourceKey = (Option<(String, usize, usize)>, usize);

/// The order of the source of the element `index` of a side.
fn source_key(data: &Side, index: usize) -> SourceKey {
    (
        place_of(&data.ranges[near(data.blocks, data.ranges, index)]).map(|place| (place.file.clone(), place.start, usize::MAX - place.end)),
        index,
    )
}

/// The data of the dependence rule for one diff, and the groups that it finds.
struct Dependence<'a> {
    sides: &'a [Side<'a>; 2],
    locals: &'a Bijection,
    partner: &'a [Option<usize>],
    /// The old partner of each new element of the alignment.
    partner_new: BTreeMap<usize, usize>,
    /// The changed locals of each side.
    changed: [BTreeSet<usize>; 2],
    declarations: [Vec<(i64, Vec<Place>)>; 2],
    /// The local that each element writes.
    written: [Vec<Option<usize>>; 2],
    /// The changed elements that write each changed local, and that read it.
    users: [BTreeMap<usize, Users>; 2],
    /// The sources of each changed local that a group names.
    memo: [BTreeMap<usize, Vec<Source>>; 2],
    /// True for each element that a test paired.
    done: [Vec<bool>; 2],
    out: [Vec<Vec<Group>>; 2],
}

impl<'a> Dependence<'a> {
    fn new(sides: &'a [Side<'a>; 2], locals: &'a Bijection, partner: &'a [Option<usize>]) -> Self {
        let local_type = |side: usize, local: usize| sides[side].parsed.locals.get(&local).copied();
        let changed: [BTreeSet<usize>; 2] = [
            sides[0]
                .parsed
                .locals
                .keys()
                .copied()
                .filter(|x| locals.forward.get(x).is_none_or(|y| local_type(0, *x) != local_type(1, *y)))
                .collect(),
            sides[1]
                .parsed
                .locals
                .keys()
                .copied()
                .filter(|y| locals.back.get(y).is_none_or(|x| local_type(0, *x) != local_type(1, *y)))
                .collect(),
        ];
        let declarations = [sides[0].record.declarations(), sides[1].record.declarations()];
        let written: [Vec<Option<usize>>; 2] = [0, 1].map(|side| sides[side].parsed.elements.iter().map(|(text, _)| written(text)).collect());
        // The changed elements that write each changed local, and that read it (one pass).
        let mut users: [BTreeMap<usize, Users>; 2] = [BTreeMap::new(), BTreeMap::new()];
        for side in 0..2 {
            let data = &sides[side];
            for index in (0..data.keys.len()).filter(|index| !data.same[*index]) {
                for local in data.locals(index).filter(|local| changed[side].contains(local)) {
                    let entry = users[side].entry(local).or_default();
                    let list = if written[side][index] == Some(local) {
                        &mut entry.0
                    } else {
                        &mut entry.1
                    };
                    if list.last() != Some(&index) {
                        list.push(index);
                    }
                }
            }
        }
        Self {
            sides,
            locals,
            partner,
            partner_new: partner.iter().enumerate().filter_map(|(a, b)| Some(((*b)?, a))).collect(),
            changed,
            declarations,
            written,
            users,
            memo: [BTreeMap::new(), BTreeMap::new()],
            done: [vec![false; sides[0].keys.len()], vec![false; sides[1].keys.len()]],
            out: [vec![Vec::new(); sides[0].keys.len()], vec![Vec::new(); sides[1].keys.len()]],
        }
    }

    /// The declared type of a local.
    fn local_type(&self, side: usize, local: usize) -> Option<&'a str> {
        let sides = self.sides;
        sides[side].parsed.locals.get(&local).copied()
    }

    /// A local whose type can come from the elements that read it (fix round 1): a temporary,
    /// and a user variable with no type annotation (one declaration range at most).
    fn inferred(&self, side: usize, local: usize) -> bool {
        self.declarations[side]
            .get(local)
            .is_some_and(|(kind, places)| *kind == LOCAL_TEMPORARY || (*kind == LOCAL_USER && places.len() < 2))
    }

    /// The sources of a changed local.
    fn local_sources(&self, side: usize, local: usize) -> Vec<Source> {
        let data = &self.sides[side];
        let places = self.declarations[side].get(local).map_or_default(|(_, places)| places.clone());
        let mut found: Vec<Source> = places.into_iter().map(|place| Source::Declaration(side, place)).collect();
        if let Some((writers, readers)) = self.users[side].get(&local) {
            let readers = readers.iter().filter(|index| self.inferred(side, local) && !writers.contains(index));
            found.extend(writers.iter().chain(readers).map(|index| data.element(side, *index)));
        }
        found
    }

    /// The type of a local follows an element that writes it, or that reads it when the local
    /// gets its type by inference (a temporary, a user variable with no type annotation).
    fn follows(&self, side: usize, index: usize, local: usize) -> bool {
        self.written[side][index] == Some(local) || self.inferred(side, local)
    }

    /// The sources of a changed local, from the memo.
    fn of_local(&mut self, side: usize, local: usize) -> Vec<Source> {
        if let Some(found) = self.memo[side].get(&local) {
            return found.clone();
        }
        let found = self.local_sources(side, local);
        self.memo[side].insert(local, found.clone());
        found
    }

    /// The group of a changed local of an element.
    fn group(&mut self, side: usize, index: usize, local: usize) -> Group {
        Group {
            follows: self.follows(side, index, local),
            sources: self.of_local(side, local),
        }
    }

    /// A target of a pair fits if the first elements of the two blocks are a pair, or if one of
    /// them differs (rule 7).
    fn target_fits(&self, x: usize, y: usize) -> bool {
        match (self.sides[0].heads.get(&x), self.sides[1].heads.get(&y)) {
            (Some(hx), Some(hy)) => self.partner[*hx] == Some(*hy) || self.partner[*hx].is_none() || !self.partner_new.contains_key(hy),
            _ => false,
        }
    }

    /// The check of a counterpart pair (old `a`, new `b`, with the numbers of their keys): each
    /// local that does not agree with the map is changed on the two sides, each target fits,
    /// and an unwind edge of one side only goes to a cleanup block whose first element differs.
    /// The groups, or `None`.
    fn check(&mut self, a: usize, b: usize, old_numbers: &[Number], new_numbers: &[Number]) -> Option<Vec<Group>> {
        let sides = self.sides;
        let (old_text, new_text) = (sides[0].parsed.elements[a].0, sides[1].parsed.elements[b].0);
        let (old_unwind, new_unwind) = (unwind_of(old_text), unwind_of(new_text));
        let strip = |numbers: &[Number], unwind: Option<Unwind>| -> Vec<Number> {
            let mut list = numbers.to_vec();
            if let Some(Unwind::Block(_)) = unwind
                && let Some(at) = list.iter().rposition(|number| matches!(number, Number::Block(_)))
            {
                list.remove(at);
            }
            list
        };
        let (old_list, new_list) = (strip(old_numbers, old_unwind), strip(new_numbers, new_unwind));
        if old_list.len() != new_list.len() {
            return None;
        }
        let mut found = Vec::new();
        let mut explained = false;
        for (x, y) in old_list.iter().zip(&new_list) {
            match (x, y) {
                (Number::Local(x), Number::Local(y)) => {
                    let (old_changed, new_changed) = (self.changed[0].contains(x), self.changed[1].contains(y));
                    if self.locals.forward.get(x) == Some(y) && !old_changed && !new_changed {
                        continue;
                    }
                    // A read of a different value (a local of the map on one side) is no
                    // dependence: the locals of the two sides must both be changed, or be
                    // partners of a different type.
                    if !(old_changed && new_changed) {
                        return None;
                    }
                    explained = true;
                    found.push(self.group(0, a, *x));
                    found.push(self.group(1, b, *y));
                }
                (Number::Block(x), Number::Block(y)) => {
                    if !self.target_fits(*x, *y) {
                        return None;
                    }
                }
                _ => return None,
            }
        }
        // Each other changed local of the two elements (a type that the key shows).
        for local in sides[0].locals(a).filter(|local| self.changed[0].contains(local)).collect::<Vec<_>>() {
            explained = true;
            found.push(self.group(0, a, local));
        }
        for local in sides[1].locals(b).filter(|local| self.changed[1].contains(local)).collect::<Vec<_>>() {
            explained = true;
            found.push(self.group(1, b, local));
        }
        match (old_unwind, new_unwind) {
            (Some(Unwind::Block(x)), Some(Unwind::Block(y))) => {
                if !self.target_fits(x, y) {
                    return None;
                }
            }
            (Some(Unwind::Block(x)), Some(Unwind::Other)) => {
                let head = *sides[0].heads.get(&x)?;
                if sides[0].same[head] {
                    return None;
                }
                explained = true;
                found.push(Group {
                    follows: false,
                    sources: vec![sides[0].element(0, head)],
                });
            }
            (Some(Unwind::Other), Some(Unwind::Block(y))) => {
                let head = *sides[1].heads.get(&y)?;
                if sides[1].same[head] {
                    return None;
                }
                explained = true;
                found.push(Group {
                    follows: false,
                    sources: vec![sides[1].element(1, head)],
                });
            }
            (x, y) if x == y => {}
            _ => return None,
        }
        explained.then_some(found)
    }

    /// Adds the groups of `found` to the old element `a` and the new element `b`.
    fn add_pair(&mut self, a: usize, b: usize, found: Vec<Group>) {
        self.out[0][a].extend(found.iter().cloned());
        self.out[1][b].extend(found);
    }

    /// The elements of a side that differ and that no test paired.
    fn open(&self, side: usize) -> impl Iterator<Item = usize> + '_ {
        let data = &self.sides[side];
        (0..data.keys.len()).filter(move |index| !data.same[*index] && !self.done[side][*index])
    }

    /// Test 1: the pairs of the alignment that differ.
    fn pair_candidates(&mut self, candidates: &[(usize, usize)]) {
        let sides = self.sides;
        for &(a, b) in candidates {
            if sides[0].same[a] || sides[1].same[b] || self.partner[a] == Some(b) {
                continue;
            }
            self.done[0][a] = true;
            self.done[1][b] = true;
            if let Some(found) = self.check(a, b, &sides[0].keys[a].1, &sides[1].keys[b].1) {
                self.add_pair(a, b, found);
            }
        }
    }

    /// The elements of a side with no pair, with the key with the types of the changed locals
    /// replaced, in the order of the source.
    fn shaped(&self, side: usize) -> Vec<(usize, String)> {
        let data = &self.sides[side];
        let changed = &self.changed[side];
        let mut list: Vec<(usize, String)> = self
            .open(side)
            .map(|index| {
                let types: Vec<&str> = data
                    .locals(index)
                    .filter(|local| changed.contains(local))
                    .filter_map(|local| self.local_type(side, local))
                    .collect();
                let text = data.parsed.elements[index].0;
                let key = if types.is_empty() {
                    data.keys[index].0.clone()
                } else {
                    key(&symmetric_order(&projected(text, changed))).0
                };
                (index, shape(&key, &types))
            })
            .collect();
        list.sort_by_key(|(index, _)| source_key(data, *index));
        list
    }

    /// Test 2: the elements with no pair, by the key with the types of the changed locals
    /// replaced, in the order of the source.
    fn pair_by_shape(&mut self) {
        let sides = self.sides;
        let (old_list, new_list) = (self.shaped(0), self.shaped(1));
        let old_shapes: Vec<String> = old_list.iter().map(|(_, shape)| shape.clone()).collect();
        let new_shapes: Vec<String> = new_list.iter().map(|(_, shape)| shape.clone()).collect();
        for (i, j) in align(&old_shapes, &new_shapes, |_, _| false) {
            let (a, b) = (old_list[i].0, new_list[j].0);
            self.done[0][a] = true;
            self.done[1][b] = true;
            if let Some(found) = self.check(a, b, &sides[0].keys[a].1, &sides[1].keys[b].1) {
                self.add_pair(a, b, found);
            }
        }
    }

    /// The elements of a side with no pair yet, with the key with each field or downcast
    /// projection of a changed local removed, in the order of the source. The numbers come from
    /// the text with no fold of a copy. The type of the field that a projection reads counts as
    /// a type of its local: the bare local of the other side has this type.
    fn stripped(&self, side: usize) -> Vec<Stripped> {
        let data = &self.sides[side];
        let changed = &self.changed[side];
        let mut list: Vec<Stripped> = self
            .open(side)
            .map(|index| {
                let (text, removed) = unprojected(data.parsed.elements[index].0, changed);
                let (bare, numbers) = key(&symmetric_order(&projected(&text, changed)));
                // The symmetric order swaps only two different locals, so the k-th number of a
                // local is its k-th place in the text.
                let mut places: BTreeMap<usize, VecDeque<Option<(String, String)>>> = BTreeMap::new();
                for (local, tag) in removed {
                    places.entry(local).or_default().push_back(tag);
                }
                let mut types: Vec<&str> = Vec::new();
                let mut fields: Vec<String> = Vec::new();
                let mut tags = Vec::with_capacity(numbers.len());
                for number in &numbers {
                    let Number::Local(local) = number else {
                        tags.push(None);
                        continue;
                    };
                    let tag = places.get_mut(local).and_then(VecDeque::pop_front).flatten();
                    if changed.contains(local) {
                        types.extend(self.local_type(side, *local));
                    }
                    tags.push(tag.map(|(tag, field)| {
                        fields.push(field);
                        tag
                    }));
                }
                types.extend(fields.iter().map(String::as_str));
                (index, shape(&bare, &types), numbers, tags)
            })
            .collect();
        list.sort_by_key(|(index, ..)| source_key(data, *index));
        list
    }

    /// Test 2b (fix round 1 of design 46): the elements with no pair yet, by the key with each
    /// field or downcast projection of a changed local removed. Rule 3c of the normal form
    /// forwards a binding that copies a place (`n = (_4.0: usize)`) on one side only, so the use
    /// reads the place on that side and the binding on the other side. A pair needs a removed
    /// projection, and at each local the projections of the two sides are equal, or one side
    /// has none.
    fn pair_by_stripped(&mut self) {
        let (old_list, new_list) = (self.stripped(0), self.stripped(1));
        let old_shapes: Vec<String> = old_list.iter().map(|(_, shape, ..)| shape.clone()).collect();
        let new_shapes: Vec<String> = new_list.iter().map(|(_, shape, ..)| shape.clone()).collect();
        for (i, j) in align(&old_shapes, &new_shapes, |_, _| false) {
            let ((a, _, old_numbers, old_tags), (b, _, new_numbers, new_tags)) = (&old_list[i], &new_list[j]);
            let removed = old_tags.iter().chain(new_tags).any(Option::is_some);
            let agree = old_tags.len() == new_tags.len() && old_tags.iter().zip(new_tags).all(|(x, y)| x.is_none() || y.is_none() || x == y);
            if !removed || !agree {
                continue;
            }
            if let Some(found) = self.check(*a, *b, old_numbers, new_numbers) {
                self.done[0][*a] = true;
                self.done[1][*b] = true;
                self.add_pair(*a, *b, found);
            }
        }
    }

    /// The changed local that the element `index` exists for: a changed temporary that it
    /// writes for a changed reader, a changed local that it drops, or a changed local of an
    /// auto-ref or an auto-deref. `None`: the element exists for no changed local.
    fn exists_for(&self, side: usize, index: usize, mine: &[usize]) -> Option<usize> {
        let data = &self.sides[side];
        let changed = &self.changed[side];
        let text = data.parsed.elements[index].0;
        let temporary = self.written[side][index].filter(|local| {
            changed.contains(local)
                && self.declarations[side].get(*local).is_some_and(|(kind, _)| *kind == LOCAL_TEMPORARY)
                && (0..data.keys.len()).any(|reader| {
                    reader != index
                        && !data.same[reader]
                        && self.written[side][reader] != Some(*local)
                        && data.locals(reader).any(|other| other == *local)
                })
        });
        let dropped = text
            .starts_with("drop(")
            .then(|| mine.first().copied())
            .flatten()
            .filter(|local| changed.contains(local));
        // An auto-ref or an auto-deref (`_t = &_x`, `_t = &(*_x)`, `_t = (*_x)`) of a changed
        // local: the adjustment follows the type of the local.
        let adjusted = text
            .split_once(" = ")
            .filter(|(_, value)| value.starts_with('&') || value.starts_with("(*_"))
            .and_then(|_| mine.get(1).copied())
            .filter(|local| changed.contains(local));
        temporary.or(dropped).or(adjusted)
    }

    /// Test 3: an element with no counterpart that writes a changed temporary for a changed
    /// reader, or that drops a changed local.
    fn cover_users(&mut self) {
        let sides = self.sides;
        for side in 0..2 {
            let data = &sides[side];
            let open: Vec<usize> = self.open(side).collect();
            for index in open {
                let mine: Vec<usize> = data.locals(index).collect();
                if self.exists_for(side, index, &mine).is_none() {
                    continue;
                }
                let changed: Vec<usize> = mine.into_iter().filter(|local| self.changed[side].contains(local)).collect();
                for local in changed {
                    let group = self.group(side, index, local);
                    self.out[side][index].push(group);
                }
            }
        }
    }

    /// The groups of each element, sorted and with no duplicate.
    fn finish(mut self) -> [Vec<Vec<Group>>; 2] {
        for groups in self.out.iter_mut().flatten() {
            for group in groups.iter_mut() {
                group.sources.sort();
                group.sources.dedup();
            }
            groups.sort();
            groups.dedup();
        }
        self.out
    }
}
