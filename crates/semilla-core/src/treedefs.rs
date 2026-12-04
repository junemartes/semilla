//! [R145-1] The name map of the definitions of a step with a tree intent file (design 145). The
//! pairs of the checked mapping say which old definition and which new definition are one
//! definition, for each kind of item (a type, a trait, a field, a variant, a constant, a static, a
//! module, a function):
//!
//! - the pair of a definition on one side is the smallest pair whose place on that side holds the
//!   name of the definition (the record of the compiler gives the place of the name);
//! - [R148-1] an old definition and a new definition of one pair, of one crate and of one kind,
//!   are one definition (a) when they have the same path, or the same name and no other
//!   definition of the group has that name, else (b) when the image map of the library gives the
//!   node of the old definition (a function, a constant, a static, a module) the node of the new
//!   one, else (c) when the group holds exactly one old and one new definition; each other old
//!   definition is removed and each other new one is added (no pair by the order of the places);
//! - a definition whose path changes gives the entry `OLD → NEW` of the map.
//!
//! The compare reads each old path as its new path, also as the start of a longer path (a method
//! of a renamed type, an item of a moved module). A field is `TYPE.NAME` in a MIR text, so its
//! entry has that form. No rule reads a name from the text of the source.

use std::collections::BTreeMap;

use crate::namerec::{Def, NameIndex};
use crate::treeimages::{ImageIndex, NodeImages};
use crate::treejudge::PairPlaces;

/// The definitions of the two trees, the pairs of the mapping, and the image map of the library.
pub struct TreeDefs<'a> {
    pub pairs: &'a [PairPlaces],
    pub old: &'a NameIndex,
    pub new: &'a NameIndex,
    pub images: &'a NodeImages,
}

/// The definitions of one side by their pair, their crate, and their kind, each list in the
/// order of the places of their names.
type Groups<'a> = BTreeMap<(usize, &'a str, &'a str), Vec<&'a Def>>;

/// The places of the pairs on one side, by file: the index of the pair and the byte range.
type PairBytes<'a> = BTreeMap<&'a str, Vec<(usize, (usize, usize))>>;

impl TreeDefs<'_> {
    /// The entries `OLD → NEW` of each definition whose pair gives it a new path.
    #[must_use]
    pub fn renames(&self) -> BTreeMap<String, String> {
        let (old, new) = (self.by_group(self.old, true), self.by_group(self.new, false));
        let index = self.images.index();
        old.iter()
            .flat_map(|(key, defs)| {
                let others = new.get(key).map_or(&[][..], Vec::as_slice);
                TreeDefs::partners(&index, defs, others)
                    .into_iter()
                    .filter(|(from, to)| from.path != to.path)
                    .map(|(from, to)| (TreeDefs::text(from), TreeDefs::text(to)))
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    /// The partners of the definitions of one group by the rules (a), (b), (c).
    fn partners<'d>(index: &ImageIndex<'_>, defs: &[&'d Def], others: &[&'d Def]) -> Vec<(&'d Def, &'d Def)> {
        let same_path = |a: &Def, b: &Def| a.path == b.path;
        let one_name = |a: &Def, b: &Def| {
            a.name == b.name
                && defs.iter().filter(|def| def.name == a.name).count() == 1
                && others.iter().filter(|other| other.name == a.name).count() == 1
        };
        let image = |a: &Def, b: &Def| {
            let kinds: &[&str] = match a.kind.rsplit(' ').next().unwrap_or_default() {
                "function" => &["fn"],
                "constant" => &["const"],
                "static" => &["static"],
                "module" => &["module"],
                _ => &[],
            };
            match ((a.file.as_deref(), a.span), (b.file.as_deref(), b.span)) {
                ((Some(file), Some(bytes)), (Some(other), Some(span))) => {
                    let image = index.image(file, bytes, kinds);
                    image.is_some() && image == index.node_of(false, other, span, kinds)
                }
                _ => false,
            }
        };
        let only = |_: &Def, _: &Def| defs.len() == 1 && others.len() == 1;
        let mut joined: Vec<(&Def, &Def)> = Vec::new();
        TreeDefs::join_by(&mut joined, defs, others, same_path);
        TreeDefs::join_by(&mut joined, defs, others, one_name);
        TreeDefs::join_by(&mut joined, defs, others, image);
        TreeDefs::join_by(&mut joined, defs, others, only);
        joined
    }

    /// Joins each old definition with no partner to the one new definition with no partner that
    /// the rule gives it, when the rule gives exactly one.
    fn join_by<'d>(joined: &mut Vec<(&'d Def, &'d Def)>, defs: &[&'d Def], others: &[&'d Def], rule: impl Fn(&Def, &Def) -> bool) {
        for def in defs {
            if joined.iter().any(|(from, _)| std::ptr::eq(*from, *def)) {
                continue;
            }
            let free = |other: &&&Def| !joined.iter().any(|(_, to)| std::ptr::eq(*to, **other));
            let found: Vec<&&Def> = others.iter().filter(free).filter(|other| rule(def, other)).collect();
            if let [to] = found.as_slice() {
                joined.push((def, to));
            }
        }
    }

    /// The path of a definition as a MIR text names it: a field is `TYPE.NAME`.
    fn text(def: &Def) -> String {
        match def.path.rsplit_once("::") {
            Some((owner, name)) if def.kind == "field" => format!("{owner}.{name}"),
            _ => def.path.clone(),
        }
    }

    /// The definitions of one side with a name in the place of a pair, by their group.
    fn by_group<'b>(&self, index: &'b NameIndex, old: bool) -> Groups<'b> {
        let places = self.places(old);
        let mut groups = Groups::new();
        index
            .defs
            .iter()
            .filter_map(|def| {
                let ident = def.ident?;
                let pair = TreeDefs::pair_at(places.get(def.file.as_deref()?)?, ident)?;
                let krate = def.path.split("::").next().unwrap_or_default();
                Some(((pair, krate, def.kind.as_str()), def))
            })
            .for_each(|(key, def)| groups.entry(key).or_default().push(def));
        for defs in groups.values_mut() {
            defs.sort_by_key(|def| (def.file.clone(), def.ident));
        }
        groups
    }

    /// The places of the pairs on one side, by file.
    fn places(&self, old: bool) -> PairBytes<'_> {
        let mut places = PairBytes::new();
        self.pairs
            .iter()
            .enumerate()
            .flat_map(|(index, pair)| pair.places.iter().zip(&pair.bytes).map(move |(place, bytes)| (index, place, *bytes)))
            .filter(|(_, place, _)| place.old == old)
            .for_each(|(index, place, bytes)| places.entry(place.file.as_str()).or_default().push((index, bytes)));
        places
    }

    /// The smallest pair whose place holds a byte range; with two of one size, the first one.
    fn pair_at(places: &[(usize, (usize, usize))], (start, end): (usize, usize)) -> Option<usize> {
        places
            .iter()
            .filter(|(_, (first, last))| *first <= start && end <= *last)
            .min_by_key(|(index, (first, last))| (last.saturating_sub(*first), *index))
            .map(|(index, _)| *index)
    }
}

#[cfg(test)]
#[path = "treedefs_tests.rs"]
mod tests;
