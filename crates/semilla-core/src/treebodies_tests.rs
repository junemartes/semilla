use super::*;
use crate::treeimages::NodeImages;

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
        ..PairPlaces::default()
    }
}

/// The bodies of one side: a name that starts with `VALUE ` is a constant; the crate is the first
/// segment of the name, or the part before `|`.
fn bodies(list: &[(&str, (usize, usize))], old: bool) -> BTreeMap<String, Body> {
    list.iter()
        .map(|(name, (first, last))| {
            let (value, name) = name.strip_prefix("VALUE ").map_or((false, *name), |name| (true, name));
            let (krate, name) = name.split_once('|').unwrap_or((name.split("::").next().unwrap_or_default(), name));
            let body = Body {
                places: vec![lines(old, *first, *last)],
                krate: krate.to_string(),
                value,
                ..Body::default()
            };
            (name.to_string(), body)
        })
        .collect()
}

fn renames(pairs: &[PairPlaces], old: &[(&str, (usize, usize))], new: &[(&str, (usize, usize))]) -> Vec<(String, String)> {
    let (old, new) = (bodies(old, true), bodies(new, false));
    TreeBodies {
        pairs,
        old: &old,
        new: &new,
        images: &NodeImages::default(),
        rename: str::to_string,
    }
    .renames()
    .into_iter()
    .collect()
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
        ..PairPlaces::default()
    };
    let added = PairPlaces {
        statements: vec![2],
        places: vec![lines(false, 20, 22)],
        copy: false,
        ..PairPlaces::default()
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
fn the_bodies_of_one_macro_call_pair_by_identity_and_never_by_their_order() {
    // [R148-1] One pair (a macro call) holds three old bodies and three new bodies: `a` and `c`
    // keep their identity; `b` and `d` have no rule that makes them one body, so `b` is removed
    // and `d` is added.
    let pairs = [pair((1, 1), (1, 1))];
    let got = renames(
        &pairs,
        &[("m::a", (1, 1)), ("m::b", (1, 1)), ("m::c", (1, 1))],
        &[("m::a", (1, 1)), ("m::c", (1, 1)), ("m::d", (1, 1))],
    );
    assert_eq!(got, Vec::<(String, String)>::new());
    // Control: a pair that holds one old and one new body of the kind gives one body (rule (c)).
    let got = renames(
        &pairs,
        &[("m::b", (1, 1)), ("VALUE m::K", (1, 1))],
        &[("m::d", (1, 1)), ("VALUE m::K", (1, 1))],
    );
    assert_eq!(got, [("m::b".to_string(), "m::d".to_string())]);
}

#[test]
fn an_impl_item_keeps_its_identity_when_its_impl_moves_into_a_constant_block() {
    // [R148-1] A macro call holds two constants of an impl and one function of a trait impl; the
    // new side puts the impls into `const _` (a new constant body `m::_`). A constant never
    // pairs with a function, and the module path before the impl is no part of the identity.
    let pairs = [pair((1, 1), (1, 1))];
    let got = renames(
        &pairs,
        &[("VALUE m::G::A", (1, 1)), ("VALUE m::G::B", (1, 1)), ("m|<m::G as m::N>::all", (1, 1))],
        &[
            ("VALUE m::_::<impl m::G>::A", (1, 1)),
            ("VALUE m::_::<impl m::G>::B", (1, 1)),
            ("VALUE m::_", (1, 1)),
            ("m::_::<impl m::N for m::G>::all", (1, 1)),
        ],
    );
    let want = [
        ("<m::G as m::N>::all", "m::_::<impl m::N for m::G>::all"),
        ("m::G::A", "m::_::<impl m::G>::A"),
        ("m::G::B", "m::_::<impl m::G>::B"),
    ];
    assert_eq!(got, want.map(|(a, b)| (a.to_string(), b.to_string())));
}

#[test]
fn a_body_of_a_crate_that_did_not_compile_the_old_code_is_added() {
    // [R148-1] The code of the test target `a` moves into a file that the target `common` also
    // compiles: one old body, two new bodies of one name in two crates.
    let pairs = [pair((1, 9), (1, 9))];
    let got = renames(
        &pairs,
        &[("a|a::make", (2, 4))],
        &[("a|a::common::make", (2, 4)), ("common|common::make", (2, 4))],
    );
    assert_eq!(got, [("a::make".to_string(), "a::common::make".to_string())]);
}

#[test]
fn the_image_map_pairs_a_body_that_no_name_gives() {
    // [R148-1] (b) Two old functions and two new functions in one pair, with new names: the
    // image map of the library gives each old node its new node.
    use crate::treeimages::NodeAt;
    let node = |bytes: (usize, usize)| NodeAt {
        file: "src/lib.rs".into(),
        bytes,
        kind: "fn",
    };
    let images = NodeImages {
        old: vec![(node((0, 10)), Some(node((20, 30)))), (node((10, 20)), Some(node((0, 10))))],
        new: vec![node((0, 10)), node((20, 30))],
    };
    let ranged = |list: &[(&str, (usize, usize))], old: bool| {
        let mut made = bodies(&list.iter().map(|(name, _)| (*name, (1, 9))).collect::<Vec<_>>(), old);
        for (name, range) in list {
            if let Some(body) = made.get_mut(*name) {
                body.ranges = vec![("src/lib.rs".into(), *range)];
            }
        }
        made
    };
    let (old, new) = (
        ranged(&[("m::a", (2, 10)), ("m::b", (12, 20))], true),
        ranged(&[("m::c", (2, 10)), ("m::d", (22, 30))], false),
    );
    let pairs = [pair((1, 9), (1, 9))];
    let tree = TreeBodies {
        pairs: &pairs,
        old: &old,
        new: &new,
        images: &images,
        rename: str::to_string,
    };
    let got: Vec<(String, String)> = tree.renames().into_iter().collect();
    assert_eq!(got, [("m::a".to_string(), "m::d".to_string()), ("m::b".to_string(), "m::c".to_string())]);
    // Control: with no image map, no rule pairs them.
    let empty = NodeImages::default();
    assert!(TreeBodies { images: &empty, ..tree }.renames().is_empty());
}

#[test]
fn a_body_and_its_partner_get_the_same_one_of_two_nested_pairs() {
    // A doc line goes before a one-line function: the changed pair of the item (old 5, new 5-6)
    // holds the kept pair of its body (old 5, new 6). The body shares one line with each pair on
    // each side; the smaller pair by both sides is the kept pair on the two sides.
    let pairs = [pair((5, 5), (5, 6)), pair((5, 5), (6, 6))];
    let got = renames(&pairs, &[("shop::limit", (5, 5))], &[("shop::limit", (6, 6))]);
    assert_eq!(got, Vec::<(String, String)>::new());
    // Negative: with no nested pair the body still pairs by the one pair.
    let got = renames(&pairs[..1], &[("shop::limit", (5, 5))], &[("shop::limit", (6, 6))]);
    assert_eq!(got, Vec::<(String, String)>::new());
}

#[test]
fn a_moved_method_keeps_the_move_pair_over_the_impl_that_holds_it() {
    // The impl of the old side (3-8) has one line on the new side; the move pair (4-7 -> 12-15)
    // is smaller on each side of the body, so both bodies get it.
    let pairs = [
        pair((3, 8), (3, 3)),
        pair((12, 16), (7, 16)),
        pair((4, 7), (12, 15)),
        pair((5, 6), (13, 14)),
    ];
    let got = renames(&pairs, &[("shop::Cart::price", (4, 7))], &[("shop::Till::cost", (12, 15))]);
    assert_eq!(got, [("shop::Cart::price".to_string(), "shop::Till::cost".to_string())]);
}

fn copy(old: (usize, usize), new: (usize, usize)) -> PairPlaces {
    PairPlaces {
        copy: true,
        ..pair(old, new)
    }
}

#[test]
fn a_copy_never_takes_the_partner_of_its_source() {
    // `mod a` (1-8) is kept; `copy mod a to b` gives `mod b` (10-17) with a copied `fn x` (2-4 ->
    // 11-13). The old `a::x` pairs with the new `a::x` by the kept pair, and `b::x` is added.
    let pairs = [
        pair((1, 8), (1, 8)),
        copy((1, 8), (10, 17)),
        copy((2, 4), (11, 13)),
        copy((3, 3), (12, 12)),
    ];
    let got = renames(&pairs, &[("shop::a::x", (2, 4))], &[("shop::a::x", (2, 4)), ("shop::b::x", (11, 13))]);
    assert_eq!(got, Vec::<(String, String)>::new());
    // Negative: a copy whose source goes away (only the copy pair holds the old body) gives no
    // partner either: the old body is removed when a new body has its name.
    let got = renames(&pairs[1..3], &[("shop::a::x", (2, 4))], &[("shop::b::x", (11, 13))]);
    assert_eq!(got, Vec::<(String, String)>::new());
}

#[test]
fn a_one_line_function_that_grows_keeps_its_body() {
    // The function is one line in the old tree and eight lines in the new tree. A kept part of
    // its body is on its old line: on the old side alone, that smaller pair shares as many lines
    // as the pair of the function. The pair that shares the most lines with the two bodies is
    // the pair of the function, so the two bodies are one body.
    let pairs = [pair((1, 1), (1, 8)), pair((1, 1), (3, 3)), pair((3, 5), (10, 12))];
    let got = renames(
        &pairs,
        &[("depot::pick", (1, 1)), ("depot::b", (3, 5))],
        &[("depot::pick", (1, 8)), ("depot::b", (10, 12))],
    );
    assert_eq!(got, Vec::<(String, String)>::new());
    // Control: with no such pair, the old body is removed.
    let apart = [pair((1, 1), (20, 20)), pair((9, 9), (1, 8))];
    let got = renames(&apart, &[("depot::pick", (1, 1))], &[("depot::pick", (1, 8))]);
    assert_eq!(got, [("depot::pick".to_string(), format!("depot::pick{REMOVED}"))]);
    // Control: a container of two functions that swap their names is the pair of neither body.
    let swap = [pair((1, 9), (1, 9)), pair((1, 3), (1, 3)), pair((5, 7), (5, 7))];
    let got = renames(
        &swap,
        &[("shop::a", (1, 3)), ("shop::b", (5, 7))],
        &[("shop::b", (1, 3)), ("shop::a", (5, 7))],
    );
    assert_eq!(got.len(), 2, "{got:?}");
}
