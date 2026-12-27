//! The tests of part 5l: the speed of the compare, the twin of a moved method, and the
//! cross-parent rule with a one-to-one partner.

use std::fmt::Write as _;

use crate::tests::Case;
use crate::tests_map::Tree;

/// A table of `rows` rows, each on several lines with a `,` at the end.
fn table(rows: usize) -> String {
    let body = (0..rows).fold(String::new(), |mut body, i| {
        let _ = write!(body, "    (\n        {i},\n        [{i}, {i},],\n    ),\n");
        body
    });
    format!("pub static T: &[(u32, [u32; 2])] = &[\n{body}];\n")
}

/// The walk that finds the `,` at the end of each list reads a count of elements that is
/// linear in the size of the text (part 5k asked the tree for each `,`, which reads each
/// child of its parent: a table of many rows was quadratic).
#[test]
fn the_steps_of_the_end_commas_grow_linearly_with_the_text() {
    let steps = |rows: usize| {
        let src = crate::source::Source::parse(&table(rows), semilla_syntax::lang::Lang::Rust);
        let (commas, steps) = crate::source::Source::end_commas(&src.root, &src.tokens);
        assert_eq!(commas.len(), 2 * rows + 1, "each row has two `,` at an end, and the table one");
        steps
    };
    let (small, large) = (steps(100), steps(400));
    assert!(large <= small * 5, "100 rows: {small} steps; 400 rows: {large} steps");
}

/// The `,` at the end of a list does not count in the compare, also in a large table.
#[test]
fn a_table_with_and_without_end_commas_is_equal() {
    let old: &'static str = Box::leak(table(50).into_boxed_str());
    let new: &'static str = Box::leak(table(50).replace(",],", "]").replace("),\n];", ")\n];").into_boxed_str());
    Case { old, new, intent: "" }.equal();
    // Control: a changed row differs.
    let changed: &'static str = Box::leak(table(50).replace("[7, 7,]", "[7, 8,]").into_boxed_str());
    Case {
        old,
        new: changed,
        intent: "",
    }
    .not_equal("DIFFERS");
}

/// A moved method with no twin by name (an other impl has a method of that name) that its
/// inner statements make larger: its place in the new tree is the item with the most tokens
/// in common, not a small new method with fewer tokens that only one side has (part 5k took
/// `fn n2`, and the move and the `add fn n2` "changed the same tokens").
#[test]
fn a_moved_method_that_grows_takes_its_own_place_in_the_new_tree() {
    let old = "pub struct S;\n\nimpl S {\n    pub fn a(&self) -> u8 {\n        1\n    }\n\n    pub fn b(&self) -> u8 {\n        2\n    }\n}\n\nimpl S {\n    pub fn c(&self) -> u8 {\n        3\n    }\n}\n\npub struct T;\n\nimpl T {\n    fn b(&self) -> u16 {\n        9\n    }\n}\n";
    let new = "pub struct S;\n\nimpl S {\n    pub fn a(&self) -> u8 {\n        1\n    }\n}\n\nimpl S {\n    pub fn c(&self) -> u8 {\n        3\n    }\n\n    pub fn n2(&self) -> u8 {\n        12\n    }\n\n    pub fn b(&self) -> u8 {\n        let two = 2;\n        two\n    }\n}\n\npub struct T;\n\nimpl T {\n    fn b(&self) -> u16 {\n        9\n    }\n}\n";
    let case = |intent| Case { old, new, intent };
    case("move { pub fn b(&self) -> u8 { 2 } } to after { pub fn c… } { wrap { 2 } => { let two = …; } add { two } after { 2 } }\nadd fn n2").equal();
    // Control: a place that the new tree does not have is false.
    case("move { pub fn b(&self) -> u8 { 2 } } to before { pub fn c… } { wrap { 2 } => { let two = …; } add { two } after { 2 } }\nadd fn n2")
        .not_equal("FALSE");
    // The other order of the two nodes in one gap: each takes its place in the new tree.
    let swapped = "pub struct S;\n\nimpl S {\n    pub fn a(&self) -> u8 {\n        1\n    }\n}\n\nimpl S {\n    pub fn c(&self) -> u8 {\n        3\n    }\n\n    pub fn b(&self) -> u8 {\n        let two = 2;\n        two\n    }\n\n    pub fn n2(&self) -> u8 {\n        12\n    }\n}\n\npub struct T;\n\nimpl T {\n    fn b(&self) -> u16 {\n        9\n    }\n}\n";
    Case {
        old,
        new: swapped,
        intent: "move { pub fn b(&self) -> u8 { 2 } } to after { pub fn c… } { wrap { 2 } => { let two = …; } add { two } after { 2 } }\nadd fn n2",
    }
    .equal();
}

/// N copies became one: the moved statement has its partner by the move, so the removed
/// equal statement of a different function is removed code and not the same code at a
/// different place (part 5k: COARSE).
#[test]
fn a_moved_statement_with_its_partner_is_not_paired_with_a_removed_twin() {
    let case = |intent| Tree {
        old: &[(
            "src/lib.rs",
            "pub fn a() {\n    let long_name = compute(one, two, three);\n    x(long_name);\n}\n\npub fn b() {\n    let long_name = compute(one, two, three);\n    y(long_name);\n}\n",
        )],
        new: &[(
            "src/lib.rs",
            "pub fn a() {\n    x(shared());\n}\n\npub fn b() {\n    y(shared());\n}\n\nfn shared() -> u8 {\n    let long_name = compute(one, two, three);\n    long_name\n}\n",
        )],
        intent,
    };
    let extract =
        "in fn a { move { let long_name = …; x(long_name); } => { x(shared()); } to fn shared { replace { x(long_name); } => { long_name } } }\n";
    case(Box::leak(
        format!("{extract}in fn b {{ replace {{ let long_name = compute(one, two, three); y(long_name); }} => {{ y(shared()); }} }}")
            .into_boxed_str(),
    ))
    .equal();
    let removed = Box::leak(
        format!("{extract}in fn b {{ replace {{ y(long_name); }} => {{ y(shared()); }} remove {{ let long_name = compute(one, two, three); }} }}")
            .into_boxed_str(),
    );
    case(removed).equal();
    let pairs = case(removed).pairs();
    assert!(
        pairs.contains("moved src/lib.rs:2 fn a > stmt `let long_name = compute(one …` -> src/lib.rs:10 fn shared"),
        "{pairs}"
    );
    assert!(
        pairs.contains("removed src/lib.rs:7 fn b > stmt `let long_name = compute(one …` -> -"),
        "{pairs}"
    );
}

/// A definition under two statements is the same item at a new place at each count of equal
/// partners and at each size: the answer for one `add` depends on its own code and its partner.
#[test]
fn an_equal_definition_under_two_statements_is_coarse_at_each_count_and_size() {
    let old: &'static [(&'static str, &'static str)] = &[
        ("src/lib.rs", "mod gone;\npub fn k() {}\n"),
        ("src/gone.rs", "type Pair = (u8, u16, u32);\n\npub fn g() {}\n"),
    ];
    let two: &'static [(&'static str, &'static str)] = &[
        ("src/lib.rs", "mod p;\nmod q;\npub fn k() {}\n"),
        ("src/p.rs", "pub fn p() {}\n\nmod tests {\n    type Pair = (u8, u16, u32);\n}\n"),
        ("src/q.rs", "pub fn q() {}\n\nmod tests {\n    type Pair = (u8, u16, u32);\n}\n"),
    ];
    let intent = "file \"src/lib.rs\" { remove { mod gone; } add { mod p; mod q; } }\nremove file \"src/gone.rs\"\nadd file \"src/p.rs\"\nadd file \"src/q.rs\"";
    Tree { old, new: two, intent }.not_equal("COARSE");
    let one: &'static [(&'static str, &'static str)] = &[
        ("src/lib.rs", "mod p;\nmod q;\npub fn k() {}\n"),
        ("src/p.rs", "pub fn p() {}\n\nmod tests {\n    type Pair = (u8, u16, u32);\n}\n"),
        ("src/q.rs", "pub fn q() {}\n"),
    ];
    Tree { old, new: one, intent }.not_equal("COARSE");
    let small_old: &'static [(&'static str, &'static str)] = &[
        ("src/lib.rs", "mod gone;\npub fn k() {}\n"),
        ("src/gone.rs", "type T = u8;\n\npub fn g() {}\n"),
    ];
    let small_new: &'static [(&'static str, &'static str)] = &[
        ("src/lib.rs", "mod p;\nmod q;\npub fn k() {}\n"),
        ("src/p.rs", "pub fn p() {}\n\nmod tests {\n    type T = u8;\n}\n"),
        ("src/q.rs", "pub fn q() {}\n"),
    ];
    Tree {
        old: small_old,
        new: small_new,
        intent,
    }
    .not_equal("COARSE");
}

/// The hint of a coarse unit in a different item says that a new target needs its own `add`,
/// and an `add comment` with no place gives one error (not also "`=>` expected").
#[test]
fn the_messages_name_a_new_target_and_a_missing_place() {
    let case = |intent| Case {
        old: "pub fn a() {\n    let long_name = compute(one, two, three);\n    x(long_name);\n}\n",
        new: "pub fn a() {\n    x(shared());\n}\n\nfn shared() -> u8 {\n    let long_name = compute(one, two, three);\n    long_name\n}\n",
        intent,
    };
    // A statement under two statements is a note with its two places.
    let (text, accepted) =
        case("in fn a { replace { let long_name = compute(one, two, three); x(long_name); } => { x(shared()); } }\nadd fn shared").measured();
    assert!(
        accepted && text.contains("possibly moved: old src/lib.rs:2 = new src/lib.rs:6: `let long_name"),
        "{text}"
    );
    let (text, _) = Case {
        old: "pub fn a() {}\n",
        new: "// Why.\npub fn a() {}\n",
        intent: "add comment \"// Why.\"",
    }
    .check();
    assert!(text.contains("a place expected") && !text.contains("`=>` expected"), "{text}");
}
