use super::*;

fn lines(old: bool, first: usize, last: usize) -> Lines {
    Lines {
        old,
        file: "src/lib.rs".into(),
        first,
        last,
    }
}

fn pair(old: (usize, usize), new: (usize, usize)) -> PairPlaces {
    PairPlaces {
        statements: Vec::new(),
        places: vec![lines(true, old.0, old.1), lines(false, new.0, new.1)],
        copy: false,
    }
}

fn bodies(list: &[(&str, (usize, usize))], old: bool) -> BTreeMap<String, Vec<Lines>> {
    list.iter()
        .map(|(name, (first, last))| ((*name).to_string(), vec![lines(old, *first, *last)]))
        .collect()
}

fn renames(pairs: &[PairPlaces], old: &[(&str, (usize, usize))], new: &[(&str, (usize, usize))]) -> Vec<(String, String)> {
    let (old, new) = (bodies(old, true), bodies(new, false));
    TreeBodies { pairs, old: &old, new: &new }.renames().into_iter().collect()
}

#[test]
fn two_functions_that_swap_their_names_pair_by_the_pairs_and_not_by_name() {
    // The items and a parameter inside each: the item pair shares the most lines with a body.
    let pairs = [pair((1, 3), (1, 3)), pair((1, 1), (1, 1)), pair((5, 7), (5, 7)), pair((9, 11), (9, 11))];
    let got = renames(
        &pairs,
        &[("shop::first", (1, 3)), ("shop::second", (5, 7)), ("shop::run", (9, 11))],
        &[("shop::second", (1, 3)), ("shop::first", (5, 7)), ("shop::run", (9, 11))],
    );
    assert_eq!(
        got,
        [
            ("shop::first".to_string(), "shop::second".to_string()),
            ("shop::second".to_string(), "shop::first".to_string())
        ]
    );
}

#[test]
fn a_removed_body_does_not_pair_with_a_new_body_of_its_name() {
    // `old_fn` at 1-3 is removed (its pair has no new side); a new `old_fn` at 20-22 is added.
    let removed = PairPlaces {
        statements: vec![1],
        places: vec![lines(true, 1, 3)],
        copy: false,
    };
    let added = PairPlaces {
        statements: vec![2],
        places: vec![lines(false, 20, 22)],
        copy: false,
    };
    let got = renames(&[removed, added], &[("shop::old_fn", (1, 3))], &[("shop::old_fn", (20, 22))]);
    assert_eq!(got, [("shop::old_fn".to_string(), format!("shop::old_fn{REMOVED}"))]);
    // Negative: a body with no pair at its place keeps its name.
    assert_eq!(renames(&[], &[("shop::a", (1, 3))], &[("shop::a", (1, 3))]), []);
}

#[test]
fn a_copy_is_an_added_body_and_its_source_keeps_its_pair() {
    let kept = pair((1, 3), (1, 3));
    let copy = PairPlaces {
        copy: true,
        ..pair((1, 3), (5, 7))
    };
    let got = renames(&[copy, kept], &[("shop::a", (1, 3))], &[("shop::a", (1, 3)), ("shop::b", (5, 7))]);
    assert_eq!(got, []);
}

#[test]
fn the_bodies_of_one_macro_call_pair_by_name_first_then_in_order() {
    // One pair (a macro call) holds three old bodies and three new bodies.
    let pairs = [pair((1, 1), (1, 1))];
    let got = renames(
        &pairs,
        &[("m::a", (1, 1)), ("m::b", (1, 1)), ("m::c", (1, 1))],
        &[("m::a", (1, 1)), ("m::c", (1, 1)), ("m::d", (1, 1))],
    );
    assert_eq!(got, [("m::b".to_string(), "m::d".to_string())]);
}
