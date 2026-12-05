//! [R125-6] The reason of a pair of two graph points with two texts (design 125).
//!
//! The MIR alignment can pair two terminators of two places that pass A does not pair: the `?` of
//! one `match` arm with the `?` of a different arm, the drop of one variable with the drop of a
//! different variable. A pair of two points with two texts needs a reason from pass A: one changed
//! node (one edit) holds the anchor of the old point and the anchor of the new point, or no
//! changed node holds either anchor, or one edit is inside the node of each anchor. Else the two
//! points are a removed point and an added point.
//!
//! [R125-5] A pair of two panic points whose MIR elements are equal is no changed panic call
//! (`AnchorSides::place_only`).
//!
//! The anchor of a point is its place. The anchor of a drop is the declaration of the local that
//! it drops (the table of the locals of the body pair), so two drops pair only when pass A pairs
//! their values. A place with no node in the tree keeps the pair of the alignment.

use crate::MirPlace;
use crate::flow::FlowGraph;
use crate::flowalign::{Linked, TableSide};
use crate::mirmap::PairMap;

/// One side of a body pair: the graph, the terminators of its points, the element table, and the
/// declaration of each local.
pub(crate) struct AnchorSide<'s> {
    pub(crate) graph: &'s FlowGraph,
    pub(crate) linked: &'s Linked,
    pub(crate) table: &'s TableSide<'s>,
    pub(crate) decls: &'s [(i64, Option<MirPlace>)],
}

impl AnchorSide<'_> {
    /// The anchor of a point: the declaration of the dropped local for a drop, else the place of
    /// the point.
    fn anchor(&self, point: usize) -> Option<MirPlace> {
        let found = &self.graph.points[point];
        let declared = (found.kind == "drop")
            .then(|| self.linked.terms.get(point).and_then(|terms| terms.first()))
            .flatten()
            .and_then(|at| Self::dropped_local(self.table.texts[*at]))
            .and_then(|local| self.decls.get(local))
            .and_then(|(_, place)| place.clone());
        declared.or_else(|| found.place().cloned())
    }

    /// The local of a drop element: `drop(_6) -> [return: bb14, unwind: bb20]` gives 6.
    fn dropped_local(text: &str) -> Option<usize> {
        let rest = text.trim_start().strip_prefix("drop(_")?;
        let digits = rest.find(|c: char| !c.is_ascii_digit()).map_or(rest, |end| &rest[..end]);
        digits.parse().ok()
    }

    /// True if the point has terminators and each element of the block of each one (the
    /// statements that make the arguments, then the terminator) has an equal partner in the
    /// alignment.
    fn same_code(&self, point: usize) -> bool {
        let table = self.table;
        let block = |term: usize| {
            let start = (0..term).rev().find(|at| table.last[*at]).map_or(0, |at| at + 1);
            start..=term
        };
        self.linked.terms.get(point).is_some_and(|terms| {
            !terms.is_empty()
                && terms
                    .iter()
                    .flat_map(|term| block(*term))
                    .all(|at| table.same.get(at).copied().unwrap_or(false))
        })
    }
}

/// The two sides of a body pair (0: old, 1: new).
pub(crate) struct AnchorSides<'s>(pub(crate) [AnchorSide<'s>; 2]);

impl AnchorSides<'_> {
    /// [R125-5] True for a pair of two panic points whose only difference is the source text:
    /// the same mark, the same callees, and an equal partner for each MIR element of the blocks
    /// of the panic calls of the two points (the message, the arguments, the callee). The panic
    /// location (the file, the line, the column) is a position, as the line of a test descriptor
    /// is: a macro call that moves, or whose compared values change, gives no changed panic call.
    /// A changed message or a changed argument of the panic call is a changed MIR element, so it
    /// stays a changed panic call.
    pub(crate) fn place_only(&self, a: usize, b: usize) -> bool {
        let [old, new] = &self.0;
        let (x, y) = (&old.graph.points[a], &new.graph.points[b]);
        x.kind == "panic" && y.kind == "panic" && x.mark == y.mark && x.calls == y.calls && old.same_code(a) && new.same_code(b)
    }
}

/// [R125-6] The check of the reason of a point pair against the edits of pass A.
pub(crate) struct Reasons<'m, 'a> {
    pub(crate) map: &'m mut PairMap<'a>,
}

impl Reasons<'_, '_> {
    /// True if the pair of the old point `a` and the new point `b` has a reason: one edit holds
    /// the two anchors, or no edit holds either one, or one edit is inside the two anchors (a
    /// changed operand of a check). A point with no anchor or no node keeps the pair.
    pub(crate) fn holds(&mut self, sides: &AnchorSides, a: usize, b: usize) -> bool {
        let (Some(old), Some(new)) = (sides.0[0].anchor(a), sides.0[1].anchor(b)) else {
            return true;
        };
        match (self.map.edits_at(0, &old), self.map.edits_at(1, &new)) {
            (Some((first, inner)), Some((second, other))) => first == second || inner.iter().any(|edit| other.contains(edit)),
            _ => true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{AnchorSide, AnchorSides};
    use crate::MirPlace;
    use crate::flow::{FlowGraph, FlowPoint};
    use crate::flowalign::{TableSide, align_with, link};

    fn at(start: usize, end: usize) -> MirPlace {
        ("src/lib.rs".to_string(), start, end)
    }

    /// A body `if x == 3 { panic!(…) }`: a branch, the panic of a macro (a constant and the call
    /// of the panic function in one block), and a return.
    const TEXT: &str = "fn _(_1: u32) -> () {\n    bb0: {\n        _2 = Eq(_1, const u32 = 3);\n        switchInt(_2) -> [0: bb2, otherwise: bb1];\n    }\n    bb1: {\n        _3 = const &str = \"too big\";\n        _4 = const fn(&str) -> ! {core::panicking::panic}(_3) -> [no return, unwind continue];\n    }\n    bb2: {\n        return;\n    }\n}\n";

    fn ranges() -> Vec<(Option<MirPlace>, Option<MirPlace>)> {
        vec![
            (Some(at(10, 16)), None),
            (Some(at(10, 16)), None),
            (None, Some(at(20, 40))),
            (None, Some(at(20, 40))),
            (Some(at(50, 50)), None),
        ]
    }

    /// The graph of [`TEXT`] with the text of the panic point.
    fn body(panic: &str) -> FlowGraph {
        let point = |kind: &str, text: &str, tokens: Option<MirPlace>, call: Option<MirPlace>| FlowPoint {
            kind: kind.into(),
            text: text.into(),
            tokens,
            call,
            ..FlowPoint::default()
        };
        let mut panic = point("panic", panic, None, Some(at(20, 40)));
        panic.calls = vec!["core::panicking::panic".into()];
        FlowGraph {
            points: vec![
                point("entry", "", Some(at(0, 50)), None),
                point("branch", "x == 3", Some(at(10, 16)), None),
                panic,
                point("return", "", Some(at(50, 50)), None),
            ],
            arrows: vec![(0, 1, String::new()), (1, 2, "true".into()), (1, 3, "false".into())],
            ..FlowGraph::default()
        }
    }

    #[test]
    fn the_local_of_a_drop_comes_from_the_text_of_its_element() {
        assert_eq!(AnchorSide::dropped_local("drop(_6) -> [return: bb14, unwind: bb20]"), Some(6));
        assert_eq!(AnchorSide::dropped_local("drop(_12)"), Some(12));
        assert_eq!(AnchorSide::dropped_local("_3 = const 1_u32"), None);
    }

    #[test]
    fn a_pair_of_two_texts_with_no_reason_is_a_removed_point_and_an_added_point() {
        let ranges = ranges();
        let same = vec![true; 5];
        let side = TableSide::new(TEXT, &ranges, &same).unwrap();
        let (old, new) = (body("panic!(\"too big\")"), body("panic!(\"too big\") "));
        let linked = [link(&old, &side), link(&new, &side)];
        let all: Vec<(usize, usize, bool)> = (0..5).map(|index| (index, index, true)).collect();
        let kept = align_with([&old, &new], [&linked[0], &linked[1]], &all, |_, _| true);
        assert!(kept.contains(&(2, 2)), "{kept:?}");
        // The negative case: no reason for the pair of the two panic points with two texts; the
        // points with equal texts keep their pairs.
        let refused = align_with([&old, &new], [&linked[0], &linked[1]], &all, |_, _| false);
        assert!(!refused.contains(&(2, 2)), "{refused:?}");
        assert!(refused.contains(&(1, 1)) && refused.contains(&(3, 3)), "{refused:?}");
        // A point with no pair of the alignment pairs with the only point of its key that has a
        // reason; with no reason it stays a removed point and an added point.
        let without: Vec<(usize, usize, bool)> = all.iter().copied().filter(|(old, _, _)| *old != 3).collect();
        let repaired = align_with([&old, &new], [&linked[0], &linked[1]], &without, |_, _| true);
        assert!(repaired.contains(&(2, 2)), "{repaired:?}");
        let alone = align_with([&old, &new], [&linked[0], &linked[1]], &without, |a, b| !(a == 2 && b == 2));
        assert!(!alone.contains(&(2, 2)), "{alone:?}");
    }

    #[test]
    fn a_panic_call_whose_only_difference_is_its_text_is_no_changed_panic_call() {
        let ranges = ranges();
        let (old, new) = (body("assert!(x != 3)"), body("assert!(x != 3, \"x\")"));
        let same = vec![true; 5];
        let side = TableSide::new(TEXT, &ranges, &same).unwrap();
        let linked = [link(&old, &side), link(&new, &side)];
        let pair = AnchorSides([
            AnchorSide {
                graph: &old,
                linked: &linked[0],
                table: &side,
                decls: &[],
            },
            AnchorSide {
                graph: &new,
                linked: &linked[1],
                table: &side,
                decls: &[],
            },
        ]);
        assert!(pair.place_only(2, 2));
        // The negative case: a changed message (an element of the block of the panic call with no
        // equal partner) is a changed panic call.
        let changed = vec![true, true, false, true, true];
        let other = TableSide::new(TEXT, &ranges, &changed).unwrap();
        let pair = AnchorSides([
            AnchorSide {
                graph: &old,
                linked: &linked[0],
                table: &side,
                decls: &[],
            },
            AnchorSide {
                graph: &new,
                linked: &linked[1],
                table: &other,
                decls: &[],
            },
        ]);
        assert!(!pair.place_only(2, 2));
    }
}
