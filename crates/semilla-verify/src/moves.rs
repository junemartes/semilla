//! [R112.1-5] The macro calls that only move, for the owner rule of the MIR elements.
//!
//! An edit before a macro call in its file moves the call. A call whose code has the line or
//! the column of the call (`line!()`, `column!()`, the descriptor of `#[test]`) then gets new
//! values, and its MIR elements differ with no edit at their place. Such an element has the
//! move as its cause, not an input of the body: it is no element with no owner. The elements
//! of the other changes of the body keep the owner rule. A body whose only changed elements
//! are those of moved calls keeps them: the move is then the only change of the body, and its
//! entry names the calls.

use std::collections::BTreeSet;

use crate::{MirDiff, MirElement, MirPlace};

/// The places of the calls that only move, with the side (0: old, 1: new).
#[derive(Debug, Default)]
pub(crate) struct MovedCalls(BTreeSet<(usize, MirPlace)>);

impl MovedCalls {
    /// The moved calls of the changed expansions of a step.
    pub(crate) fn new(links: &[crate::expand::Link]) -> MovedCalls {
        MovedCalls(
            links
                .iter()
                .filter_map(|link| link.moved.clone())
                .flat_map(|places| places.into_iter().enumerate())
                .collect(),
        )
    }

    /// True if the element comes from a call that only moves.
    fn moved(&self, side: usize, element: &MirElement) -> bool {
        element.call.as_ref().is_some_and(|call| self.0.contains(&(side, call.clone())))
    }

    /// The diff with no element of a moved call, if it has such an element and another changed
    /// element or another changed part. `None`: the diff stays as it is.
    pub(crate) fn kept(&self, diff: &MirDiff) -> Option<MirDiff> {
        let keep = |side: usize, elements: &[MirElement]| -> Vec<MirElement> {
            elements.iter().filter(|element| !self.moved(side, element)).cloned().collect()
        };
        let (old, new) = (keep(0, &diff.old), keep(1, &diff.new));
        let removed = old.len() + new.len() < diff.old.len() + diff.new.len();
        let rest = !old.is_empty() || !new.is_empty() || diff.other;
        (removed && rest).then(|| MirDiff { old, new, ..diff.clone() })
    }
}

#[cfg(test)]
mod tests {
    use super::MovedCalls;
    use crate::{MirDiff, MirElement};

    fn element(call: Option<(&str, usize, usize)>, at: usize) -> MirElement {
        MirElement {
            tokens: Some(("src/lib.rs".to_string(), at, at + 1)),
            call: call.map(|(file, start, end)| (file.to_string(), start, end)),
            ..MirElement::default()
        }
    }

    #[test]
    fn an_element_of_a_call_that_only_moves_leaves_the_diff_when_another_change_stays() {
        let moved = MovedCalls(
            [(0, ("src/lib.rs".to_string(), 10, 20)), (1, ("src/lib.rs".to_string(), 30, 40))]
                .into_iter()
                .collect(),
        );
        let call_target = element(None, 50);
        let diff = MirDiff {
            old: vec![element(Some(("src/lib.rs", 10, 20)), 12), call_target.clone()],
            new: vec![element(Some(("src/lib.rs", 30, 40)), 32), call_target.clone()],
            ..MirDiff::default()
        };
        let kept = moved.kept(&diff).expect("the elements of the moved call leave");
        assert_eq!((kept.old, kept.new), (vec![call_target.clone()], vec![call_target.clone()]));
        // Negative: the place of the call on the other side is no moved call of this side.
        let other_side = MirDiff {
            old: vec![element(Some(("src/lib.rs", 30, 40)), 32), call_target.clone()],
            ..MirDiff::default()
        };
        assert!(moved.kept(&other_side).is_none());
        // Negative: a body whose only changed elements are those of moved calls keeps them.
        let only_moves = MirDiff {
            old: vec![element(Some(("src/lib.rs", 10, 20)), 12)],
            new: vec![element(Some(("src/lib.rs", 30, 40)), 32)],
            ..MirDiff::default()
        };
        assert!(moved.kept(&only_moves).is_none());
    }
}
