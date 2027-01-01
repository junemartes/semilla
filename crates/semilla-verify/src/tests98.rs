//! Unit tests of design 98: the control-flow map (L2).

use super::*;
use crate::flow::{FlowGraph, FlowPoint, FlowResult, diff_pairs, graph_diff};
use crate::flowalign::{TableSide, align_with, entries_only, identity, link};

fn at(start: usize, end: usize) -> MirPlace {
    ("src/lib.rs".to_string(), start, end)
}

fn point(kind: &str, text: &str, place: Option<MirPlace>) -> FlowPoint {
    FlowPoint {
        kind: kind.into(),
        text: text.into(),
        tokens: place,
        ..FlowPoint::default()
    }
}

fn graph(points: Vec<FlowPoint>, arrows: &[(usize, usize, &str)]) -> FlowGraph {
    FlowGraph {
        points,
        arrows: arrows.iter().map(|(a, b, label)| (*a, *b, label.to_string())).collect(),
        ..FlowGraph::default()
    }
}

/// The canonical text of a body `if x > 3 { g(x) } else { f(x) }`: a branch, two calls, and a
/// return, with the range of each element.
const TEXT: &str = "fn _(_1: u32) -> u32 {\n    let _0: u32;\n    let _2: bool;\n    bb0: {\n        _2 = Gt(_1, const u32 = 3);\n        switchInt(_2) -> [0: bb1, otherwise: bb2];\n    }\n    bb1: {\n        _0 = const fn(u32) -> u32 {demo::f}(_1) -> [return: bb3, unwind continue];\n    }\n    bb2: {\n        _0 = const fn(u32) -> u32 {demo::g}(_1) -> [return: bb3, unwind continue];\n    }\n    bb3: {\n        return;\n    }\n}\n";

fn ranges() -> Vec<(Option<MirPlace>, Option<MirPlace>)> {
    vec![
        (Some(at(10, 15)), None),
        (Some(at(10, 15)), None),
        (Some(at(20, 24)), None),
        (Some(at(30, 34)), None),
        (Some(at(40, 40)), None),
    ]
}

/// The graph of [`TEXT`]: entry, branch, the call of `f`, the call of `g`, return.
fn body() -> FlowGraph {
    graph(
        vec![
            point("entry", "", Some(at(0, 40))),
            point("branch", "x > 3", Some(at(10, 15))),
            point("call", "demo::f", Some(at(20, 24))),
            point("call", "demo::g", Some(at(30, 34))),
            point("return", "", Some(at(40, 40))),
        ],
        &[(0, 1, ""), (1, 2, "false"), (1, 3, "true"), (2, 4, "return"), (3, 4, "return")],
    )
}

// rule+ R98.1-1
// rule- R98.1-1
#[test]
fn the_points_pair_through_the_pairs_of_the_alignment() {
    let ranges = ranges();
    let same = vec![true; 5];
    let side = TableSide::new(TEXT, &ranges, &same).unwrap();
    let linked = link(&body(), &side);
    // Each point of one terminator has its terminator; the branch has its condition too.
    assert_eq!(linked.terms, vec![vec![], vec![1], vec![2], vec![3], vec![4]]);
    assert_eq!(linked.elements[1], vec![0, 1]);
    let all: Vec<(usize, usize, bool)> = (0..5).map(|index| (index, index, true)).collect();
    assert_eq!(
        align_with([&body(), &body()], [&linked, &linked], &all, |_, _| false),
        vec![(0, 0), (1, 1), (2, 2), (3, 3), (4, 4)]
    );
    // The negative cases: two calls with equal texts whose elements the alignment does not pair
    // are a removed point and an added point (no pair by the text, as R60.3-2 did); a pair of
    // elements of two points of two kinds pairs no point.
    let without: Vec<(usize, usize, bool)> = all.iter().copied().filter(|(old, _, _)| *old != 2).collect();
    let pairs = align_with([&body(), &body()], [&linked, &linked], &without, |_, _| false);
    assert!(!pairs.contains(&(2, 2)), "{pairs:?}");
    let found = diff_pairs(&body(), &body(), &pairs);
    assert_eq!((found.removed.clone(), found.added.clone()), (vec![2], vec![2]));
    let crossed: Vec<(usize, usize, bool)> = vec![(1, 2, false), (0, 0, true), (4, 4, true)];
    let pairs = align_with([&body(), &body()], [&linked, &linked], &crossed, |_, _| false);
    assert!(!pairs.iter().any(|(a, _)| *a == 1), "{pairs:?}");
    // The diff never pairs two points of two kinds, also when a pair is given.
    let mut panic = body();
    panic.points[2].kind = "panic".into();
    let found = diff_pairs(&body(), &panic, &[(0, 0), (2, 2)]);
    assert_eq!(
        (found.removed.contains(&2), found.added.contains(&2), found.pairs.contains(&(2, 2))),
        (true, true, false)
    );
}

// rule+ R98.1-2
// rule- R98.1-2
#[test]
fn an_equal_mir_pairs_by_the_index_and_no_table_pairs_the_entries_only() {
    let old = body();
    let mut new = body();
    new.points[1].text = "level > 3".into();
    // An equal MIR text: the identity; a renamed text is a changed point (R98.6-2).
    assert_eq!(identity(&old, &new), Some((0..5).map(|index| (index, index)).collect()));
    let equal = BodyStatus::Equal {
        level: "n0".into(),
        proof: Vec::new(),
    };
    let (found, cause) = graph_diff(&old, &new, &[], &equal, None);
    assert_eq!(
        (found.changed.clone(), found.result(), cause),
        (vec![(1, 1)], FlowResult::SameStructure, None)
    );
    // A new label of an arrow (a renamed variant) keeps the identity: the arrow is not shared.
    let mut label = body();
    label.arrows[1].2 = "otherwise".into();
    assert!(identity(&old, &label).is_some());
    // The negative cases: two structures with an equal MIR, and a changed body with no table:
    // only the entries pair, and the cause says so.
    let mut other = body();
    other.arrows.push((1, 4, "otherwise".into()));
    assert_eq!(identity(&old, &other), None);
    assert_eq!(entries_only(&old, &other), vec![(0, 0)]);
    // A changed body with no table and one structure pairs by the index too; with two
    // structures, only the entries pair, and the cause says so.
    let (found, cause) = graph_diff(&old, &new, &[], &BodyStatus::Different { cfg_changed: false }, None);
    assert_eq!((found.result(), cause), (FlowResult::SameStructure, None));
    let (found, cause) = graph_diff(&old, &other, &[], &BodyStatus::Different { cfg_changed: false }, None);
    assert_eq!(found.result(), FlowResult::Changes);
    assert!(cause.is_some_and(|cause| cause.contains("no element table, and the two graphs have two structures (R98.1-2)")));
    // Two tables (two configurations with two texts): the table that fits the two graphs.
    let fits = MirTable {
        texts: [TEXT.into(), TEXT.into()],
        ranges: [ranges(), ranges()],
        pairs: (0..5).map(|index| (index, index, true)).collect(),
        decls: [Vec::new(), Vec::new()],
        same: [vec![true; 5], vec![true; 5]],
        moved: Vec::new(),
    };
    let mut other_ranges = ranges();
    other_ranges[2] = (Some(at(90, 94)), None);
    other_ranges[3] = (Some(at(95, 99)), None);
    let poor = MirTable {
        ranges: [other_ranges.clone(), other_ranges],
        ..fits.clone()
    };
    let (found, cause) = graph_diff(
        &old,
        &body(),
        &[std::sync::Arc::new(poor), std::sync::Arc::new(fits)],
        &BodyStatus::Different { cfg_changed: false },
        None,
    );
    assert_eq!((found.pairs.len(), found.result(), cause), (5, FlowResult::Same, None));
}

// rule+ R98.6-2
// rule- R98.6-2
#[test]
fn a_changed_text_is_a_changed_point_also_with_equal_elements() {
    let table = MirTable {
        texts: [TEXT.into(), TEXT.into()],
        ranges: [ranges(), ranges()],
        pairs: (0..5).map(|index| (index, index, true)).collect(),
        decls: [Vec::new(), Vec::new()],
        same: [vec![true; 5], vec![true; 5]],
        moved: Vec::new(),
    };
    let old = body();
    let mut new = body();
    new.points[1].text = "level > 3".into();
    let status = BodyStatus::Different { cfg_changed: false };
    // The elements of the branch are equal (a renamed local, or a changed operand value that an
    // element with no point computes): the changed text is a changed point; a same-code entry
    // explains it (R98.6-1).
    let (found, ..) = graph_diff(&old, &new, &[std::sync::Arc::new(table.clone())], &status, None);
    assert_eq!((found.changed.clone(), found.result()), (vec![(1, 1)], FlowResult::SameStructure));
    // The negative case: an equal text with equal elements is no change.
    let (found, ..) = graph_diff(&old, &body(), &[std::sync::Arc::new(table)], &status, None);
    assert_eq!((found.changed.clone(), found.result()), (Vec::new(), FlowResult::Same));
}
