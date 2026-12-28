//! The tests of part 5d: the speed of the matcher, the definition of the same code at a
//! different place, and the forms of a move into a new item.

use crate::pattern::{Accept, Holes, Matcher, Pattern};
use crate::source::Source;
use crate::tests::Case;

/// An impl with `count` generic methods with a `where` clause: the first two have the bound
/// `F: FnOnce`, the others `G: Fn`.
struct Depot {
    count: usize,
}

impl Depot {
    fn text(&self) -> String {
        let method = |i: usize| {
            let (letter, bound) = if i < 2 {
                ("F", "F: FnOnce(&mut V) -> T")
            } else {
                ("G", "G: Fn(&V) -> bool")
            };
            format!(
                "    pub fn m{i}<T: Clone, U, {letter}>(&mut self, key: K, f: {letter}) -> Option<(T, U)>\n    where\n        T: Default,\n        {bound},\n    {{\n        let v = self.get(key);\n        None\n    }}\n"
            )
        };
        let methods: String = (0..self.count).map(method).collect();
        format!("impl<K, V, S> Depot<K, V, S> {{\n{methods}}}\n")
    }

    /// The sites and the count of the steps of the matcher for the pattern with five runs.
    fn steps(&self) -> (usize, usize) {
        let src = Source::parse(&self.text(), semilla_syntax::lang::Lang::Rust);
        let pattern = Pattern::parse(
            "pub fn $f:ident<$..g>($..p) -> $..r where $..w F: FnOnce $..x",
            semilla_syntax::lang::Lang::Rust,
            Holes::Strict,
        )
        .unwrap_or_else(|error| panic!("{error}"));
        let mut matcher = Matcher::new(&src, &pattern, (src.tokens.toks.len(), Accept::Node));
        let sites = matcher.sites(0).len();
        (sites, matcher.steps)
    }
}

#[test]
fn the_steps_of_the_matcher_grow_linearly_with_the_scope() {
    let (sites, small) = Depot { count: 40 }.steps();
    let (more, large) = Depot { count: 160 }.steps();
    assert_eq!((sites, more), (2, 2));
    assert!(large <= small * 5, "40 methods: {small} steps; 160 methods: {large} steps");
}

const RUN_OLD: &str = "fn x() {\n    let a = depot(1, 2, 3);\n    let b = a * 3;\n    i += 1;\n    w();\n}\n\nfn y() {\n    z();\n}\n";
const RUN_NEW: &str = "fn x() {\n    w();\n}\n\nfn y() {\n    z();\n    let a = depot(1, 2, 3);\n    let b = a * 3;\n}\n";
const SHORT_NEW: &str = "fn x() {\n    let a = depot(1, 2, 3);\n    let b = a * 3;\n    w();\n}\n\nfn y() {\n    z();\n    i += 1;\n}\n";

#[test]
fn a_run_of_statements_with_enough_tokens_is_the_same_code_at_a_different_place() {
    let case = |new, intent| Case { old: RUN_OLD, new, intent };
    // Under two statements, a run of statements is a note with its two places, at each size.
    let (text, accepted) = case(
        RUN_NEW,
        "in fn x { remove { let a = depot(1, 2, 3); let b = a * 3; i += 1; } }\nin fn y { add { let a = depot(1, 2, 3); let b = a * 3; } }",
    )
    .measured();
    assert!(
        accepted && text.contains("possibly moved: old src/lib.rs:3 = new src/lib.rs:8: `let b = a * 3;`"),
        "{text}"
    );
    case(
        RUN_NEW,
        "in fn x { remove { i += 1; } }\nmove { let a = depot(1, 2, 3); let b = a * 3; } to after { z(); }",
    )
    .equal();
    case(SHORT_NEW, "in fn x { remove { i += 1; } }\nin fn y { add { i += 1; } }").equal();
}

#[test]
fn a_part_of_a_head_is_never_the_same_code_at_a_different_place() {
    Case {
        old: "trait S {\n    fn level(&self, n: u8);\n}\n\nfn other() {}\n",
        new: "trait S {\n    fn size(&self, n: u8, m: u8);\n}\n\nfn other() {}\n",
        intent: "in trait S { remove fn level\nadd { fn size(&self, n: u8, m: u8); } after { fn level(&self, n: u8); } }",
    }
    .refused("SIMILAR: the added fn size");
}

const SPLIT_OLD: &str = "pub trait A {\n    fn f(&self, n: u8) -> u8;\n    fn g(&self, n: u8) -> u8;\n}\n\npub struct X;\n\nimpl A for X {\n    fn f(&self, n: u8) -> u8 {\n        n + 1\n    }\n\n    fn g(&self, n: u8) -> u8 {\n        n + 2\n    }\n}\n";
const SPLIT_NEW: &str = "pub trait A {\n    fn f(&self, n: u8) -> u8;\n}\n\npub trait B {\n    fn g(&self, n: u8) -> u8;\n}\n\npub struct X;\n\nimpl A for X {\n    fn f(&self, n: u8) -> u8 {\n        n + 1\n    }\n}\n\nimpl B for X {\n    fn g(&self, n: u8) -> u8 {\n        n + 2\n    }\n}\n";

#[test]
fn an_item_that_goes_into_a_new_item_is_coarse_with_the_move_as_its_finer_form() {
    Case {
        old: SPLIT_OLD,
        new: SPLIT_NEW,
        intent: "in trait A { remove fn g }\nadd trait B\nin impl { A for X } { remove fn g }\nadd impl { B for X }",
    }
    .not_equal("a finer form (the check accepts it in place of statement 3):\n        move fn g to impl { B for X }");
}
