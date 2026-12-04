use super::*;
use crate::namerec::{Record, RecordDef};
use crate::treeimages::NodeImages;
use crate::treejudge::Lines;

/// A definition of a test record in `src/lib.rs`: the path, the kind, and the byte range of its
/// name (the place of the definition is the same range).
fn def(path: &str, kind: &str, (start, end): (i64, i64)) -> RecordDef {
    RecordDef {
        p: path.to_string(),
        n: path.rsplit("::").next().unwrap_or_default().to_string(),
        k: kind.to_string(),
        s: Some([0, start, end]),
        i: Some([0, start, end]),
        ..RecordDef::default()
    }
}

fn index(defs: Vec<RecordDef>) -> NameIndex {
    let record = Record {
        f: vec!["src/lib.rs".to_string()],
        d: defs,
        ..Record::default()
    };
    NameIndex::new([("shop.lib.aaaa", &record)])
}

/// A pair of one place on each side, with the byte ranges.
fn pair(old: (usize, usize), new: (usize, usize)) -> PairPlaces {
    let lines = |old: bool| Lines {
        old,
        file: "src/lib.rs".into(),
        first: 1,
        last: 1,
    };
    PairPlaces {
        statements: vec![1],
        places: vec![lines(true), lines(false)],
        bytes: vec![old, new],
        ..PairPlaces::default()
    }
}

fn renames(pairs: &[PairPlaces], old: Vec<RecordDef>, new: Vec<RecordDef>) -> Vec<(String, String)> {
    let (old, new) = (index(old), index(new));
    TreeDefs {
        pairs,
        old: &old,
        new: &new,
        images: &NodeImages::default(),
    }
    .renames()
    .into_iter()
    .collect()
}

fn entry(from: &str, to: &str) -> (String, String) {
    (from.to_string(), to.to_string())
}

#[test]
fn a_type_and_a_field_whose_pair_gives_a_new_name_are_entries() {
    // The pair of the type name and the pair of the field name; a kept function between them.
    let pairs = [pair((10, 15), (10, 15)), pair((20, 25), (20, 25)), pair((0, 100), (0, 100))];
    let got = renames(
        &pairs,
        vec![
            def("shop::Gauge", "struct", (10, 15)),
            def("shop::Gauge::level", "field", (20, 25)),
            def("shop::total", "function", (40, 45)),
        ],
        vec![
            def("shop::Meter", "struct", (10, 15)),
            def("shop::Meter::depth", "field", (20, 25)),
            def("shop::total", "function", (40, 45)),
        ],
    );
    assert_eq!(
        got,
        [entry("shop::Gauge", "shop::Meter"), entry("shop::Gauge.level", "shop::Meter.depth")]
    );
}

#[test]
fn a_definition_with_its_path_or_of_a_different_kind_is_no_entry() {
    // One pair holds a kept struct, a field and a method of one name, and a removed constant
    // and an added static: no two of them are one definition.
    let pairs = [pair((0, 100), (0, 100))];
    let got = renames(
        &pairs,
        vec![
            def("shop::Gauge", "struct", (10, 15)),
            def("shop::Gauge::level", "field", (20, 25)),
            def("shop::Gauge::level", "method", (30, 35)),
            def("shop::LIMIT", "constant", (40, 45)),
        ],
        vec![
            def("shop::Gauge", "struct", (10, 15)),
            def("shop::Gauge::level", "method", (30, 35)),
            def("shop::Gauge::depth", "field", (20, 25)),
            def("shop::COUNT", "static", (40, 45)),
        ],
    );
    assert_eq!(got, [entry("shop::Gauge.level", "shop::Gauge.depth")]);
}

#[test]
fn the_items_of_a_moved_module_pair_by_their_names() {
    // A module moves with two functions in the order `b`, `a` on the new side.
    let pairs = [pair((0, 100), (200, 300))];
    let got = renames(
        &pairs,
        vec![def("shop::store::a", "function", (10, 11)), def("shop::store::b", "function", (20, 21))],
        vec![def("shop::cart::b", "function", (210, 211)), def("shop::cart::a", "function", (220, 221))],
    );
    assert_eq!(got, [entry("shop::store::a", "shop::cart::a"), entry("shop::store::b", "shop::cart::b")]);
}

#[test]
fn a_definition_with_no_pair_on_the_other_side_is_no_entry() {
    // A removed function and an added function with two different pairs.
    let pairs = [pair((0, 10), (50, 60)), pair((20, 30), (70, 80))];
    let got = renames(
        &pairs,
        vec![def("shop::old", "function", (2, 5))],
        vec![def("shop::new", "function", (72, 75))],
    );
    assert!(got.is_empty(), "{got:?}");
}

#[test]
fn two_renamed_definitions_of_one_pair_do_not_pair_by_their_order() {
    // [R148-1] One pair holds two old functions and two new functions with other names: no rule
    // gives one partner, so each old function is removed and each new one is added.
    let pairs = [pair((0, 100), (0, 100))];
    let got = renames(
        &pairs,
        vec![def("shop::a", "function", (10, 11)), def("shop::b", "function", (20, 21))],
        vec![def("shop::c", "function", (10, 11)), def("shop::d", "function", (20, 21))],
    );
    assert!(got.is_empty(), "{got:?}");
    // Control: with one old and one new function, the pair gives one definition (rule (c)).
    let got = renames(
        &pairs,
        vec![def("shop::a", "function", (10, 11))],
        vec![def("shop::c", "function", (10, 11))],
    );
    assert_eq!(got, [entry("shop::a", "shop::c")]);
}
