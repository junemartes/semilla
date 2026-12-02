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

    /// [R128-16] The calls of the expanded code of a step whose place changes and whose
    /// differences are each a number that the macro makes, with no changed definition on its
    /// chain (R119-31): code that the compiler makes at a call holds the place of the call
    /// (`line!()`), so the call only moves.
    pub(crate) fn of_step(macros: Option<&crate::macros::Outcome>) -> MovedCalls {
        MovedCalls::default().with_calls(macros.map_or(&[], |macros| macros.calls.as_slice()))
    }

    /// [R128-16] The map with the calls of [`MovedCalls::of_step`] from a list.
    fn with_calls(mut self, calls: &[crate::macros::CallResult]) -> MovedCalls {
        let moves = |call: &&crate::macros::CallResult| {
            matches!(&call.places, [Some(old), Some(new)] if old != new)
                && !call.differences.is_empty()
                && call
                    .differences
                    .iter()
                    .all(|difference| difference.made && difference.definitions.is_empty() && difference.numbers_only())
        };
        for call in calls.iter().filter(moves) {
            let [old, new] = call.ranges.clone();
            self.0.extend(old.map(|range| (0, range)).into_iter().chain(new.map(|range| (1, range))));
        }
        self
    }

    /// [R128-16] True if each changed element of the diff comes from a call that only moves, and
    /// the diff has no other changed part: only the position of the body changes.
    pub(crate) fn only(&self, diff: &MirDiff) -> bool {
        !diff.other
            && (!diff.old.is_empty() || !diff.new.is_empty())
            && diff.old.iter().all(|element| self.at_call(0, element))
            && diff.new.iter().all(|element| self.at_call(1, element))
    }

    /// [R128-16] True if the element is the code of a call that only moves: the range of its
    /// outermost call, or else the range of its tokens (the code that a built-in macro such as
    /// `line!()` writes has the range of the call), is inside such a call.
    fn at_call(&self, side: usize, element: &MirElement) -> bool {
        element.call.as_ref().or(element.tokens.as_ref()).is_some_and(|(file, start, end)| {
            self.0
                .iter()
                .any(|(at, (call_file, from, to))| *at == side && call_file == file && from <= start && end <= to)
        })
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

    #[test]
    fn a_body_changes_only_by_its_position_when_each_element_is_the_code_of_a_moved_call() {
        let moved = MovedCalls(
            [(0, ("src/lib.rs".to_string(), 10, 20)), (1, ("src/lib.rs".to_string(), 30, 40))]
                .into_iter()
                .collect(),
        );
        // The code of `line!()` has the range of the call as its tokens, and no outer call.
        let only_moves = MirDiff {
            old: vec![element(None, 10)],
            new: vec![element(Some(("src/lib.rs", 30, 40)), 32)],
            ..MirDiff::default()
        };
        assert!(moved.only(&only_moves));
        // Negative: an element outside the calls, another changed part, or no element.
        let other_element = MirDiff {
            new: vec![element(Some(("src/lib.rs", 30, 40)), 32), element(None, 50)],
            ..only_moves.clone()
        };
        assert!(!moved.only(&other_element));
        assert!(!moved.only(&MirDiff {
            other: true,
            ..only_moves.clone()
        }));
        assert!(!moved.only(&MirDiff::default()));
    }
}
