//! The fold of the elements of a body before the check of a body (R103.3-1, R103.3-3, R106.3-2).

use std::collections::{BTreeMap, BTreeSet};

use super::{Proj, bare, parse_agg, parse_place};
use crate::rewrites::{Mir, locals_in};

/// The elements of a text after the fold of each aggregate into its one use in the next
/// element of its block, with the original elements of each one.
pub(super) fn fold(mir: &Mir, refs: bool) -> (Vec<String>, Vec<Vec<usize>>) {
    let mut folding = Folding::new(mir);
    if refs {
        folding.reborrows();
        folding.reference_fields();
    }
    let uses = use_counts(mir.elements.iter().map(|(text, _)| text));
    folding.aggregates_into_uses(&uses);
    folding.aggregates_at_drops(&uses);
    folding.finish()
}

/// The count of the uses of each local in the texts.
fn use_counts<'t>(texts: impl Iterator<Item = &'t String>) -> BTreeMap<usize, usize> {
    let mut uses: BTreeMap<usize, usize> = BTreeMap::new();
    for (_, _, local) in texts.flat_map(|text| locals_in(text)) {
        *uses.entry(local).or_default() += 1;
    }
    uses
}

/// True if the text of an assignment is an aggregate value with nothing after it.
fn is_aggregate(value: &str) -> bool {
    (value.starts_with("adt ") || value.starts_with("tuple(")) && parse_agg(value).is_some_and(|(_, len)| len == value.len())
}

/// True if the body text has a borrow of the local.
fn borrowed(body_text: &str, local: usize) -> bool {
    ["&shared ", "&mut ", "&raw const ", "&raw mut ", "&fake shallow "].iter().any(|prefix| {
        locals_in(body_text)
            .iter()
            .any(|(start, _, number)| *number == local && body_text[..*start].ends_with(prefix))
    })
}

/// The texts of the elements of one body during the fold, with the original elements of each
/// one. A folded element has no text.
struct Folding<'a> {
    mir: &'a Mir,
    texts: Vec<Option<String>>,
    origin: Vec<Vec<usize>>,
}

impl<'a> Folding<'a> {
    fn new(mir: &'a Mir) -> Self {
        let texts: Vec<Option<String>> = mir.elements.iter().map(|(text, _)| Some(text.clone())).collect();
        let origin: Vec<Vec<usize>> = (0..texts.len()).map(|index| vec![index]).collect();
        Self { mir, texts, origin }
    }

    /// The texts that stay, with the original elements of each one.
    fn finish(self) -> (Vec<String>, Vec<Vec<usize>>) {
        let mut out = Vec::new();
        let mut out_origin = Vec::new();
        for (text, from) in self.texts.into_iter().zip(self.origin) {
            if let Some(text) = text {
                out.push(text);
                out_origin.push(from);
            }
        }
        (out, out_origin)
    }

    /// Folds each aggregate into its one use in the next element of its block.
    fn aggregates_into_uses(&mut self, uses: &BTreeMap<usize, usize>) {
        let mir = self.mir;
        for pair in mir.blocks.values().flat_map(|block| block.windows(2)) {
            self.fold_into_use(pair[0], pair[1], uses);
        }
    }

    /// Folds the aggregate of the element `first` into its use in the element `second` if the
    /// use is a whole operand.
    fn fold_into_use(&mut self, first: usize, second: usize, uses: &BTreeMap<usize, usize>) {
        let texts = &self.texts;
        let Some(text) = texts[first].clone() else { return };
        let Some((place, len)) = parse_place(&text) else { return };
        if !place.projs.is_empty() || place.root <= self.mir.args || uses.get(&place.root) != Some(&2) {
            return;
        }
        let Some(value) = text[len..].strip_prefix(" = ") else { return };
        if !(value.starts_with("adt ") || value.starts_with("tuple(")) || parse_agg(value).is_none_or(|(_, len)| len != value.len()) {
            return;
        }
        let Some(target) = texts[second].clone() else { return };
        let found = locals_in(&target).into_iter().find(|(_, _, number)| *number == place.root);
        let Some((start, end, _)) = found else { return };
        // The use is a whole operand: no projection, no borrow.
        let before = &target[..start];
        let after = &target[end..];
        let operand_before = before.ends_with("= ")
            || before.ends_with("move ")
            || before.ends_with("copy ")
            || before.ends_with(": ")
            || before.ends_with(", ")
            || (before.ends_with('(') && !before.ends_with("(*"));
        let operand_after =
            after.is_empty() || after.starts_with(')') || after.starts_with(',') || after.starts_with('}') || after.starts_with(" -> ");
        if !operand_before || !operand_after || before.ends_with('&') {
            return;
        }
        let start = if before.ends_with("move ") {
            start - "move ".len()
        } else if before.ends_with("copy ") {
            start - "copy ".len()
        } else {
            start
        };
        self.texts[second] = Some(format!("{}{value}{after}", &target[..start]));
        let moved = std::mem::take(&mut self.origin[first]);
        self.origin[second].extend(moved);
        self.texts[first] = None;
    }

    /// An aggregate that the block makes just before the drop of a place, and that the first
    /// element of each target of the drop moves into a place: the aggregate is made at each use
    /// (rustc makes a struct value before the drop of the old value of the place, and a tuple in
    /// the place after the drop). Each operand is a constant or a local with no borrow in the
    /// body, so the drop cannot change it.
    fn aggregates_at_drops(&mut self, uses: &BTreeMap<usize, usize>) {
        let mir = self.mir;
        let body_text: String = mir.elements.iter().map(|(text, _)| text.as_str()).collect::<Vec<_>>().join("\n");
        for block in mir.blocks.values() {
            self.fold_at_drop(block, uses, &body_text);
        }
    }

    /// Folds the aggregate before the drop at the end of one block into the first use in each
    /// target of the drop.
    fn fold_at_drop(&mut self, block: &[usize], uses: &BTreeMap<usize, usize>, body_text: &str) {
        let [.., def, last] = block else { return };
        let (def, last) = (*def, *last);
        let (Some(text), Some(term)) = (self.texts[def].clone(), self.texts[last].clone()) else {
            return;
        };
        if !term.starts_with("drop(") {
            return;
        }
        let Some((place, len)) = parse_place(&text) else { return };
        let Some(value) = text[len..].strip_prefix(" = ") else { return };
        if !place.projs.is_empty() || place.root <= self.mir.args || !is_aggregate(value) {
            return;
        }
        if locals_in(value).iter().any(|(_, _, local)| borrowed(body_text, *local)) || term.contains(&format!("_{}", place.root)) {
            return;
        }
        let targets: Vec<usize> = term
            .match_indices(": bb")
            .filter_map(|(at, _)| term[at + 4..].split(|c: char| !c.is_ascii_digit()).next()?.parse().ok())
            .collect();
        let firsts = self.first_uses(&targets, place.root, value);
        if firsts.len() != targets.len() {
            return;
        }
        let use_of = |text: &Option<String>| {
            text.as_ref().and_then(|text| {
                let (_, len) = parse_place(text)?;
                let rest = text[len..].strip_prefix(" = ")?;
                (bare(rest) == format!("_{}", place.root)).then(|| text[..len].to_string())
            })
        };
        let lhs: Vec<Option<String>> = firsts.iter().map(|index| use_of(&self.texts[*index])).collect();
        let uses = uses.get(&place.root).copied().unwrap_or(0);
        if firsts.is_empty() || uses != 1 + firsts.len() || lhs.iter().any(Option::is_none) {
            return;
        }
        for (index, lhs) in firsts.iter().zip(lhs) {
            let lhs = lhs.unwrap_or_default();
            self.texts[*index] = Some(format!("{lhs} = {value}"));
            let from = self.origin[def].clone();
            self.origin[*index].extend(from);
        }
        self.origin[def].clear();
        self.texts[def] = None;
    }

    /// The use in each target: the first element of the target that names the local `root`;
    /// each element before it names no local of the aggregate `value`.
    fn first_uses(&self, targets: &[usize], root: usize, value: &str) -> Vec<usize> {
        let texts = &self.texts;
        let operands: BTreeSet<usize> = locals_in(value).into_iter().map(|(_, _, local)| local).collect();
        targets
            .iter()
            .filter_map(|target| {
                let target_block = self.mir.blocks.get(target)?;
                let at = target_block.iter().position(|index| {
                    texts[*index]
                        .as_ref()
                        .is_some_and(|text| locals_in(text).iter().any(|(_, _, local)| *local == root))
                })?;
                target_block[..at]
                    .iter()
                    .all(|index| {
                        texts[*index]
                            .as_ref()
                            .is_none_or(|text| locals_in(text).iter().all(|(_, _, local)| !operands.contains(local)))
                    })
                    .then_some(target_block[at])
            })
            .collect()
    }

    /// A reborrow of a new borrow: `_a = &mut P` and `_b = &mut (*_a)` (the one use of `_a`)
    /// give `_b = &mut P` (the same place and the same kind of borrow).
    fn reborrows(&mut self) {
        let all: Vec<String> = self.mir.elements.iter().map(|(text, _)| text.clone()).collect();
        let use_count = use_counts(all.iter());
        for (index, text) in all.iter().enumerate() {
            self.fold_reborrow(index, text, &all, &use_count);
        }
    }

    /// Folds the borrow of the element `index` into its one reborrow.
    fn fold_reborrow(&mut self, index: usize, text: &str, all: &[String], use_count: &BTreeMap<usize, usize>) {
        let Some((place, len)) = parse_place(text) else { return };
        if !place.projs.is_empty() || place.root <= self.mir.args || use_count.get(&place.root) != Some(&2) {
            return;
        }
        let Some(value) = text[len..].strip_prefix(" = ") else { return };
        let Some(kind) = ["&mut ", "&shared "].into_iter().find(|kind| value.starts_with(kind)) else {
            return;
        };
        let reborrow = format!("{kind}(*_{})", place.root);
        let Some(at) = all
            .iter()
            .position(|other| other.ends_with(&reborrow) && other.contains(" = ") && other.split(" = ").nth(1) == Some(reborrow.as_str()))
        else {
            return;
        };
        if let Some(target) = self.texts[at].clone() {
            self.texts[at] = Some(target.replace(&reborrow, value));
            let from = std::mem::take(&mut self.origin[index]);
            self.origin[at].extend(from);
            self.texts[index] = None;
        }
    }

    /// [R106.3-2] A copy of a reference field into a local whose each use is a dereference goes
    /// into its uses: `_3 = no_retag ((*_1).View.items: &mut T)` and `&mut (*_3)` give
    /// `&mut (*((*_1).View.items: &mut T))`. The fold needs a body that cannot change the field
    /// between the copy and a use: the field is never a written place or a borrowed place, and
    /// the root of the place is read only through its fields (no reborrow of the whole value, no
    /// copy of the root). Each other case keeps the local: a second path to the field (an alias)
    /// is not equal to an access of the field.
    fn reference_fields(&mut self) {
        let all: Vec<String> = self.texts.iter().map(|text| text.clone().unwrap_or_default()).collect();
        for (index, text) in all.iter().enumerate() {
            self.fold_reference_field(index, text, &all);
        }
    }

    /// Folds the copy of a reference field of the element `index` into its uses.
    fn fold_reference_field(&mut self, index: usize, text: &str, all: &[String]) {
        let mir = self.mir;
        let Some((place, len)) = parse_place(text) else { return };
        if !place.projs.is_empty() || place.root <= mir.args {
            return;
        }
        let Some(value) = text[len..].strip_prefix(" = ") else { return };
        let source = value
            .strip_prefix("no_retag ")
            .or_else(|| value.strip_prefix("copy "))
            .or_else(|| value.strip_prefix("move "))
            .unwrap_or("");
        let Some((field, field_len)) = parse_place(source) else { return };
        if field_len != source.len()
            || !matches!(field.projs.last(), Some(Proj::Field(..)))
            || field.projs.iter().any(|proj| matches!(proj, Proj::Down(_)))
        {
            return;
        }
        let local = format!("_{}", place.root);
        let deref = format!("(*{local})");
        let root = format!("_{}", field.root);
        let root_deref = format!("(*{root})");
        // Each use of the local is a dereference, in the block of the copy and after it.
        let block = mir.elements[index].1;
        let Some(order) = mir.blocks.get(&block) else { return };
        let Some(from) = order.iter().position(|at| *at == index) else {
            return;
        };
        let users: Vec<usize> = all
            .iter()
            .enumerate()
            .filter(|(at, other)| *at != index && locals_in(other).iter().any(|(_, _, number)| *number == place.root))
            .map(|(at, _)| at)
            .collect();
        let uses_ok = !users.is_empty()
            && users.iter().all(|at| order[from + 1..].contains(at))
            && users.iter().all(|at| {
                locals_in(&all[*at])
                    .iter()
                    .filter(|(_, _, number)| *number == place.root)
                    .all(|(start, end, _)| all[*at][..*start].ends_with("(*") && all[*at][*end..].starts_with(')'))
            });
        // Between the copy and its last use nothing can change the field: no write of the field,
        // no borrow of the whole root value (a call ends a block, so no call is between them).
        let last = users
            .iter()
            .filter_map(|at| order.iter().position(|known| known == at))
            .max()
            .unwrap_or(from);
        let between_ok = order[from + 1..last].iter().all(|at| {
            let other = &all[*at];
            !other.starts_with(&format!("{source} = "))
                && !other.contains(&format!("&mut {root_deref}"))
                && !other.contains(&format!("&shared {root_deref}"))
                && !other.contains(&format!("&mut {source}"))
        });
        let field_ok = between_ok && root_deref.len() > 2;
        if !uses_ok || !field_ok {
            return;
        }
        if self.replace_deref(index, &deref, source) {
            self.texts[index] = None;
            self.origin[index].clear();
        }
    }

    /// Puts the source `source` in the place of each dereference `deref` in each element but the
    /// element `index`. True if an element had a dereference.
    fn replace_deref(&mut self, index: usize, deref: &str, source: &str) -> bool {
        let mut used = false;
        for (at, (slot, origin)) in self.texts.iter_mut().zip(self.origin.iter_mut()).enumerate() {
            used |= at != index && replace_in(slot, origin, (index, deref, source));
        }
        used
    }
}

/// Puts the source in the place of each dereference in one element, and adds the element of the
/// copy to its origin. True if the element had the dereference.
fn replace_in(slot: &mut Option<String>, origin: &mut Vec<usize>, (index, deref, source): (usize, &str, &str)) -> bool {
    let Some(other) = slot else { return false };
    if !other.contains(deref) {
        return false;
    }
    *other = other.replace(deref, &format!("(*{source})"));
    origin.push(index);
    true
}
