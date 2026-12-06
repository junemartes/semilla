//! The tests of the units under a hole: a comment line and a doc line count as a token does,
//! the code above a site that a NEW from the new tree takes is a hole, a statement with an
//! empty side names a whole thing, and the answer of an inner statement under a run `…` of NEW
//! (see "A hole is context" in `README.md`).

use crate::HoleOverChange;
use crate::files::Files;
use crate::mapping::Mapping;

/// The holes over a change of a file `src/lib.rs` whose result equals the new tree.
fn over(old: &str, new: &str, text: &str) -> Vec<HoleOverChange> {
    let files = |text: &str| Files::from_texts([("src/lib.rs".to_string(), text.to_string())].into_iter().collect());
    let (old, new) = (files(old), files(new));
    let verdict = Mapping { old: &old, new: &new, text }.check();
    assert!(verdict.equal(), "{}", verdict.report());
    verdict.holes_over_change()
}

/// The two runs `…` hold no token, and the plain comment between `x();` and `g(…);` changes:
/// a hole over a change on the two sides, with only comments that differ.
#[test]
fn a_changed_comment_under_two_runs_is_a_hole_over_a_change() {
    let holes = over(
        "fn a() {\n    x();\n    // One.\n    g(1);\n}\n",
        "fn a() {\n    x();\n    // Two.\n    g(2);\n}\n",
        "in fn a { replace { x(); … g(1); } => { x(); … g(2); } }\n",
    );
    assert_eq!(holes.len(), 2, "{holes:?}");
    assert!(holes.iter().all(|hole| hole.comments), "{holes:?}");
    assert!(holes[0].old && holes[0].text == "// One." && holes[1].text == "// Two.", "{holes:?}");
}

/// A run `…` of NEW with no partner in OLD takes the new comment above the site in place of
/// the old one: the comment that changes is under a hole.
#[test]
fn a_run_of_new_over_a_changed_comment_above_the_site_is_a_hole_over_a_change() {
    let holes = over(
        "fn a() {\n    // One.\n    g(1);\n}\n",
        "fn a() {\n    // Two.\n    g(2);\n}\n",
        "in fn a { replace { g(1); } => { … g(2); } }\n",
    );
    assert_eq!(holes.len(), 2, "{holes:?}");
    assert!(holes.iter().any(|hole| hole.old && hole.text == "// One."), "{holes:?}");
}

/// The doc line above the site changes, and the runs `…` at the start of the two sides take
/// the docs of the new tree: a hole over a change.
#[test]
fn a_changed_doc_line_above_the_site_under_a_run_is_a_hole_over_a_change() {
    let holes = over(
        "/// One.\nfn a() {\n    g(1);\n}\n",
        "/// Two.\nfn a() {\n    g(2);\n}\n",
        "replace { … fn a() { g(1); } } => { … fn a() { g(2); } }\n",
    );
    assert_eq!(holes.len(), 2, "{holes:?}");
    assert!(holes.iter().all(|hole| hole.comments), "{holes:?}");
}

/// A comment that stays under a run, and a comment above the site that stays, are context.
#[test]
fn an_equal_comment_under_a_run_is_context() {
    let holes = over(
        "fn a() {\n    // Above.\n    x();\n    // Same.\n    g(1);\n}\n",
        "fn a() {\n    // Above.\n    x();\n    // Same.\n    g(2);\n}\n",
        "in fn a { replace { x(); … g(1); } => { x(); … g(2); } }\n",
    );
    assert!(holes.is_empty(), "{holes:?}");
}

/// The form of the rule: the comment that changes is written with the code that it is above.
/// The check accepts it.
#[test]
fn a_written_comment_change_with_a_named_hole_is_accepted() {
    crate::tests::Case {
        old: "fn a() {\n    x();\n    // One.\n    g(1);\n}\n",
        new: "fn a() {\n    x();\n    // Two.\n    g(2);\n}\n",
        intent: "in fn a { replace { // One.\ng(1); } => { // Two.\ng(2); } }\n",
    }
    .equal();
}

/// A `rewrite` with an empty NEW removes each site whole, as a `remove` does: the run `…` of
/// OLD abbreviates the removed code and is no hole over a change.
#[test]
fn a_statement_with_an_empty_side_names_a_whole_removed_thing() {
    let holes = over(
        "fn a() {\n    x();\n    g(1, 2);\n}\n",
        "fn a() {\n    x();\n}\n",
        "rewrite { g(…); } => { }\n",
    );
    assert!(holes.is_empty(), "{holes:?}");
}

/// An inner statement in code that a run `…` of NEW reads from the new tree has no effect: the
/// answer says why and gives the form with a named run.
#[test]
fn an_inner_edit_under_a_run_of_new_names_the_named_run() {
    let (text, accepted) = crate::tests::Case {
        old: "fn f(c: bool) {\n    if c {\n        a();\n        b();\n    }\n}\n",
        new: "fn f(c: bool) {\n    if !c {\n        a();\n        z();\n        b();\n    }\n}\n",
        intent: "in fn f { replace { if c { … } } => { if !c { … } } add { z(); } after { a(); } }",
    }
    .check();
    assert!(!accepted, "{text}");
    assert!(text.contains("no site has an effect"), "{text}");
    assert!(
        text.contains("statement 1 reads its NEW from the new tree") && text.contains("write a named run on the two sides"),
        "{text}"
    );
}

/// A removed function and a similar added function in the same place: one `SIMILAR:` answer on
/// the added thing, a count of one pair, and no note `similar:` on the removed thing.
#[test]
fn a_similar_pair_in_one_place_gets_one_answer_and_no_note() {
    let (text, accepted) = crate::tests::Case {
        old: "pub fn alpha(x: u8) -> u8 {\n    let y = x + 1;\n    y * 2\n}\n",
        new: "pub fn beta(x: u8) -> u8 {\n    let y = x + 1;\n    y * 3\n}\n",
        intent: "remove fn alpha\nadd fn beta",
    }
    .check();
    let on = crate::tests::Case::switch("SIMILAR");
    assert!(accepted != on, "{text}");
    assert_eq!(text.matches("SIMILAR: the added fn beta").count(), usize::from(on), "{text}");
    assert!(!on || text.contains("1 similar pair at one place"), "{text}");
    assert!(!text.contains("note: similar"), "{text}");
}

/// A removed file and a similar added file are at no place of one list: one warning
/// `similar:`, on the added file, names the pair as one at a different place.
#[test]
fn a_similar_removed_and_added_file_is_at_a_different_place() {
    let body = "pub fn alpha(x: u8) -> u8 {\n    let y = x + 1;\n    y * 2\n}\n";
    let files = |path: &str| {
        Files::from_texts(
            [("src/lib.rs".to_string(), "mod a;\n".to_string()), (path.to_string(), body.to_string())]
                .into_iter()
                .collect(),
        )
    };
    let (old, new) = (files("src/a.rs"), files("src/b.rs"));
    let text = "remove file \"src/a.rs\"\nadd file \"src/b.rs\"\n";
    let verdict = Mapping { old: &old, new: &new, text }.check();
    let report = verdict.report();
    assert!(!report.contains("in the same place"), "{report}");
    assert_eq!(report.matches("warning: similar:").count(), 1, "{report}");
    assert!(report.contains("warning: similar: the added file src/b.rs"), "{report}");
}

/// An old `fn f` of a different impl that a `remove` takes away frees the name: `add fn f` in
/// a different impl is true.
#[test]
fn a_removed_item_of_a_different_scope_frees_its_name_for_an_add() {
    crate::tests::Case {
        old: "struct A;\nstruct B;\n\nimpl A {\n    fn f() -> u8 {\n        1\n    }\n}\n\nimpl B {\n    fn g() {}\n}\n",
        new: "struct A;\nstruct B;\n\nimpl A {}\n\nimpl B {\n    fn g() {}\n\n    fn f(x: &str) -> String {\n        x.to_string()\n    }\n}\n",
        intent: "remove fn f in impl { A }\nadd fn f",
    }
    .equal();
}

/// The form of the converter for a comment that changes under a run: the comment is written
/// with the statement that it is above, and the code that stays is outside the form.
#[test]
fn the_form_of_a_changed_comment_under_a_run_writes_the_comment_with_its_statement() {
    let old = "fn a() {\n    x();\n    b(1, 2, 3);\n    // One.\n    c(4, 5, 6);\n    d(7, 8, 9);\n    z(1);\n}\n";
    let new = "fn a() {\n    x();\n    b(1, 2, 3);\n    // Two.\n    c(4, 5, 6);\n    d(7, 8, 9);\n    z(2);\n}\n";
    let files = |text: &str| Files::from_texts([("src/lib.rs".to_string(), text.to_string())].into_iter().collect());
    let (old, new) = (files(old), files(new));
    let text = "in fn a { replace { x(); … z(1); } => { x(); … z(2); } }\n";
    let verdict = Mapping { old: &old, new: &new, text }.check_forms();
    let converted = verdict.converted();
    assert_eq!(converted.len(), 1, "{converted:?}");
    assert!(converted[0].rounds.is_some(), "{converted:?}");
    let form = &converted[0].form;
    assert!(
        form.contains("// One.") && form.contains("// Two.") && form.contains("c(4, 5, 6)"),
        "{form}"
    );
    assert!(!form.contains("b(1, 2, 3)") && !form.contains("d(7, 8, 9)"), "{form}");
}
