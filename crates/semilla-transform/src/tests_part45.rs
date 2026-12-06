//! The tests of the class of a hole: a hole of a statement with two sides is context when the
//! code under it is equal on the two sides, else it is a hole over a change (see "A hole is
//! context" in `README.md`). The class is a count: it refuses no statement.

use crate::HoleOverChange;
use crate::files::Files;
use crate::mapping::Mapping;

/// The holes over a change of a file `src/lib.rs` whose result equals the new tree, and the
/// `map:` line.
fn over(old: &str, new: &str, text: &str) -> (Vec<HoleOverChange>, String) {
    let files = |text: &str| Files::from_texts([("src/lib.rs".to_string(), text.to_string())].into_iter().collect());
    let (old, new) = (files(old), files(new));
    let verdict = Mapping { old: &old, new: &new, text }.check();
    assert!(verdict.equal(), "{}", verdict.report());
    let line = verdict.map_count().map_or_else(String::new, |map| map.line());
    (verdict.holes_over_change(), line)
}

/// The texts under the holes over a change, as `old: TEXT` or `new: TEXT`.
fn texts(holes: &[HoleOverChange]) -> Vec<String> {
    holes
        .iter()
        .map(|hole| format!("{}: {}", if hole.old { "old" } else { "new" }, hole.text))
        .collect()
}

/// A changed value under a `…` on the two sides: each side has a hole over a change.
#[test]
fn a_changed_value_under_a_run_is_a_hole_over_a_change() {
    let (holes, line) = over(
        "fn f() {\n    let b = g(a, 2);\n}\n",
        "fn f() {\n    let b = g(a, 3);\n}\n",
        "replace { let b = …; } => { let b = …; }\n",
    );
    assert_eq!(texts(&holes), ["old: g ( a , 2 )", "new: g ( a , 3 )"], "{holes:?}");
    assert!(holes.iter().all(|hole| hole.kind == "replace" && hole.changed == 1), "{holes:?}");
    assert!(line.contains("; 2 holes over a change;"), "{line}");
}

/// A block under a `…` that keeps one statement and changes one statement.
#[test]
fn a_block_with_a_kept_and_a_changed_statement_is_a_hole_over_a_change() {
    let (holes, _) = over(
        "fn f() {\n    if c {\n        a();\n        b(1);\n    }\n}\n",
        "fn f() {\n    if c {\n        a();\n        b(2);\n    }\n}\n",
        "replace { if c { … } } => { if c { … } }\n",
    );
    assert_eq!(holes.len(), 2, "{holes:?}");
    assert!(holes.iter().all(|hole| hole.changed == 1), "{holes:?}");
}

/// A `rewrite` whose new `…` takes new code: the hole of the new side is over a change.
#[test]
fn a_rewrite_whose_new_run_takes_new_code_is_a_hole_over_a_change() {
    let (holes, _) = over(
        "fn f() {\n    g(1);\n}\n",
        "fn f() {\n    g(1, h(2));\n}\n",
        "rewrite { g(1) } => { g(1, …) }\n",
    );
    assert_eq!(texts(&holes), ["new: h ( 2 )"], "{holes:?}");
    assert_eq!(holes[0].kind, "rewrite");
}

/// A named hole carries its code: it is context.
#[test]
fn a_named_hole_is_context() {
    let (holes, line) = over(
        "fn f() {\n    if c {\n        a();\n    }\n}\n",
        "fn f() {\n    if !c {\n        a();\n    }\n}\n",
        "replace { if c { $..b } } => { if !c { $..b } }\n",
    );
    assert!(holes.is_empty(), "{holes:?}");
    assert!(line.contains("; 0 holes over a change;"), "{line}");
}

/// A run `…` with equal code on the two sides is context.
#[test]
fn a_run_with_equal_code_is_context() {
    let (holes, _) = over(
        "fn f() {\n    if c {\n        a();\n        b(1);\n    }\n}\n",
        "fn f() {\n    if !c {\n        a();\n        b(1);\n    }\n}\n",
        "replace { if c { … } } => { if !c { … } }\n",
    );
    assert!(holes.is_empty(), "{holes:?}");
}

/// Equal written text is explicit context: no hole, so no hole over a change.
#[test]
fn written_equal_text_is_explicit_context() {
    let (holes, _) = over(
        "fn f() {\n    a();\n    b(1);\n    c();\n}\n",
        "fn f() {\n    a();\n    b(2);\n    c();\n}\n",
        "replace { a(); b(1); c(); } => { a(); b(2); c(); }\n",
    );
    assert!(holes.is_empty(), "{holes:?}");
}

/// The test is on the composition. The code under the hole `$..b` is `a(); b(1);` on the old
/// side and `a(); b(2);` on the new side: a test on the wide statement alone finds a change
/// there. The second statement (inner, or at the top level) states the change, its tokens are
/// its own, and the hole holds only code that stays. A `…` of NEW is read from the new tree: a
/// second statement under it has no effect and is false.
#[test]
fn a_second_statement_makes_the_hole_of_a_wide_statement_context() {
    let old = "fn f() {\n    if c {\n        a();\n        b(1);\n    }\n}\n";
    let new = "fn f() {\n    if !c {\n        a();\n        b(2);\n    }\n}\n";
    let (alone, _) = over(old, new, "replace { if c { … } } => { if !c { … } }\n");
    assert_eq!(texts(&alone), ["old: a ( ) ; b ( 1 ) ;", "new: a ( ) ; b ( 2 ) ;"], "{alone:?}");
    let inner = "replace { if c { $..b } } => { if !c { $..b } } {\n    replace { b(1) } => { b(2) }\n}\n";
    let top = "replace { if c { $..b } } => { if !c { $..b } }\nreplace { b(1) } => { b(2) }\n";
    for text in [inner, top] {
        let (composed, line) = over(old, new, text);
        assert!(composed.is_empty() && line.contains("; 0 holes over a change;"), "{composed:?}");
    }
    let files = |text: &str| Files::from_texts([("src/lib.rs".to_string(), text.to_string())].into_iter().collect());
    let (o, n) = (files(old), files(new));
    let run = "replace { if c { … } } => { if !c { … } }\nreplace { b(1) } => { b(2) }\n";
    let verdict = Mapping { old: &o, new: &n, text: run }.check();
    assert!(
        verdict
            .report()
            .contains("statement 2 (intent line 2) replace: FALSE: no site has an effect"),
        "{}",
        verdict.report()
    );
}

/// A statement that names or writes one whole new or removed thing has no hole over a change:
/// its `…` abbreviates that thing.
#[test]
fn a_whole_thing_has_no_hole_over_a_change() {
    let old = "fn f() {\n    let x = g(1);\n    h();\n}\n";
    let new = "fn f() {\n    h();\n    let frame = k(2);\n}\nfn e() {}\n";
    let (holes, _) = over(old, new, "remove { let x = …; }\nadd { let frame = …; } after { h(); }\nadd fn e\n");
    assert!(holes.is_empty(), "{holes:?}");
}

/// An added function that copies a removed function with a new name is similar to it: class
/// (i) finds the removed function of the same file; class (ii) finds none (no old function has
/// the name). A small removed function in the same file is not similar: the share counts the
/// tokens of the larger of the two.
#[test]
fn an_added_copy_is_similar_to_the_removed_function() {
    let old = "fn f(a: u8) -> u8 {\n    let b = a + 1;\n    b * 2\n}\nfn gone() {}\n";
    let new = "fn g(a: u8) -> u8 {\n    let b = a + 1;\n    b * 3\n}\n";
    let files = |text: &str| Files::from_texts([("src/lib.rs".to_string(), text.to_string())].into_iter().collect());
    let (old, new) = (files(old), files(new));
    let verdict = Mapping {
        old: &old,
        new: &new,
        text: "add fn g\nremove fn f\nremove fn gone\n",
    }
    .check();
    assert!(verdict.equal(), "{}", verdict.report());
    let all = verdict.similar_by(crate::Measure::All);
    let added = all.iter().find(|thing| thing.added).expect("the added function");
    assert_eq!((added.tokens, added.percent(0), added.percent(1)), (22, Some(90), None), "{all:?}");
    assert_eq!(added.best[0].as_ref().map(|best| best.label.as_str()), Some("fn f"), "{all:?}");
    let gone = all.iter().find(|thing| thing.label == "fn gone").expect("the removed function");
    assert!(gone.percent(0).is_some_and(|percent| percent < 30), "{all:?}");
}
