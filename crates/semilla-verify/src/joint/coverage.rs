use super::{BTreeSet, Gap, Joint, LIMIT, Place, Unit, cfgcond, feature, feature_table};

impl Joint<'_> {
    /// Checks the proof of one body with the atoms `atoms`. `only`: the result of the body
    /// with the rule on for each condition that is not a condition of these atoms in these
    /// files; true if it is the plain result.
    ///
    /// `trees`: the trees with the body. A body of one tree only (an added or a deleted item)
    /// has no second body to compare. Then each valuation must be the
    /// valuation of a checked unit that compiles the body in this tree: the result is a
    /// statement about the body of this tree only.
    ///
    /// `missing` gets each valuation that can occur and that no checked unit has. The gap of
    /// the result is the first of them.
    pub(super) fn check(
        &self,
        name: &str,
        trees: [bool; 2],
        atoms: &BTreeSet<String>,
        missing: &mut Vec<Vec<(String, bool)>>,
        only: &mut impl FnMut(&BTreeSet<String>, &BTreeSet<String>) -> bool,
    ) -> Result<(), Gap> {
        if atoms.is_empty() {
            return Err(Gap::NoAtom);
        }
        if atoms.len() > LIMIT {
            return Err(Gap::Many(atoms.len()));
        }
        if trees == [false, false] {
            return Err(Gap::NoUnit);
        }
        let side_places = |side: usize, name: &str| {
            if trees[side] {
                self.places(side, name).ok_or(Gap::NoUnit)
            } else {
                Ok(Vec::new())
            }
        };
        let mut places = [side_places(0, &self.name_before(name))?, side_places(1, name)?];
        let units: [Vec<&Unit>; 2] = [0, 1].map(|side| places[side].iter().flat_map(|place| place.units.iter().map(|(_, unit)| *unit)).collect());
        // One crate: each unit has the same root file.
        let first = usize::from(trees[1]);
        let root = units[first][0].root.clone();
        if root.is_empty() || units.iter().flatten().any(|unit| unit.root != root) {
            return Err(Gap::NoUnit);
        }
        if !only(atoms, &self.files(&units, &root)) {
            return Err(Gap::Outside);
        }
        let one_place = (0..2).all(|side| places[side].len() == usize::from(trees[side]));
        let mut extra = Self::outside(&places, atoms);
        if atoms.len() + extra.len() > LIMIT {
            if !one_place {
                return Err(Gap::Many(atoms.len() + extra.len()));
            }
            // One place in each tree: an attribute with an atom out of `A` excludes nothing.
            places.iter_mut().flatten().for_each(|place| {
                place.own.retain(|pred| {
                    let mut used = BTreeSet::new();
                    cfgcond::atoms(pred, &mut used);
                    used.iter().all(|atom| atoms.contains(atom))
                });
            });
            extra.clear();
        }
        let atoms: Vec<&String> = atoms.iter().collect();
        let extra: Vec<&String> = extra.iter().collect();
        let tables = [0, 1].map(|side| feature_table(units[side].first().and_then(|unit| self.manifest(side, &unit.package))));
        (0..(1usize << atoms.len())).for_each(|bits| {
            let values: Vec<bool> = (0..atoms.len()).map(|at| bits >> at & 1 == 1).collect();
            // The checked configurations with a unit that has these values and the body at a place.
            let configs = |place: &Place| -> BTreeSet<usize> {
                place
                    .units
                    .iter()
                    .filter(|(_, unit)| atoms.iter().zip(&values).all(|(atom, value)| unit.cfg.contains(*atom) == *value))
                    .map(|(config, _)| *config)
                    .collect()
            };
            (0..(1usize << extra.len())).for_each(|more| {
                let mut valuation: Vec<(String, bool)> = atoms.iter().map(|atom| (*atom).clone()).zip(values.iter().copied()).collect();
                valuation.extend(extra.iter().enumerate().map(|(at, atom)| ((*atom).clone(), more >> at & 1 == 1)));
                valuation.sort();
                let cfg: BTreeSet<String> = valuation.iter().filter(|(_, value)| *value).map(|(atom, _)| atom.clone()).collect();
                let on = |atom: &str| valuation.iter().find(|(name, _)| name == atom).map(|(_, value)| *value);
                // The feature table excludes the build: a feature is on, and a feature that it sets is off.
                let table = |side: usize| {
                    cfg.iter().filter_map(|atom| feature(atom)).any(|name| {
                        tables[side]
                            .get(name)
                            .into_iter()
                            .flatten()
                            .any(|next| on(&format!("feature=\"{next}\"")) == Some(false))
                    })
                };
                // The places of the body in a build with these values: no attribute is false.
                let found = [0, 1].map(|side| {
                    places[side]
                        .iter()
                        .filter(|place| !place.own.iter().any(|pred| cfgcond::eval(pred, &cfg) == Some(false)))
                        .collect::<Vec<_>>()
                });
                // No tree has the body in this build, or the build cannot occur.
                if (0..2).all(|side| !trees[side] || table(side) || found[side].is_empty()) {
                    return;
                }
                // One checked configuration has the body at these places with these values.
                let checked = if trees == [true, true] {
                    found.iter().all(|side| !side.is_empty())
                        && found[0]
                            .iter()
                            .all(|before| found[1].iter().all(|after| !configs(before).is_disjoint(&configs(after))))
                } else {
                    // One tree: a checked unit has the body at each place with these values.
                    found[first].iter().all(|place| !configs(place).is_empty())
                };
                if !checked {
                    // One place in each tree: the atoms of `A` are the gap.
                    valuation.retain(|(atom, _)| !one_place || atoms.contains(&atom));
                    if !missing.contains(&valuation) {
                        missing.push(valuation);
                    }
                }
            });
        });
        match missing.first() {
            Some(first) => Err(Gap::Valuation(first.clone())),
            None => Ok(()),
        }
    }

    fn outside(places: &[Vec<Place>; 2], atoms: &BTreeSet<String>) -> BTreeSet<String> {
        // The atoms of the attributes around the body that are not in `A`: they select the
        // place of the body.
        let mut all = BTreeSet::new();
        places
            .iter()
            .flatten()
            .flat_map(|place| place.own.iter())
            .for_each(|pred| cfgcond::atoms(pred, &mut all));
        all.retain(|atom| !atoms.contains(atom));
        all
    }
}
