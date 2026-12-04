use super::*;
use crate::treeimages::NodeImages;
use crate::treeorigins::{TokenOrigin, TokenOrigins};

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
    renames_by(pairs, (old, new), &[])
}

/// The bodies of one side: each name with the first and the last line of its place.
type Side<'a> = &'a [(&'a str, (usize, usize))];

/// [`renames`] with the name map of the definitions of the step (each entry `OLD → NEW`).
fn renames_by(pairs: &[PairPlaces], (old, new): (Side<'_>, Side<'_>), map: &[(&str, &str)]) -> Vec<(String, String)> {
    let (old, new) = (bodies(old, true), bodies(new, false));
    TreeBodies {
        pairs,
        old: &old,
        new: &new,
        images: &NodeImages::default(),
        origins: &TokenOrigins::default(),
        rename: |name: &str| {
            map.iter()
                .find(|(from, _)| *from == name)
                .map_or_else(|| name.to_string(), |(_, to)| (*to).to_string())
        },
    }
    .renames()
    .into_iter()
    .collect()
}

#[test]
fn two_functions_that_swap_their_names_pair_by_the_pairs_and_not_by_name() {
    // The items and a parameter inside each: the item pair shares the most lines with a body.
    // The name map of the definitions gives the two new names (R145-1), so rule 2 of R149-2
    // pairs each body with the body of its new name.
    let pairs = [pair((1, 3), (1, 3)), pair((1, 1), (1, 1)), pair((5, 7), (5, 7)), pair((9, 11), (9, 11))];
    let got = renames_by(
        &pairs,
        (
            &[("shop::first", (1, 3)), ("shop::second", (5, 7)), ("shop::run", (9, 11))],
            &[("shop::second", (1, 3)), ("shop::first", (5, 7)), ("shop::run", (9, 11))],
        ),
        &[("shop::first", "shop::second"), ("shop::second", "shop::first")],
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
fn a_removed_body_pairs_by_identity_with_a_new_body_of_its_name_in_a_different_pair() {
    // [R149-2] A statement removes `old_fn` at 1-3 (its pair has no new side); a different
    // statement adds a new `old_fn` at 20-22. Rule 2 needs no shared pair: one body.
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
    let pairs = [removed, added];
    let got = renames(&pairs, &[("shop::old_fn", (1, 3))], &[("shop::old_fn", (20, 22))]);
    assert_eq!(got, []);
    // Control: the name map gives a different old body `other` the new name `old_fn`. Two old
    // bodies have that identity, so rule 2 pairs none; rule 3 pairs `other` in its pair, and
    // the old `old_fn` is removed.
    let (old, new) = (
        bodies(&[("shop::old_fn", (1, 3)), ("shop::other", (20, 22))], true),
        bodies(&[("shop::old_fn", (20, 22))], false),
    );
    let got = TreeBodies {
        pairs: &[pair((20, 22), (20, 22)), pairs[0].clone()],
        old: &old,
        new: &new,
        images: &NodeImages::default(),
        origins: &TokenOrigins::default(),
        rename: |name: &str| name.replace("other", "old_fn"),
    }
    .renames();
    assert_eq!(
        got.into_iter().collect::<Vec<_>>(),
        [
            ("shop::old_fn".to_string(), format!("shop::old_fn{REMOVED}")),
            ("shop::other".to_string(), "shop::old_fn".to_string())
        ]
    );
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
    // [R149-2] Rule 3 counts only the bodies with no partner after the rules 1 and 2: `a` and
    // `c` pair by identity, so `b` and `d` are the only open functions of the pair.
    assert_eq!(got, [("m::b".to_string(), "m::d".to_string())]);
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
        origins: &TokenOrigins::default(),
        rename: str::to_string,
    };
    let got: Vec<(String, String)> = tree.renames().into_iter().collect();
    assert_eq!(got, [("m::a".to_string(), "m::d".to_string()), ("m::b".to_string(), "m::c".to_string())]);
    // Control: with no image map, no rule pairs them (the check reads the file, and no token of
    // a new body comes from an old token).
    let empty = NodeImages::default();
    let read = TokenOrigins {
        files: BTreeMap::from([("src/lib.rs".to_string(), Vec::new())]),
    };
    assert!(
        TreeBodies {
            images: &empty,
            origins: &read,
            ..tree
        }
        .renames()
        .is_empty()
    );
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
    // [R149-2] With no such pair, rule 2 still pairs the two bodies by their identity.
    let apart = [pair((1, 1), (20, 20)), pair((9, 9), (1, 8))];
    let got = renames(&apart, &[("depot::pick", (1, 1))], &[("depot::pick", (1, 8))]);
    assert_eq!(got, Vec::<(String, String)>::new());
    // Control: a container of two functions that swap their names is the pair of neither body.
    let swap = [pair((1, 9), (1, 9)), pair((1, 3), (1, 3)), pair((5, 7), (5, 7))];
    let got = renames_by(
        &swap,
        (&[("shop::a", (1, 3)), ("shop::b", (5, 7))], &[("shop::b", (1, 3)), ("shop::a", (5, 7))]),
        &[("shop::a", "shop::b"), ("shop::b", "shop::a")],
    );
    assert_eq!(got.len(), 2, "{got:?}");
}

/// The closures `m::f::{closure#0}` and `m::f::{closure#1}` of one side, with the owner `m::f`,
/// the byte ranges `(10, 20)` and `(30, 40)`, and a numbered path when `numbered` is true.
fn closures(old: bool, numbered: bool) -> BTreeMap<String, Body> {
    let mut made = bodies(&[("m::f", (1, 9)), ("m::f::{closure#0}", (2, 2)), ("m::f::{closure#1}", (3, 3))], old);
    for (name, range) in [("m::f", (0, 50)), ("m::f::{closure#0}", (10, 20)), ("m::f::{closure#1}", (30, 40))] {
        if let Some(body) = made.get_mut(name) {
            body.ranges = vec![("src/lib.rs".into(), range)];
            body.numbered = numbered && name != "m::f";
            body.owner = (name != "m::f").then(|| "m::f".to_string());
        }
    }
    made
}

/// The token origins of a step that swaps the places of the two closures of [`closures`].
fn swapped() -> TokenOrigins {
    let old = |start: usize, end: usize| TokenOrigin::Old {
        file: "src/lib.rs".into(),
        bytes: (start, end),
    };
    TokenOrigins {
        files: BTreeMap::from([(
            "src/lib.rs".to_string(),
            vec![((0, 2), old(0, 2)), ((10, 11), old(30, 31)), ((30, 31), old(10, 11))],
        )]),
    }
}

#[test]
fn a_closure_pairs_by_the_image_of_its_first_token_and_never_by_its_number() {
    // [R149-1] [R149-2] The step swaps the two closures of `f`: the number of the compiler of
    // each closure is now the number of the other one. The first token of each new closure comes
    // from the first token of the other old closure, so the closures swap their names.
    let (old, new, origins) = (closures(true, true), closures(false, true), swapped());
    let pairs = [pair((1, 9), (1, 9))];
    let tree = TreeBodies {
        pairs: &pairs,
        old: &old,
        new: &new,
        images: &NodeImages::default(),
        origins: &origins,
        rename: str::to_string,
    };
    let got: Vec<(String, String)> = tree.renames().into_iter().collect();
    assert_eq!(
        got,
        [
            ("m::f::{closure#0}".to_string(), "m::f::{closure#1}".to_string()),
            ("m::f::{closure#1}".to_string(), "m::f::{closure#0}".to_string()),
        ]
    );
    // Control: with no origin of the closures, the numbers do not pair them (no identity), and
    // the pair holds two closures on each side (no rule 3).
    let made = TokenOrigins {
        files: BTreeMap::from([("src/lib.rs".to_string(), vec![((0, 2), TokenOrigin::Made(1))])]),
    };
    let got: Vec<(String, String)> = TreeBodies { origins: &made, ..tree }.renames().into_iter().collect();
    assert_eq!(
        got,
        [
            ("m::f::{closure#0}".to_string(), format!("m::f::{{closure#0}}{REMOVED}")),
            ("m::f::{closure#1}".to_string(), format!("m::f::{{closure#1}}{REMOVED}")),
        ]
    );
}

#[test]
fn a_closure_with_tokens_in_the_source_pairs_by_the_image_of_its_place_in_any_owner() {
    // [R149-2] The new closures have the owner `m::g`, which is no partner of `m::f`. The place
    // of a closure with tokens in the source is unique, so the image of its first token alone
    // pairs it.
    let (mut old, origins) = (closures(true, true), swapped());
    let mut new = closures(false, true);
    for body in new.values_mut().filter(|body| body.owner.is_some()) {
        body.owner = Some("m::g".to_string());
    }
    let pairs = [pair((1, 9), (1, 9))];
    let got: Vec<(String, String)> = TreeBodies {
        pairs: &pairs,
        old: &old,
        new: &new,
        images: &NodeImages::default(),
        origins: &origins,
        rename: str::to_string,
    }
    .renames()
    .into_iter()
    .collect();
    assert_eq!(
        got,
        [
            ("m::f::{closure#0}".to_string(), "m::f::{closure#1}".to_string()),
            ("m::f::{closure#1}".to_string(), "m::f::{closure#0}".to_string()),
        ]
    );
    // Control: a macro call makes the old closures (the place is not unique), so the owner
    // decides, and `m::g` is no partner of `m::f`: no pair.
    for body in old.values_mut().filter(|body| body.owner.is_some()) {
        body.call = Some(("src/lib.rs".into(), (0, 50)));
    }
    let got: BTreeMap<String, String> = TreeBodies {
        pairs: &pairs,
        old: &old,
        new: &new,
        images: &NodeImages::default(),
        origins: &origins,
        rename: str::to_string,
    }
    .renames();
    assert!(got.keys().all(|from| got[from].ends_with(REMOVED)), "{got:?}");
}

#[test]
fn a_closure_with_no_place_pairs_as_the_one_closure_of_the_partner_of_its_owner() {
    // [R149-2] A macro call makes `f` and `g`, each with one closure; no body has a byte range.
    // The owners pair by identity; inside each pair of owners, one old and one new closure.
    let side = |old: bool| {
        let mut made = bodies(
            &[
                ("m::f", (1, 1)),
                ("m::g", (1, 1)),
                ("m::f::{closure#0}", (1, 1)),
                ("m::g::{closure#0}", (1, 1)),
            ],
            old,
        );
        for (name, owner) in [("m::f::{closure#0}", "m::f"), ("m::g::{closure#0}", "m::g")] {
            if let Some(body) = made.get_mut(name) {
                body.numbered = true;
                body.owner = Some(owner.to_string());
            }
        }
        made
    };
    let (old, new) = (side(true), side(false));
    let pairs = [pair((1, 1), (1, 1))];
    let got = TreeBodies {
        pairs: &pairs,
        old: &old,
        new: &new,
        images: &NodeImages::default(),
        origins: &TokenOrigins::default(),
        rename: str::to_string,
    }
    .renames();
    assert!(got.is_empty(), "{got:?}");
}

/// The bodies of a call of a macro with a repetition `$( … )*`: a function `m::f` and three
/// closures of `f` from one place of the definition (bytes 10-20), each with the input token of
/// its round (by `rounds`: the closure number and the start of its input token), in one call.
fn rounds(old: bool, shift: usize, call: (usize, usize), list: &[(usize, usize)]) -> BTreeMap<String, Body> {
    let mut made = bodies(&[("m::f", (1, 9))], old);
    for (number, start) in list {
        let body = Body {
            places: vec![lines(old, 1, 9)],
            krate: "m".into(),
            numbered: true,
            owner: Some("m::f".into()),
            made: Some(("src/lib.rs".into(), (10 + shift, 20 + shift))),
            call: Some(("src/lib.rs".into(), call)),
            input: Some(("src/lib.rs".into(), (*start, start + 1))),
            ..Body::default()
        };
        made.insert(format!("m::f::{{closure#{number}}}"), body);
    }
    made
}

/// The origins of a new file that is the old file with 5 bytes before it; each statement keeps
/// each token. The tokens: the place in the definition (10), the call (100-140) with three
/// input tokens (110, 120, 130), and a second call (200-210).
fn moved_down() -> TokenOrigins {
    let token = |start: usize| {
        (
            (start + 5, start + 6),
            TokenOrigin::Old {
                file: "src/lib.rs".into(),
                bytes: (start, start + 1),
            },
        )
    };
    TokenOrigins {
        files: BTreeMap::from([(
            "src/lib.rs".to_string(),
            [10, 100, 110, 120, 130, 139, 200, 209].into_iter().map(token).collect(),
        )]),
    }
}

#[test]
fn a_made_closure_pairs_by_its_call_its_place_and_the_input_token_of_its_round() {
    // [R149-3] The old closures #0, #1, #2 have the input tokens 110, 120, 130. The new closures
    // have other numbers: the input token of the round decides, never the number.
    let old = rounds(true, 0, (100, 140), &[(0, 110), (1, 120), (2, 130)]);
    let new = rounds(false, 5, (105, 145), &[(0, 135), (1, 125), (2, 115)]);
    let pairs = [pair((1, 9), (1, 9))];
    let origins = moved_down();
    let tree = TreeBodies {
        pairs: &pairs,
        old: &old,
        new: &new,
        images: &NodeImages::default(),
        origins: &origins,
        rename: str::to_string,
    };
    let got: Vec<(String, String)> = tree.renames().into_iter().collect();
    assert_eq!(
        got,
        [
            ("m::f::{closure#0}".to_string(), "m::f::{closure#2}".to_string()),
            ("m::f::{closure#2}".to_string(), "m::f::{closure#0}".to_string())
        ]
    );
    // A new call that is the image of a different old call has no partner for the closures.
    let other = rounds(false, 5, (205, 215), &[(0, 115), (1, 125), (2, 135)]);
    let got = TreeBodies { new: &other, ..tree }.renames();
    assert!(
        got.keys()
            .filter(|from| from.contains("closure"))
            .all(|from| got[from].ends_with(REMOVED)),
        "{got:?}"
    );
}

#[test]
fn made_closures_of_one_round_with_no_input_token_have_no_partner_control() {
    // [R149-3] Two closures from one place in one call, with one owner and no input token: no
    // fact of the compiler tells them apart, so they have no partner by their place.
    let strip = |mut side: BTreeMap<String, Body>| {
        for body in side.values_mut() {
            body.input = None;
        }
        side
    };
    let old = strip(rounds(true, 0, (100, 140), &[(0, 110), (1, 120)]));
    let new = strip(rounds(false, 5, (105, 145), &[(0, 115), (1, 125)]));
    let pairs = [pair((1, 9), (1, 9))];
    let origins = moved_down();
    let got = TreeBodies {
        pairs: &pairs,
        old: &old,
        new: &new,
        images: &NodeImages::default(),
        origins: &origins,
        rename: str::to_string,
    }
    .renames();
    assert_eq!(got.len(), 2, "{got:?}");
    assert!(got.values().all(|to| to.ends_with(REMOVED)), "{got:?}");
}
