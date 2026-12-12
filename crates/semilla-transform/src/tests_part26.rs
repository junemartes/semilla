//! The tests of a moved node whose first token an inner statement writes, of the visibility of
//! a field, and of a comment that moves and changes.

use std::collections::BTreeMap;

use crate::files::Files;
use crate::mapping::{Mapping, Verdict};

/// Two trees with one file `src/lib.rs`.
struct Lib {
    old: Files,
    new: Files,
}

impl Lib {
    fn of(old: &str, new: &str) -> Lib {
        let files = |text: &str| Files::from_texts(BTreeMap::from([("src/lib.rs".to_string(), text.to_string())]));
        Lib {
            old: files(old),
            new: files(new),
        }
    }

    fn verdict<'a>(&'a self, text: &'a str) -> Verdict<'a> {
        Mapping {
            old: &self.old,
            new: &self.new,
            text,
        }
        .check()
    }

    /// The text of the pairs of an accepted file whose origin properties hold.
    fn pairs(&self, text: &str) -> String {
        let verdict = self.verdict(text);
        assert!(verdict.accepted(), "{}", verdict.report());
        let properties = verdict.origin_properties().expect("an accepted file has origins");
        assert!(properties.node_images.is_ok(), "{}", properties.line());
        verdict.pairs_text().unwrap_or_default()
    }

    /// The report of a check.
    fn report(&self, text: &str) -> String {
        self.verdict(text).report().to_string()
    }
}

const ORIGIN_OLD: &str = "pub fn f(a: Option<u8>, b: Option<u8>) -> Option<u8> {
    let owner = a.map(|x| x + 1);
    owner.or(b).or_else(|| None)
}
";

#[test]
fn a_moved_node_whose_first_token_an_inner_statement_writes_keeps_its_pair() {
    let lib = Lib::of(
        ORIGIN_OLD,
        "pub fn f(a: Option<u8>, b: Option<u8>) -> Option<u8> {
    let owner = a.map(|x| x + 1);
    let extract = owner.filter(|x| *x > 2);
    let origin = extract.or(b).or_else(|| None);
    origin
}
",
    );
    let pairs = lib.pairs(
        "in fn f {
            add { let extract = owner.filter(|x| *x > 2); } after { let owner = a.map(|x| x + 1); }
            move { owner.or(b).or_else(|| None) } => { origin } to let origin {
                replace { owner } => { extract }
            }
        }",
    );
    assert!(
        pairs.contains("moved and changed src/lib.rs:3 fn f > expr `owner.or(b) …` -> src/lib.rs:4"),
        "{pairs}"
    );
    assert!(!pairs.contains("removed"), "{pairs}");
}

#[test]
fn a_moved_node_whose_inner_statement_writes_a_later_token_keeps_its_pair() {
    let lib = Lib::of(
        ORIGIN_OLD,
        "pub fn f(a: Option<u8>, b: Option<u8>) -> Option<u8> {
    let owner = a.map(|x| x + 1);
    let origin = owner.or(b).or_else(|| Some(1));
    origin
}
",
    );
    let pairs = lib.pairs(
        "in fn f {
            move { owner.or(b).or_else(|| None) } => { origin } to let origin {
                replace { None } => { Some(1) }
            }
        }",
    );
    assert!(
        pairs.contains("moved and changed src/lib.rs:3 fn f > expr `owner.or(b) …` -> src/lib.rs:3"),
        "{pairs}"
    );
}

#[test]
fn a_node_whose_head_goes_while_a_move_takes_one_child_stays_removed() {
    let lib = Lib::of(
        "pub fn f(c: bool) {\n    if c {\n        a();\n        d();\n    }\n    b();\n}\n",
        "pub fn f(c: bool) {\n    a();\n    b();\n}\n",
    );
    let pairs = lib.pairs("in fn f { move { a(); } to before { if c { … } } remove { if c { … } } }");
    assert!(pairs.contains("removed src/lib.rs:2-5 fn f > stmt `if c {"), "{pairs}");
    assert!(pairs.contains("> stmt `a();` -> src/lib.rs:2 fn f > stmt `a();` by 1"), "{pairs}");
}

const FIELD_OLD: &str = "pub struct Pairs {
    /// The records.
    pub(crate) records: Vec<u8>,
    /// The moves.
    file_moves: Vec<usize>,
}

pub struct Other {
    file_moves: Vec<usize>,
}

pub enum E {
    A { file_moves: u8 },
    B(u8, u16),
}
";

/// The old tree of the fields with one change.
fn field_lib(from: &str, to: &str) -> Lib {
    Lib::of(FIELD_OLD, &FIELD_OLD.replacen(from, to, 1))
}

#[test]
fn the_visibility_of_a_field_is_a_part_of_its_head() {
    let lib = field_lib(
        "    file_moves: Vec<usize>,\n}\n\npub struct Other",
        "    pub(crate) file_moves: Vec<usize>,\n}\n\npub struct Other",
    );
    let pairs = lib.pairs("in struct Pairs { add { pub(crate) } before { file_moves: Vec<usize> } }");
    assert!(
        pairs.contains("changed src/lib.rs:4-5 struct Pairs > field `/// The moves. file_moves"),
        "{pairs}"
    );
    // Control: with no scope, the anchor fits the field of `Other` too.
    let report = lib.report("add { pub(crate) } before { file_moves: Vec<usize> }");
    assert!(report.contains("the pattern of line 1 fits 2 sites"), "{report}");
    // Control: the equal visibility of `records` is no site, so the pattern alone names one.
    let report = lib.report("add { pub(crate) }");
    assert!(report.contains("result: EQUAL"), "{report}");
}

#[test]
fn the_visibility_of_a_variant_field_and_of_a_tuple_field_is_a_part_of_its_head() {
    let lib = field_lib("A { file_moves: u8 }", "A { pub file_moves: u8 }");
    let report = lib.report("add { pub } before { file_moves: u8 }");
    assert!(report.contains("result: EQUAL"), "{report}");
    let lib = field_lib("B(u8, u16)", "B(u8, pub u16)");
    let report = lib.report("in enum E { add { pub } before { u16 } }");
    assert!(report.contains("result: EQUAL"), "{report}");
    // Control: a removed visibility of a field is named by its field too.
    let lib = field_lib("pub(crate) records", "records");
    let report = lib.report("remove { pub(crate) }");
    assert!(report.contains("result: EQUAL"), "{report}");
}

const STAY_OLD: &str = "pub fn f(a: u8) -> u8 {\n    // The rule of tag.\n    let same = a + 1;\n    let work = a * 2;\n    work + same\n}\n";
const STAY_NEW: &str = "pub fn f(a: u8) -> u8 {\n    // The rule of tag, R1.\n    let work = a * 2;\n    work\n}\n";

#[test]
fn a_remove_that_keeps_the_comment_above_its_node_leaves_it_for_the_next_node() {
    let lib = Lib::of(STAY_OLD, STAY_NEW);
    let pairs = lib.pairs(r#"in fn f { remove { let same = …; } keep comment replace { work + same } => { work } text "tag." => "tag, R1." }"#);
    assert!(pairs.contains("removed src/lib.rs:3 fn f > stmt `let same"), "{pairs}");
    assert!(pairs.contains("changed (in parts) src/lib.rs:4 fn f > stmt `let work"), "{pairs}");
    // Control: a plain `remove` takes the comment, so the `text` has no site.
    let report = lib.report(r#"in fn f { remove { let same = …; } replace { work + same } => { work } text "tag." => "tag, R1." }"#);
    assert!(report.contains("text: FALSE: no site has an effect"), "{report}");
    // Control: `keep comment` with no comment above the node is false.
    let report = lib.report(
        r#"in fn f { remove { let same = …; } replace { work + same } => { work } text "tag." => "tag, R1." remove { let work = …; } keep comment }"#,
    );
    assert!(report.contains("`keep comment`: no plain comment"), "{report}");
}

#[test]
fn a_moved_comment_takes_inner_statements_that_change_its_text() {
    let lib = Lib::of(STAY_OLD, STAY_NEW);
    let pairs = lib.pairs(
        r#"in fn f {
            remove { let same = …; }
            replace { work + same } => { work }
            move comment "rule of tag" to before { let work = … ; } { text "tag." => "tag, R1." }
        }"#,
    );
    assert!(!pairs.contains("added"), "{pairs}");
    let lib = Lib::of(
        "pub fn f() {\n    a();\n    b();\n    // Step two.\n    d();\n}\n",
        "pub fn f() {\n    a();\n    // Step two is last.\n    b();\n    d();\n}\n",
    );
    lib.pairs(r#"in fn f { move comment "two" to before { b(); } { comment "// Step two." => "// Step two is last." } }"#);
    // Control: an inner statement with no site is false, and the result keeps the old text.
    let report = lib.report(r#"in fn f { move comment "two" to before { b(); } { text "none" => "x" } }"#);
    assert!(report.contains("text: FALSE: no comment"), "{report}");
    // Control: with no inner statement, the moved comment keeps its old text.
    let report = lib.report(r#"in fn f { move comment "two" to before { b(); } }"#);
    assert!(report.contains("DIFFERS"), "{report}");
}

#[test]
fn a_comment_that_moves_with_wrapped_code_takes_a_text_statement() {
    let lib = Lib::of(
        "pub fn f(c: bool) {\n    // Step one.\n    a();\n    b();\n}\n",
        "pub fn f(c: bool) {\n    if c {\n        // Step one, R1.\n        a();\n    }\n    b();\n}\n",
    );
    lib.pairs(r#"in fn f { wrap { a(); } => { if c { … } } text "one." => "one, R1." }"#);
}

#[test]
fn a_plain_comment_that_moves_becomes_the_doc_of_the_next_item_in_one_statement() {
    let lib = Lib::of("// The count.\nfn a() {}\n\nfn b() {}\n", "fn a() {}\n\n/// The count.\nfn b() {}\n");
    lib.pairs(r#"move comment "The count." to before { fn b() {} } { comment "// The count." => "/// The count." }"#);
}

#[test]
fn a_comment_that_a_move_comment_keeps_at_its_line_is_no_changed_line() {
    let lib = Lib::of(
        "pub fn price(x: u32) -> u32 {\n    // First get the tax.\n    let tax = x / 10;\n    let fee = x / 4;\n    x + tax + fee\n}\n",
        "pub fn price(x: u32) -> u32 {\n    // First get the tax.\n    let fee = x / 8;\n    let tax = x / 10;\n    x + tax + fee\n}\n",
    );
    let statements = [
        "move { let tax = x / 10; } to after { let fee = x / 4; }",
        "replace { x / 4 } => { x / 8 }",
        r#"move comment "First get the tax." to before { let fee = x / 4; }"#,
    ];
    // The control is the reverse order of the two `move` statements.
    for order in [[0, 1, 2], [2, 1, 0]] {
        let text = order.iter().map(|i| statements[*i]).collect::<Vec<_>>().join("\n");
        let verdict = lib.verdict(&text);
        assert!(verdict.accepted(), "{}", verdict.report());
        let lines = verdict.view_lines().expect("an accepted file has a view");
        assert!(lines.missing.is_empty() && lines.extra.is_empty(), "{}", lines.text());
        let review = verdict.review().unwrap_or_default();
        assert!(!review.contains("+    2  // First get the tax."), "{review}");
    }
}

/// PR 352 extracts a loop and then extracts its branch to another function.
/// Rewriting the loop head must preserve the pair for the loop itself.
#[test]
fn a_nested_extraction_keeps_the_rewritten_parent_with_its_own_move() {
    const BEFORE: &str = "fn run() {
    start();
    for text in first(row.name).chain(row.items()) {
        if enabled(text) { visit(text); }
    }
    end();
}
";
    const AFTER: &str = "fn process() {
    start();
    first(row.name).chain(row.items()).for_each(|text| {
        check(text);
    });
    end();
}
fn check(text: &str) {
    if enabled(text) { visit(text); }
}
";
    let lib = Lib {
        old: Files::from_texts(BTreeMap::from([("a.rs".into(), BEFORE.into())])),
        new: Files::from_texts(BTreeMap::from([
            ("a.rs".into(), "fn run() { process(); }".into()),
            ("b.rs".into(), AFTER.into()),
        ])),
    };
    let pairs = lib.pairs(
        r#"file "a.rs" {
    move { start(); … end(); } => { process(); } to fn process in file "b.rs" {
        replace { for text in first($first).chain($items) { $..body } } => { first($first).chain($items).for_each(|text| { $..body }); }
        move { if enabled(text) { visit(text); } } => { check(text); } to fn check in file "b.rs"
    }
}
"#,
    );
    assert!(
        pairs.contains("moved and changed a.rs:3-5") && pairs.contains("-> b.rs:3-5 fn process"),
        "{pairs}"
    );
    assert!(pairs.contains("moved a.rs:4") && pairs.contains("fn check"), "{pairs}");
    assert!(!pairs.contains("removed"), "{pairs}");
}
