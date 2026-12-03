//! [R140-1] The body pairs of a step with a tree intent file (design 140): the rename map of the
//! compare comes from the pairs of the checked mapping, not from the rename rule of Semilla.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use semilla_core::Step;
use semilla_core::treebodies::TreeBodies;
use semilla_core::treejudge::{Lines, PairPlaces};

use super::{NormalOracle, Sides};

/// The key of the pairs of a tree step: the old tree, the new tree, and the text of the file.
pub(crate) type TreeKey = (String, String, String);

impl NormalOracle {
    /// Keeps the pairs of the checked tree intent file of a step for each compare of the step.
    pub(crate) fn put_tree_pairs(&self, key: TreeKey, pairs: Arc<Vec<PairPlaces>>) {
        self.added
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .tree_pairs
            .insert(key, pairs);
    }

    /// [R140-1] The rename map of the bodies of a tree step: the maps of the checked
    /// configurations together. `None`: the step has no tree intent file, or no record.
    pub(super) fn tree_body_renames(&self, step: &Step) -> Option<BTreeMap<String, String>> {
        let pairs = self.tree_pairs_of(step)?;
        let checked = self.checked(step).ok()?;
        let maps: Vec<BTreeMap<String, String>> = checked
            .iter()
            .filter_map(|config| self.sides(step, config).ok())
            .map(|sides| sides.tree_renames(&pairs))
            .collect();
        (!maps.is_empty()).then(|| maps.into_iter().flatten().collect())
    }

    /// The pairs of the tree intent file of a step, or `None` for a step with no such file.
    pub(super) fn tree_pairs_of(&self, step: &Step) -> Option<Arc<Vec<PairPlaces>>> {
        let file = step.agent.tree_intent.as_ref()?;
        let key = (step.tree_before.clone(), step.tree_after.clone(), file.text.clone());
        self.added
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .tree_pairs
            .get(&key)
            .cloned()
    }
}

impl Sides {
    /// [R140-1] The rename map of the bodies of the two sides by the pairs.
    pub(super) fn tree_renames(&self, pairs: &[PairPlaces]) -> BTreeMap<String, String> {
        let (old, new) = (Sides::item_places(&self.before, true), Sides::item_places(&self.after, false));
        TreeBodies { pairs, old: &old, new: &new }.renames()
    }

    /// The place of the item of each body of one side: the lines of its macro call when a macro
    /// makes it, else the lines of the span of its definition.
    fn item_places(levels: &semilla_normal::Levels, old: bool) -> BTreeMap<String, Vec<Lines>> {
        let mut places: BTreeMap<String, BTreeSet<Lines>> = BTreeMap::new();
        levels
            .get("n0")
            .into_iter()
            .flatten()
            .filter_map(|record| Some((record, record.span.as_ref()?)))
            .for_each(|(record, span)| {
                let (file, first, last) = span.call.clone().unwrap_or_else(|| (span.file.clone(), span.line_start, span.line_end));
                places.entry(record.name.clone()).or_default().insert(Lines { old, file, first, last });
            });
        places.into_iter().map(|(name, lines)| (name, lines.into_iter().collect())).collect()
    }
}
