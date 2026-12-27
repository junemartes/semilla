//! The tests of part 5e: a plain comment above the first attribute, a run hole that never
//! crosses the border of a unit, and the forms of a move into a new place.

use crate::pattern::{Accept, Holes, Matcher, Pattern};
use crate::source::Source;
use crate::tests::Case;
use crate::tests_map::Tree;

/// One file in each tree, with an intent file: the pairs text.
fn pairs(old: &'static str, new: &'static str, intent: &'static str) -> String {
    Tree {
        old: Box::leak(vec![("src/lib.rs", old)].into_boxed_slice()),
        new: Box::leak(vec![("src/lib.rs", new)].into_boxed_slice()),
        intent,
    }
    .pairs()
}

const COMMENT_OLD: &str =
    "pub struct Depot {\n    size: usize,\n    // TODO: only with the feature\n    #[cfg(feature = \"gauge\")]\n    level: Option<u8>,\n}\n";
const COMMENT_NEW: &str = "pub struct Depot {\n    size: usize,\n    /// Zero when the feature is off.\n    level: u8,\n}\n";

#[test]
fn a_plain_comment_above_the_first_attribute_belongs_to_the_node() {
    let case = |new, intent| Case {
        old: COMMENT_OLD,
        new,
        intent,
    };
    case(
        COMMENT_NEW,
        "in struct Depot {\ncomment \"TODO: only with the feature\" => \"/// Zero when the feature is off.\"\nremove { #[cfg(feature = \"gauge\")] }\nreplace { level: Option<u8> } => { level: u8 }\n}",
    )
    .equal();
    // Control: the remove of the attribute alone keeps the plain comment.
    case(
        "pub struct Depot {\n    size: usize,\n    // TODO: only with the feature\n    level: Option<u8>,\n}\n",
        "in struct Depot { remove { #[cfg(feature = \"gauge\")] } }",
    )
    .equal();
    // Control: the remove of the whole field takes its plain comment.
    case(
        "pub struct Depot {\n    size: usize,\n}\n",
        "in struct Depot { remove { level: Option<u8> } }",
    )
    .equal();
}

const HOLES_OLD: &str = "impl<K: Eq, V> Depot<K, V> {\n    pub fn get<'a, Q>(&'a self, k: &Q) -> Option<&'a V>\n    where\n        K: PartialEq<Q>,\n        Q: ?Sized,\n    {\n        None\n    }\n\n    pub fn level<F>(&mut self, f: F) -> &V\n    where\n        F: FnOnce() -> V,\n    {\n        &self.v\n    }\n\n    pub fn size<'a, F>(&'a mut self, k: K, f: F) -> &'a V\n    where\n        K: Clone,\n        F: FnOnce() -> V,\n    {\n        &self.v\n    }\n}\n";
const FIVE_RUNS: &str = "pub fn $f:ident<$..g>($..p) -> $..r where $..w F: FnOnce $..x";

#[test]
fn a_run_hole_never_takes_the_body_of_one_method_and_the_head_of_the_next() {
    let new = HOLES_OLD
        .replace("    pub fn level", "    #[inline]\n    pub fn level")
        .replace("    pub fn size", "    #[inline]\n    pub fn size");
    let intent = format!(
        "in impl {{ Depot<K, V> }} {{ rewrite {{ {FIVE_RUNS} }} => {{ #[inline] pub fn $f<$..g>($..p) -> $..r where $..w F: FnOnce $..x }} }}"
    );
    let case = Case {
        old: HOLES_OLD,
        new: leak(new),
        intent: leak(intent),
    };
    let (text, accepted) = case.check();
    assert!(accepted && text.contains("rewrite: true at \"src/lib.rs\" lines 10, 17"), "{text}");
}

/// The lines of the sites of the pattern with five runs in an impl of `count` methods: the
/// methods `i` with `bound(i)` have the bound `F: FnOnce`, the others have a different
/// where clause and no `F`.
fn site_lines(count: usize, bound: fn(usize) -> bool) -> Vec<usize> {
    let method = |i: usize| {
        let clause = if bound(i) { "F: FnOnce() -> V" } else { "K: Clone" };
        format!("    pub fn m{i}<'a, F>(&'a mut self, f: F) -> &'a V\n    where\n        {clause},\n    {{\n        &self.v\n    }}\n")
    };
    let methods: String = (0..count).map(method).collect();
    let src = Source::parse(&format!("impl<K, V> Depot<K, V> {{\n{methods}}}\n"), semilla_syntax::lang::Lang::Rust);
    let pattern = Pattern::parse(FIVE_RUNS, semilla_syntax::lang::Lang::Rust, Holes::Strict).unwrap_or_else(|error| panic!("{error}"));
    let mut matcher = Matcher::new(&src, &pattern, (src.tokens.toks.len(), Accept::Node));
    let sites = matcher.sites(0);
    sites.iter().map(|site| src.tokens.line(src.tokens.toks[site.lo].start)).collect()
}

#[test]
fn the_pattern_with_five_runs_fits_each_method_with_the_bound_and_no_other() {
    let bound = |i: usize| i % 8 == 3 && i < 96;
    let wanted: Vec<usize> = (0..100).filter(|i| bound(*i)).map(|i| 2 + 6 * i).collect();
    assert_eq!(wanted.len(), 12);
    assert_eq!(site_lines(100, bound), wanted);
    assert_eq!(site_lines(3, |i| i > 0), vec![8, 14]);
}

/// A text that lives as long as the test, for a `Case`.
fn leak(text: String) -> &'static str {
    Box::leak(text.into_boxed_str())
}

const SPLIT_OLD: &str = "pub trait A {\n    fn f(&self, n: u8) -> u8;\n    fn g(&self, n: u8) -> u8;\n}\n\npub struct X;\n\nimpl A for X {\n    fn f(&self, n: u8) -> u8 {\n        n + 1\n    }\n\n    fn g(&self, n: u8) -> u8 {\n        n + 2\n    }\n}\n";
const SPLIT_NEW: &str = "pub trait A {\n    fn f(&self, n: u8) -> u8;\n}\n\npub trait B {\n    fn g(&self, n: u8) -> u8;\n}\n\npub struct X;\n\nimpl A for X {\n    fn f(&self, n: u8) -> u8 {\n        n + 1\n    }\n}\n\nimpl B for X {\n    fn g(&self, n: u8) -> u8 {\n        n + 2\n    }\n}\n";
const SPLIT_MOVES: &str =
    "in trait A { move fn g to trait B }\nadd trait B\nin impl { A for X } { move fn g to impl { B for X } }\nadd impl { B for X }";

#[test]
fn a_move_goes_into_an_item_that_a_different_statement_adds() {
    let case = |new, intent| Case { old: SPLIT_OLD, new, intent };
    case(SPLIT_NEW, SPLIT_MOVES).equal();
    let text = pairs(SPLIT_OLD, SPLIT_NEW, SPLIT_MOVES);
    assert!(
        text.contains("  moved src/lib.rs:3 trait A > fn g -> src/lib.rs:6 trait B > fn g by 1"),
        "{text}"
    );
    assert!(
        text.contains("  moved src/lib.rs:13-15 impl A for X > fn g -> src/lib.rs:18-20 impl B for X > fn g by 3"),
        "{text}"
    );
    // Control: with no add of the target, the move is false.
    case(
        SPLIT_NEW,
        "in trait A { move fn g to trait B }\nin impl { A for X } { move fn g to impl { B for X } }\nadd impl { B for X }",
    )
    .not_equal("no statement adds trait B; write `add trait B`");
    // An inner statement changes the moved method in the new impl.
    case(
        leak(SPLIT_NEW.replace("n + 2", "n + 3")),
        "in trait A { move fn g to trait B }\nadd trait B\nin impl { A for X } { move fn g to impl { B for X } { replace { n + 2 } => { n + 3 } } }\nadd impl { B for X }",
    )
    .equal();
    // Control: with no inner statement, the changed method differs.
    case(leak(SPLIT_NEW.replace("n + 2", "n + 3")), SPLIT_MOVES).not_equal("DIFFERS");
    // The move form with a pattern.
    case(
        SPLIT_NEW,
        "in trait A { move { fn g(&self, n: u8) -> u8; } to trait B }\nadd trait B\nin impl { A for X } { move fn g to impl { B for X } }\nadd impl { B for X }",
    )
    .equal();
}

#[test]
fn a_move_goes_into_a_new_module_and_into_an_old_trait_as_a_default_method() {
    Case {
        old: "fn a() {}\n\nfn g() -> u8 {\n    1\n}\n",
        new: "fn a() {}\n\nmod m {\n    fn g() -> u8 {\n        1\n    }\n}\n",
        intent: "move fn g to mod m\nadd mod m",
    }
    .equal();
    // A method of one of two equal impls goes into the trait; the other one goes away.
    Case {
        old: "pub trait T {\n    fn f(&self) -> u8;\n    fn g(&self) -> u8;\n}\n\nimpl T for X {\n    fn f(&self) -> u8 {\n        0\n    }\n\n    fn g(&self) -> u8 {\n        1\n    }\n}\n\nimpl T for Y {\n    fn f(&self) -> u8 {\n        2\n    }\n\n    fn g(&self) -> u8 {\n        1\n    }\n}\n",
        new: "pub trait T {\n    fn f(&self) -> u8;\n    fn g(&self) -> u8 {\n        1\n    }\n}\n\nimpl T for X {\n    fn f(&self) -> u8 {\n        0\n    }\n}\n\nimpl T for Y {\n    fn f(&self) -> u8 {\n        2\n    }\n}\n",
        intent: "in trait T { remove { fn g(&self) -> u8; } }\nin impl { T for X } { move fn g to trait T }\nin impl { T for Y } { remove fn g }",
    }
    .equal();
}

#[test]
fn the_target_of_a_move_with_twins_is_named_with_its_scope() {
    let case = |intent| Case {
        old: "pub struct S;\n\nimpl S {\n    fn g() {}\n}\n\nmod m {\n    pub struct S;\n}\n",
        new: "pub struct S;\n\nimpl S {}\n\nmod m {\n    pub struct S;\n\n    impl S {\n        fn g() {}\n    }\n}\n",
        intent,
    };
    case("in impl { S } { move fn g to impl { S } in mod m }\nin mod m { add impl { S } }").equal();
    case("in impl { S } { move fn g to impl { S } }\nin mod m { add impl { S } }")
        .not_equal("the new tree has 2 items `impl { S }`; one is needed: name its scope with `in KIND NAME` or `in file \"P\"` after the target");
}

#[test]
fn a_constant_that_goes_into_a_different_function_is_coarse_with_the_move_as_its_finer_form() {
    let case = |intent| Case {
        old: "fn a() -> u8 {\n    const C: u8 = 7;\n    C + 1\n}\n\nfn b() -> u8 {\n    2\n}\n",
        new: "fn a() -> u8 {\n    C2 + 1\n}\n\nfn b() -> u8 {\n    const C: u8 = 7;\n    2\n}\n",
        intent,
    };
    case("in fn a { remove { const C: u8 = 7; } replace { C + 1 } => { C2 + 1 } }\nin fn b { add { const C: u8 = 7; } }")
        .not_equal("a finer form (the check accepts it in place of statement 1, and with no statement 3):\n        move const C to fn b");
    case("in fn a { move const C to fn b replace { C + 1 } => { C2 + 1 } }").equal();
}

const MOVED_OLD: &[(&str, &str)] = &[(
    "src/lib.rs",
    "struct Gauge;\n\nimpl Gauge {\n    fn level(&self) -> usize { 0 }\n}\n\nstruct Depot;\n\nimpl Depot {\n    fn level(&self) -> usize { 0 }\n}\n",
)];
const MOVED_NEW: &[(&str, &str)] = &[
    (
        "src/lib.rs",
        "mod depot;\n\nstruct Gauge;\n\nimpl Gauge {\n    fn level(&self) -> usize { 0 }\n}\n\nstruct Depot;\n",
    ),
    (
        "src/depot.rs",
        "impl Depot {\n    fn level(&self) -> usize { 0 }\n\n    fn size(&self) -> usize { 1 }\n}\n",
    ),
];
const MOVED_IMPL: &str = "file \"src/lib.rs\" { add { mod depot; } move { impl Depot { … } } to file \"src/depot.rs\" at end }\n";

#[test]
fn a_statement_names_a_moved_node_by_its_new_place() {
    let tree = |more: &str| Tree {
        old: MOVED_OLD,
        new: MOVED_NEW,
        intent: Box::leak(format!("{MOVED_IMPL}{more}").into_boxed_str()),
    };
    for more in [
        "file \"src/depot.rs\" { add fn size }",
        "file \"src/depot.rs\" { in impl { Depot } { add fn size } }",
        "file \"src/depot.rs\" { add { fn size(&self) -> usize { 1 } } after { fn level(&self) -> usize { 0 } } }",
    ] {
        let (text, accepted) = tree(more).check();
        assert!(accepted, "{more}:\n{text}");
    }
    // Control: the anchor must fit the moved code.
    let (text, accepted) = tree("file \"src/depot.rs\" { add { fn size(&self) -> usize { 1 } } after { fn other() {} } }").check();
    assert!(
        !accepted && text.contains("add: FALSE: the place `after { … }` of line 2: the pattern fits no site in lines 9-11"),
        "{text}"
    );
}

#[test]
fn a_new_item_goes_between_two_runs_that_move_into_a_new_file() {
    let tree = |more: &'static str| {
        Tree {
        old: &[("src/lib.rs", "pub struct A;\n\nimpl A {\n    fn a() {}\n}\n\npub struct B;\n\nimpl B {\n    fn b() {}\n}\n")],
        new: &[("src/lib.rs", "mod depot;\n\npub struct A;\n\npub struct B;\n"), ("src/depot.rs", "use crate::{A, B};\n\nimpl A {\n    fn a() {}\n}\n\nfn mid() {}\n\nimpl B {\n    fn b() {}\n}\n")],
        intent: Box::leak(format!("file \"src/lib.rs\" {{ add {{ mod depot; }} move {{ impl A {{ … }} }} to file \"src/depot.rs\" at end move {{ impl B {{ … }} }} to file \"src/depot.rs\" at end }}\nfile \"src/depot.rs\" {{ add {{ use crate::{{A, B}}; }} {more} }}").into_boxed_str()),
    }
    };
    for more in ["add fn mid", "add { fn mid() {} } after { impl A { … } }"] {
        let (text, accepted) = tree(more).check();
        assert!(accepted, "{more}:\n{text}");
    }
}

const WRAP_OLD: &str = "fn f(c: bool) {\n    a();\n    let x = g(1, 2);\n    h(x);\n}\n";
const WRAP_NEW: &str = "fn f(c: bool) {\n    a();\n    if c {\n        let x = g(1, 2);\n        h(x);\n    }\n}\n";

#[test]
fn a_wrap_puts_old_code_unchanged_into_a_new_block_and_pairs_it_as_moved_by_the_wrap() {
    let case = |new, intent| Case { old: WRAP_OLD, new, intent };
    case(WRAP_NEW, "wrap { let x = g(1, 2); h(x); } => { if c { … } }").equal();
    let text = pairs(WRAP_OLD, WRAP_NEW, "wrap { let x = g(1, 2); h(x); } => { if c { … } }");
    assert!(
        text.contains(
            "    moved src/lib.rs:3 fn f > stmt `let x = g(1 …` -> src/lib.rs:4 fn f > expr `if c { let x = …` > stmt `let x = g(1 …` by 1"
        ),
        "{text}"
    );
    // An inner statement changes the wrapped code; with no inner statement the file differs.
    let changed = leak(WRAP_NEW.replace("h(x)", "k(x)"));
    case(
        changed,
        "wrap { let x = g(1, 2); h(x); } => { if c { … } } { replace { h(x) } => { k(x) } }",
    )
    .equal();
    case(changed, "wrap { let x = g(1, 2); h(x); } => { if c { … } }").not_equal("DIFFERS");
    // A NEW with no `…` is false.
    case(WRAP_NEW, "wrap { let x = g(1, 2); h(x); } => { if c { } }").not_equal("needs one `…`");
    // An expression goes into a call.
    Case {
        old: "fn f() -> Option<u8> {\n    g(1)\n}\n",
        new: "fn f() -> Option<u8> {\n    Some(g(1))\n}\n",
        intent: "wrap { g(1) } => { Some(…) }",
    }
    .equal();
}
