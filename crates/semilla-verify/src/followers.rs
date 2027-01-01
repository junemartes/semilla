//! [R112.1-4] An item that an attribute macro makes next to its item follows its item.
//!
//! The driver gives the record of such a made item, and of each body inside it, the mark
//! `{#[MACRO]}` after the path of its item (R112.1-3): `k::tests::t::{#[test]}` and
//! `k::tests::t::{#[test]}::{closure#0}` are the test descriptor of `k::tests::t` and its
//! closure. The code of the made item comes from its item: the path, the place, the attributes,
//! and a call of the item. So a made body is a consequence of its item, and not a line of its
//! own in a list of bodies or of compiled differences, when:
//!
//! 1. the made body and the body of its item are both added, or both removed;
//! 2. the made body changes, and no statement of the tree intent file writes or removes a
//!    token in the attributes of its item: the change comes from the place, the path, or the
//!    body of the item;
//! 3. the made body has the same MIR text: a later compare of its graph (a closure that calls
//!    the changed item) shows only a change of the item.
//!
//! The body of the item takes the uses of the build configuration of its made bodies (design 35).
//! A made body shows as its own line
//! only when its code changes in a way that does not follow from the item: an added made body
//! for an item of the two versions (a new attribute), or a changed made body of an item whose
//! attributes a statement changes (R153-1, [`Attributes`]).

use std::collections::BTreeMap;

use semilla_syntax::Workspace;

use crate::{BodyComparison, BodyStatus};

/// The start of the mark of a made item in a record name.
const MARK: &str = "::{#[";

/// The rule of the module text on the bodies of a step.
pub(crate) struct Followers;

/// A made body by its record name: the body name of its item.
struct Made<'a> {
    item: &'a str,
}

impl<'a> Made<'a> {
    /// The parts of a record name with the mark of a made item. `None` for each other name.
    fn of(name: &'a str) -> Option<Made<'a>> {
        let (item, rest) = name.split_once(MARK)?;
        rest.contains("]}").then_some(Made { item })
    }
}

/// [R153-1] The facts of the tree intent file of a step about the outer attributes of an item.
/// A statement changes the attributes of an item when it writes a token inside the outer
/// attributes of the new item (the token origins of the library), or when it removes a pair of
/// code that is inside the outer attributes of the old item (a pair with old places only).
/// With no tree intent file, no statement changes an attribute.
pub(crate) struct Attributes<'a> {
    /// The old tree and the new tree of the step.
    pub(crate) trees: [&'a Workspace; 2],
    pub(crate) map: Option<&'a crate::TreeMapData>,
}

impl Attributes<'_> {
    /// The file and the byte range of the outer attributes of an item of a tree, found by the
    /// name of its body and the place of the body in that tree.
    fn of(tree: &Workspace, item: &str, span: Option<&(String, usize)>) -> Option<(String, (usize, usize))> {
        let found = tree.items.get(&crate::checks::find_item_by(item, span, tree)?)?;
        Some((found.file.clone(), found.attribute_bytes(tree.rust_files.get(&found.file)?)?))
    }

    /// True when a statement writes or removes a token in the outer attributes of the item of
    /// a changed made body. `span` is the place of the made body in the new tree.
    fn changed(&self, item: &str, span: Option<&(String, usize)>) -> bool {
        let Some((pairs, origins)) = self.map else { return false };
        let [old, new] = self.trees;
        let written = Self::of(new, item, span).is_some_and(|(file, bytes)| {
            origins
                .range(&file, bytes)
                .iter()
                .any(|origin| matches!(origin, semilla_core::treeorigins::TokenOrigin::Made(_)))
        });
        let removed = || {
            Self::of(old, item, None).is_some_and(|(file, (start, end))| {
                pairs
                    .iter()
                    .filter(|pair| pair.code && pair.places.iter().all(|place| place.old))
                    .any(|pair| {
                        pair.places
                            .iter()
                            .zip(&pair.bytes)
                            .any(|(place, (from, to))| place.file == file && start <= *from && to <= &end)
                    })
            })
        };
        written || removed()
    }
}

impl Followers {
    /// True if the made body follows its item (the cases of the module text). A changed made
    /// body of an item whose attributes a statement changes does not follow its item.
    fn follows(made: &Made, body: &BodyComparison, statuses: &BTreeMap<&str, &BodyStatus>, attributes: &Attributes) -> bool {
        match (&body.status, statuses.get(made.item)) {
            (BodyStatus::AfterOnly, Some(BodyStatus::AfterOnly))
            | (BodyStatus::BeforeOnly, Some(BodyStatus::BeforeOnly))
            | (BodyStatus::Equal { .. }, _) => true,
            (BodyStatus::Different { .. }, _) => !attributes.changed(made.item, body.span.as_ref()),
            _ => false,
        }
    }

    /// Takes each made body that follows its item out of the bodies of the step.
    pub(crate) fn split(bodies: Vec<BodyComparison>, attributes: &Attributes) -> Vec<BodyComparison> {
        let statuses: BTreeMap<&str, &BodyStatus> = bodies.iter().map(|body| (body.name.as_str(), &body.status)).collect();
        let follow: Vec<bool> = bodies
            .iter()
            .map(|body| Made::of(&body.name).is_some_and(|made| Self::follows(&made, body, &statuses, attributes)))
            .collect();
        let (kept, made): (Vec<_>, Vec<_>) = bodies.into_iter().zip(follow).partition(|(_, follows)| !follows);
        let mut kept: Vec<BodyComparison> = kept.into_iter().map(|(body, _)| body).collect();
        for (body, _) in &made {
            Self::carry(body, &mut kept);
        }
        kept
    }

    /// The uses of the build configuration of a made body (design 35) go to the body of its
    /// item: the made body has the code of the item, so the note of the item names them.
    fn carry(made: &BodyComparison, kept: &mut [BodyComparison]) {
        let Some(item) = Made::of(&made.name).and_then(|parts| kept.iter_mut().find(|body| body.name == parts.item)) else {
            return;
        };
        let new: Vec<String> = made.config.iter().filter(|text| !item.config.contains(text)).cloned().collect();
        item.config.extend(new);
    }
}

#[cfg(test)]
mod tests {
    use super::{Followers, Made};
    use crate::{BodyComparison, BodyStatus};

    fn body(name: &str, status: BodyStatus) -> BodyComparison {
        BodyComparison {
            calls: Vec::new(),
            name: name.to_string(),
            span: None,
            status,
            config: Vec::new(),
            range: None,
            places: Vec::new(),
            names: Vec::new(),
            elements: None,
            graphs: Vec::new(),
        }
    }

    #[test]
    fn the_mark_of_a_made_body_names_its_item() {
        let made = Made::of("k::tests::t::{#[test]}::{closure#0}").expect("a made body");
        assert_eq!(made.item, "k::tests::t");
        // Negative: a closure of the item itself is no made body.
        assert!(Made::of("k::tests::t::{closure#0}").is_none());
    }

    #[test]
    fn a_made_body_follows_its_item_unless_its_code_changes_in_a_way_that_does_not_follow_from_the_item() {
        let tree = semilla_syntax::Workspace::default();
        let changed = || BodyStatus::Different { cfg_changed: false };
        let bodies = vec![
            body("k::added", BodyStatus::AfterOnly),
            BodyComparison {
                config: vec!["`cfg!(test)`".to_string()],
                ..body("k::added::{#[test]}", BodyStatus::AfterOnly)
            },
            body("k::added::{#[test]}::{closure#0}", BodyStatus::AfterOnly),
            body("k::moved::{#[test]}", changed()),
            body(
                "k::moved::{#[test]}::{closure#0}",
                BodyStatus::Equal {
                    level: "n0".to_string(),
                    proof: Vec::new(),
                },
            ),
            // Negative: a new attribute on an item of the two versions makes a new body.
            body("k::kept", changed()),
            body("k::kept::{#[test]}", BodyStatus::AfterOnly),
        ];
        let attributes = super::Attributes {
            trees: [&tree, &tree],
            map: None,
        };
        let kept = Followers::split(bodies, &attributes);
        let names: Vec<&str> = kept.iter().map(|body| body.name.as_str()).collect();
        assert_eq!(kept[0].config, ["`cfg!(test)`"]);
        assert_eq!(names, ["k::added", "k::kept", "k::kept::{#[test]}"]);
    }
}
