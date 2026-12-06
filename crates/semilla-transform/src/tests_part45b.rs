//! The tests of the converter (a statement with a hole over a change gets a form whose holes are
//! context), of the hole records of the statements that write their NEW in full, and of the
//! switches of the rule (see "The converter" in `README.md`).

use crate::files::Files;
use crate::mapping::Mapping;

/// The two trees of a file `src/lib.rs`.
fn trees(old: &str, new: &str) -> (Files, Files) {
    let files = |text: &str| Files::from_texts([("src/lib.rs".to_string(), text.to_string())].into_iter().collect());
    (files(old), files(new))
}

/// The texts under the holes over a change of an equal file, as `old: TEXT` or `new: TEXT`.
fn over(old: &str, new: &str, text: &str) -> Vec<String> {
    let (old, new) = trees(old, new);
    let verdict = Mapping { old: &old, new: &new, text }.check();
    assert!(verdict.equal(), "{}", verdict.report());
    let holes = verdict.holes_over_change();
    holes
        .iter()
        .map(|hole| format!("{}: {}", if hole.old { "old" } else { "new" }, hole.text))
        .collect()
}

/// A `move … to let` writes its new `let` and its uses in full: the match records its holes, so
/// no single token of them is a hole over a change.
#[test]
fn a_move_to_let_has_no_hole_over_a_change() {
    let holes = over(
        "fn f(found: F) {\n    let s: Vec<u8> = m[&found.file].0[found.a..found.b].iter().filter(g).collect();\n}\n",
        "fn f(found: F) {\n    let file = &found.file;\n    let range = found.a..found.b;\n    let d = m[file].0[range.clone()].iter();\n    let s: Vec<u8> = d.filter(g).collect();\n}\n",
        "move { &found.file } => { file } to let file\nmove { found.a..found.b } => { range.clone() } to let range\nmove { m[$f].0[$r].iter() } => { d } to let d\n",
    );
    assert!(holes.is_empty(), "{holes:?}");
}

/// A `wrap` carries the old code into its new outer node: no hole over a change.
#[test]
fn a_wrap_has_no_hole_over_a_change() {
    let holes = over(
        "fn f() {\n    g(1);\n    h(2);\n}\n",
        "fn f() {\n    if c {\n        g(1);\n    }\n    h(2);\n}\n",
        "wrap { g(1); } => { if c { … } }\n",
    );
    assert!(holes.is_empty(), "{holes:?}");
}

/// The converter writes each change of a `replace` whose `…` holds a changed statement: the
/// form is accepted, it has no hole over a change, and the statement that stays becomes a
/// `$keep` hole in the rounds of `refine`.
#[test]
fn the_converter_writes_the_change_and_keeps_the_context_in_holes() {
    let old = "fn f() {\n    if c {\n        a();\n        b(1);\n    }\n}\n";
    let new = "fn f() {\n    if !c {\n        a();\n        b(2);\n    }\n}\n";
    let (o, n) = trees(old, new);
    let text = "replace { if c { … } } => { if !c { … } }\n";
    let verdict = Mapping { old: &o, new: &n, text }.check_forms();
    let converted = verdict.converted();
    assert_eq!(converted.len(), 1, "{converted:?}");
    assert_eq!((converted[0].rounds.is_some(), converted[0].why.as_str()), (true, ""), "{converted:?}");
    assert!(converted[0].form.contains("b(1)") && converted[0].form.contains("b(2)"), "{converted:?}");
    let refined = verdict.refined().expect("the converted form");
    let next = Mapping {
        old: &o,
        new: &n,
        text: &refined,
    }
    .check_forms();
    let last = next.refined().unwrap_or(refined);
    let done = Mapping {
        old: &o,
        new: &n,
        text: &last,
    }
    .check();
    assert!(done.accepted() && done.holes_over_change().is_empty(), "{last}\n{}", done.report());
    assert!(last.contains("$keep") && !last.contains('…'), "{last}");
}

/// Two sites with the same old code and no new code get one `rewrite` of the written code: a
/// written `remove` of each site fits two sites.
#[test]
fn equal_sites_get_one_rewrite_of_the_written_code() {
    let old = "struct A {\n    x: u8,\n    e: &'static str,\n}\nstruct B {\n    y: u8,\n    e: &'static str,\n}\n";
    let new = "struct A {\n    x: u8,\n}\nstruct B {\n    y: u8,\n}\n";
    let (o, n) = trees(old, new);
    let verdict = Mapping {
        old: &o,
        new: &n,
        text: "rewrite { e: $t, } => { }\n",
    }
    .check_forms();
    let converted = verdict.converted();
    assert_eq!(converted.len(), 1, "{converted:?}");
    assert!(converted[0].rounds.is_some(), "{converted:?}");
    assert_eq!(converted[0].form, "rewrite { e: &'static str, } => { }", "{converted:?}");
}

/// The switch of the holes over a change: on, the check refuses the statement with a `HOLE:`
/// answer that shows the converted form; off, the answer of the check does not change.
#[test]
fn the_switch_of_the_holes_over_a_change() {
    let (o, n) = trees("fn f() {\n    let b = g(a, 2);\n}\n", "fn f() {\n    let b = g(a, 3);\n}\n");
    let verdict = Mapping {
        old: &o,
        new: &n,
        text: "replace { let b = …; } => { let b = …; }\n",
    }
    .check();
    let report = verdict.report();
    if crate::convert::REFUSE_HOLE_OVER_CHANGE {
        assert!(
            !verdict.accepted() && report.contains("    HOLE: a hole of the statement holds code that changes"),
            "{report}"
        );
        assert!(report.contains("result: HOLE:") && report.contains("let b = g(a, 2);"), "{report}");
    } else {
        assert!(verdict.accepted() && !report.contains("HOLE:"), "{report}");
    }
}

/// The switch of the similar whole things: on, the check refuses an added copy of a removed
/// function with a `SIMILAR:` answer and the restated form; off, it accepts the file.
#[test]
fn the_switch_of_the_similar_whole_things() {
    let (o, n) = trees(
        "fn f(a: u8) -> u8 {\n    let b = a + 1;\n    b * 2\n}\n",
        "fn g(a: u8) -> u8 {\n    let b = a + 1;\n    b * 3\n}\n",
    );
    let verdict = Mapping {
        old: &o,
        new: &n,
        text: "add fn g\nremove fn f\n",
    }
    .check();
    let report = verdict.report();
    if crate::convert::REFUSE_SIMILAR_WHOLE {
        assert!(!verdict.accepted() && report.contains("SIMILAR: the added fn g"), "{report}");
        assert!(
            report.contains("is 90 % similar to the removed fn f") && report.contains("replace { fn f(a: u8)"),
            "{report}"
        );
    } else {
        assert!(verdict.accepted() && !report.contains("SIMILAR:"), "{report}");
    }
}
