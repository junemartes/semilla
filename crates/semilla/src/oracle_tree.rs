//! [R140-1] The body pairs of a step with a tree intent file (design 140): the rename map of the
//! compare comes from the pairs of the checked mapping, not from the rename rule of Semilla.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use semilla_core::Step;
use semilla_core::namerec::NameIndex;
use semilla_core::treebodies::{Body, REMOVED, TreeBodies};
use semilla_core::treedefs::TreeDefs;
use semilla_core::treeimages::NodeImages;
use semilla_core::treejudge::{Lines, PairPlaces};
use semilla_core::treeorigins::TokenOrigins;

use semilla_verify::{BodyOracle as _, NameState};

use super::{NormalOracle, Sides};

/// The key of the pairs of a tree step: the old tree, the new tree, and the text of the file.
pub(crate) type TreeKey = (String, String, String);

impl NormalOracle {
    /// Keeps the pairs, the image map, and the origins of the tokens of the new tree of the checked
    /// tree intent file of a step for each compare of the step.
    pub(crate) fn put_tree_pairs(&self, key: TreeKey, pairs: Arc<Vec<PairPlaces>>, images: Arc<NodeImages>, origins: Arc<TokenOrigins>) {
        let mut added = self.added.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        added.tree_pairs.insert(key.clone(), pairs);
        added.tree_images.insert(key.clone(), images);
        added.tree_origins.insert(key, origins);
    }

    /// [R147-1] The origins of the tokens of the new tree of a step with a tree intent file, or
    /// `None` for a step with no such file.
    pub(super) fn tree_origins_of(&self, step: &Step) -> Option<Arc<TokenOrigins>> {
        let file = step.agent.tree_intent.as_ref()?;
        let key = (step.tree_before.clone(), step.tree_after.clone(), file.text.clone());
        self.added
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .tree_origins
            .get(&key)
            .cloned()
    }

    /// [R148-1] The image map of the library of a tree step; empty for a step with no tree
    /// intent file.
    pub(super) fn tree_images_of(&self, step: &Step) -> Arc<NodeImages> {
        let key = step
            .agent
            .tree_intent
            .as_ref()
            .map(|file| (step.tree_before.clone(), step.tree_after.clone(), file.text.clone()));
        let added = self.added.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        key.and_then(|key| added.tree_images.get(&key).cloned()).unwrap_or_default()
    }

    /// [R140-1] The rename map of the bodies of a tree step: the maps of the checked
    /// configurations together. `None`: the step has no tree intent file, or no record.
    pub(super) fn tree_body_renames(&self, step: &Step) -> Option<BTreeMap<String, String>> {
        let pairs = self.tree_pairs_of(step)?;
        let checked = self.checked(step).ok()?;
        let defs = self.tree_def_renames(step, &pairs);
        let images = self.tree_images_of(step);
        let origins = self.tree_origins_of(step).unwrap_or_default();
        let maps: Vec<BTreeMap<String, String>> = checked
            .iter()
            .filter_map(|config| self.sides(step, config).ok())
            .map(|sides| sides.tree_renames(&pairs, (&images, &origins), &defs))
            .collect();
        (!maps.is_empty()).then(|| {
            defs.iter()
                .map(|(from, to)| (from.clone(), to.clone()))
                .chain(maps.into_iter().flatten())
                .collect()
        })
    }

    /// [R145-1] The name map of the definitions of a tree step: each definition whose pair gives
    /// it a new path, by the name records of the compiler of the two trees. A body name of the
    /// map of the bodies wins over it. Empty with no record of a tree.
    pub(super) fn tree_def_renames(&self, step: &Step, pairs: &[PairPlaces]) -> Arc<BTreeMap<String, String>> {
        let key = step
            .agent
            .tree_intent
            .as_ref()
            .map(|file| (step.tree_before.clone(), step.tree_after.clone(), file.text.clone()));
        let added = || self.added.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(known) = key.as_ref().and_then(|key| added().tree_defs.get(key).cloned()) {
            return known;
        }
        let images = self.tree_images_of(step);
        let renames = |old: &NameIndex, new: &NameIndex| {
            Arc::new(
                TreeDefs {
                    pairs,
                    old,
                    new,
                    images: &images,
                }
                .renames(),
            )
        };
        match self.names(step) {
            NameState::Records([old, new]) => {
                let made = renames(&old, &new);
                if let Some(key) = key {
                    added().tree_defs.insert(key, made.clone());
                }
                made
            }
            NameState::Stored([Some(old), Some(new)]) => renames(&old, &new),
            _ => Arc::default(),
        }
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

/// The places, the byte ranges, and the crate of the records of one body, while they are read.
type Collected = (BTreeSet<Lines>, BTreeSet<(String, (usize, usize))>, Body);

impl Sides {
    /// [R140-1] [R148-1] [R149-2] The rename map of the bodies of the two sides by the pairs, the
    /// image map, the origins of the tokens of the new tree, and the name map of the definitions.
    pub(super) fn tree_renames(
        &self,
        pairs: &[PairPlaces],
        (images, origins): (&NodeImages, &TokenOrigins),
        defs: &BTreeMap<String, String>,
    ) -> BTreeMap<String, String> {
        let (old, new) = (Sides::item_places(&self.before, true), Sides::item_places(&self.after, false));
        let defs: Vec<(String, String)> = defs.iter().map(|(from, to)| (from.clone(), to.clone())).collect();
        TreeBodies {
            pairs,
            old: &old,
            new: &new,
            images,
            origins,
            rename: |name: &str| semilla_normal::paths::rename(name, &defs),
        }
        .renames()
    }

    /// The place of the item of each body of one side (the lines of its macro call when a macro
    /// makes it, else the lines of the span of its definition), the byte range of its body, its
    /// crate, and whether it is a value.
    fn item_places(levels: &semilla_normal::Levels, old: bool) -> BTreeMap<String, Body> {
        let mut bodies: BTreeMap<String, Collected> = BTreeMap::new();
        levels
            .get("n0")
            .into_iter()
            .flatten()
            .filter_map(|record| Some((record, record.span.as_ref()?)))
            .for_each(|(record, span)| {
                let (file, first, last) = span.call.clone().unwrap_or_else(|| (span.file.clone(), span.line_start, span.line_end));
                let entry = bodies.entry(record.name.clone()).or_default();
                entry.0.insert(Lines { old, file, first, last });
                if let (None, Some(range)) = (&span.call, span.range) {
                    entry.1.insert((span.file.clone(), range));
                }
                let krate = record.target.split('.').next().filter(|krate| !krate.is_empty());
                entry.2.krate = krate.or_else(|| record.name.split("::").next()).unwrap_or_default().to_string();
                entry.2.value |= record.value;
                entry.2.numbered |= span.numbered;
                entry.2.owner = entry.2.owner.take().or_else(|| span.owner.clone());
                if span.call.is_some() {
                    let place = |found: &Option<(String, usize, usize)>| found.as_ref().map(|(file, start, end)| (file.clone(), (*start, *end)));
                    entry.2.made = place(&span.made_place);
                    entry.2.call = place(&span.call_bytes);
                    entry.2.input = place(&span.input_place);
                }
            });
        bodies
            .into_iter()
            .map(|(name, (places, ranges, body))| {
                let body = Body {
                    places: places.into_iter().collect(),
                    ranges: ranges.into_iter().collect(),
                    ..body
                };
                (name, body)
            })
            .collect()
    }
}

/// [R149-4] Each old body that the pairs of a tree step remove keeps the name of the rename map
/// (its old name with the end [`REMOVED`]) in its comparison, so its places and its result never
/// join those of a new body with its old name. A reader prints it under its old name.
impl super::SetState {
    pub(super) fn removed_apart(&self, comparisons: Vec<semilla_normal::BodyComparison>) -> Vec<semilla_normal::BodyComparison> {
        comparisons
            .into_iter()
            .map(|comparison| match self.renames.get(&comparison.name) {
                Some(to) if comparison.status == semilla_normal::BodyStatus::BeforeOnly && to.ends_with(REMOVED) => semilla_normal::BodyComparison {
                    name: to.clone(),
                    ..comparison
                },
                _ => comparison,
            })
            .collect()
    }
}
