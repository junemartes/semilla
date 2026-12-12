//! Review the same replay by step and by the control structures that it edits.

use crate::tests_view37::Lib;
use crate::{Files, Mapping, ReviewOptions, ViewFold};

const BEFORE: &str = "fn accept() {\n    if used > limit {\n        return Err(Full);\n    }\n    persist();\n}\n";
const AFTER: &str = "fn accept() {\n    if used >= limit {\n        return Err(AtCapacity);\n    }\n    persist()?;\n}\n";
const INTENT: &str = r#"
step "Check capacity." { in fn accept { replace { used > limit } => { used >= limit } } }
step "Check capacity." { in fn accept { replace { Full } => { AtCapacity } } }
step "Store." { in fn accept { replace { persist() } => { persist()? } } }
"#;

fn options(step: usize) -> ReviewOptions {
    ReviewOptions {
        flow: true,
        step: Some(step),
        fold: ViewFold::default(),
    }
}

#[test]
fn a_filter_keeps_statement_numbers_and_excludes_other_edits_even_in_context() {
    let lib = Lib::of(BEFORE, AFTER);
    let (verdict, ordinary) = lib.verdict(INTENT, ViewFold::default());
    assert_eq!(verdict.review_selected(ReviewOptions::default()), Ok(ordinary));
    let all = verdict.review_selected(ReviewOptions { step: None, ..options(1) }).unwrap();
    assert!(all.contains(r#"intent step 2 "Check capacity.""#), "{all}");
    let first = verdict.review_selected(options(1)).unwrap();
    assert!(first.contains("- src/lib.rs:2  fn accept → if used > limit"), "{first}");
    assert!(first.contains("+ src/lib.rs:2  fn accept → if used >= limit"), "{first}");
    assert!(
        !first.contains("AtCapacity") && !first.contains("[2]") && !first.contains("persist"),
        "{first}"
    );
    let second = verdict.review_selected(options(2)).unwrap();
    assert!(second.contains("[2] replace") && !second.contains("[1]"), "{second}");
    assert!(second.contains("if used > limit → return Err(Full)"), "{second}");
    assert!(second.contains("if used >= limit → return Err(AtCapacity)"), "{second}");
    let third = verdict.review_selected(options(3)).unwrap();
    assert!(third.contains("+ src/lib.rs:5  fn accept → propagate with persist()?"), "{third}");
    assert!(!third.contains("return Err"), "{third}");
    let plain = verdict.review_selected(ReviewOptions { flow: false, ..options(3) }).unwrap();
    assert!(!plain.contains("Control flow") && plain.contains("[3] replace"), "{plain}");
    for number in [0, 4] {
        assert!(verdict.review_selected(options(number)).unwrap_err().contains("no intent step"));
    }
}

#[test]
fn filtering_cannot_skip_a_failed_edit_in_another_step() {
    let files = |body: &str| Files::from_texts([("lib.rs".into(), body.into())].into());
    let old = files(BEFORE);
    let new = files(&AFTER.replace("persist()?", "persist()"));
    let verdict = Mapping {
        old: &old,
        new: &new,
        text: INTENT,
    }
    .check();
    assert!(!verdict.accepted());
    assert!(verdict.review_selected(options(1)).is_err());
    assert!(verdict.control_flow().is_none());
}

#[test]
fn a_shared_condition_names_both_owners_and_marks_only_the_selected_edit() {
    let lib = Lib::of("fn f(){ if a && b { work(); } }", "fn f(){ if aa && bb { work(); } }");
    let text = r#"replace { a } => { aa } step "Second." { replace { b } => { bb } }"#;
    let (verdict, _) = lib.verdict(text, ViewFold::default());
    let second = verdict.review_selected(options(2)).unwrap();
    assert!(second.contains("[1][2] fn f → if aa && bb"), "{second}");
    assert!(second.contains("aa && «bb»") && !second.contains("[1] replace"), "{second}");
}

#[test]
fn moving_a_function_carries_its_control_flow_and_only_the_inner_edit_changes_it() {
    let lib = Lib::trees(
        &[("a.rs", "fn stay() {}\nfn f() { if ready { return 1; } }\n"), ("b.rs", "fn other() {}\n")],
        &[
            ("a.rs", "fn stay() {}\n"),
            ("b.rs", "fn other() {}\nfn f() { if !ready { return 1; } }\n"),
        ],
    );
    let (verdict, _) = lib.verdict(
        r#"file "a.rs" { move { fn f … } to file "b.rs" { replace { ready } => { !ready } } }"#,
        ViewFold::default(),
    );
    let changes = verdict.control_flow().unwrap();
    assert_eq!(changes.len(), 1, "{changes:?}");
    assert_eq!(changes[&2], ["- a.rs:2  fn f → if ready", "+ b.rs:2  fn f → if !ready"]);
}

#[test]
fn new_and_removed_files_have_signed_branches_and_exits_across_folds() {
    let code = r"fn f() {
    let Some(xs) = input else { return };
    for x in xs {
        match x {
            Some(y) if y > 0 => continue,
            _ => break,
        }
    }
    while ready { work()?; }
    loop { if done { break; } else { return; } }
}
";
    let tree = [("lib.rs", code)];
    for (lib, text, sign) in [
        (Lib::trees(&[], &tree), r#"add file "lib.rs""#, '+'),
        (Lib::trees(&tree, &[]), r#"remove file "lib.rs""#, '-'),
    ] {
        let (verdict, _) = lib.verdict(text, ViewFold::Large);
        let flow = verdict.control_flow().unwrap();
        let lines = &flow[&1];
        assert!(lines.iter().all(|line| line.starts_with(sign)), "{lines:?}");
        let view = verdict
            .review_selected(ReviewOptions {
                fold: ViewFold::Large,
                ..options(1)
            })
            .unwrap();
        for path in [
            "let Some(xs) = input else → return",
            "for x in xs → match x → arm Some(y) if y > 0 => → continue",
            "arm _ => → break",
            "while ready → propagate with work()?",
            "loop → if done • else → return",
        ] {
            assert!(view.contains(path), "{view}");
        }
    }
}

#[test]
fn body_edits_and_control_words_in_strings_or_macro_input_create_no_decisions() {
    let before = r#"fn f() { if ready { work("if x"); } tokens!(return); }"#;
    let after = r#"fn f() { if ready { run("if x"); } tokens!(break); }"#;
    let lib = Lib::of(before, after);
    let text = "replace { work } => { run } replace { return } => { break }";
    let (verdict, _) = lib.verdict(text, ViewFold::default());
    assert!(verdict.control_flow().unwrap().is_empty());
    assert!(verdict.review_selected(options(1)).unwrap().contains("no changed Rust decisions"));
}

#[test]
fn an_exit_carried_into_a_closure_and_guard_changes_context() {
    let lib = Lib::of("fn f(){ return 1; }", "fn f(){ let g = || { if ready { return 1; } }; }");
    let (verdict, _) = lib.verdict(
        "replace { { $..body } } => { { let g = || { if ready { $..body } }; } }",
        ViewFold::default(),
    );
    let flow = verdict.control_flow().unwrap();
    assert!(flow[&1].iter().any(|line| line.ends_with("fn f → return 1")), "{flow:?}");
    assert!(
        flow[&1].iter().any(|line| line.ends_with("fn f → closure → if ready → return 1")),
        "{flow:?}"
    );
}

#[test]
fn a_rewritten_but_unchanged_guard_has_no_control_edit() {
    let lib = Lib::of("fn f(){ if ready { hi(); } }", "fn f(){ if ready { bye(); } }");
    let (verdict, _) = lib.verdict("replace { if ready { hi(); } } => { if ready { bye(); } }", ViewFold::default());
    assert!(verdict.control_flow().unwrap().is_empty());
}

#[test]
fn a_short_circuit_operator_controls_the_path_to_propagation() {
    let lib = Lib::of("fn f(){ let ok = ready && work()?; }", "fn f(){ let ok = ready || work()?; }");
    let (verdict, _) = lib.verdict("replace { && } => { || }", ViewFold::default());
    let flow = verdict.control_flow().unwrap();
    let text = flow[&1].join("\n");
    assert!(text.contains("when (ready) is true → propagate with work()?"), "{text}");
    assert!(text.contains("when (ready) is false → propagate with work()?"), "{text}");
}
