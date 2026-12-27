//! The tests of the warnings of the similarity: an open warning, a confirmation, the option
//! that denies warnings, the two errors of a wrong confirmation, and the measures (see "The
//! warnings of the similarity" in `README.md`).

use crate::files::Files;
use crate::mapping::Mapping;
use crate::similar::Measure;
use crate::warnings::WarningState;

/// The two trees of a file `src/lib.rs`.
fn trees(old: &str, new: &str) -> (Files, Files) {
    let files = |text: &str| Files::from_texts([("src/lib.rs".to_string(), text.to_string())].into_iter().collect());
    (files(old), files(new))
}

const OLD: &str = "fn a() {}\nfn f(x: u8) -> u8 {\n    let y = x + 1;\n    y * 2\n}\nfn z() {}\n";

/// The function `f` goes, and a function `g` that is 90 % similar comes at a different place.
const NEW: &str = "fn a() {}\nfn z() {}\nfn g(x: u8) -> u8 {\n    let y = x + 1;\n    y * 3\n}\n";

/// The result line of the report of a check.
fn result(report: &str) -> &str {
    report.lines().rfind(|line| line.starts_with("result: ")).unwrap_or_default()
}

/// A similar thing at a different place gets an open warning: the check accepts the file, and
/// the option that denies warnings refuses it.
#[test]
fn an_open_warning_is_accepted_and_refused_with_the_option() {
    let (old, new) = trees(OLD, NEW);
    let text = "remove fn f\nadd fn g\n";
    let mapping = Mapping { old: &old, new: &new, text };
    let verdict = mapping.check();
    assert!(verdict.accepted(), "{}", verdict.report());
    let warnings = verdict.warnings();
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert_eq!(
        (warnings[0].added, warnings[0].thing.as_str(), warnings[0].other.as_str()),
        (true, "fn g", "fn f")
    );
    assert_eq!(warnings[0].state, WarningState::Open);
    assert!(warnings[0].percent > 50, "{warnings:?}");
    assert!(verdict.report().contains("    warning: similar: the added fn g"), "{}", verdict.report());
    assert!(
        result(verdict.report()).contains(", 1 warning open, 0 confirmed;"),
        "{}",
        verdict.report()
    );
    let denied = mapping.check_denying();
    assert!(!denied.accepted(), "{}", denied.report());
    assert!(result(denied.report()).starts_with("result: WARNING: "), "{}", denied.report());
    let data = verdict.review_data(crate::ViewFold::default()).unwrap_or_default();
    assert_eq!(data.warnings, warnings, "{data:?}");
}

/// A confirmation at the statement names the compared thing and gives a reason: the warning
/// is confirmed, and the two modes accept the file.
#[test]
fn a_confirmed_warning_is_accepted_in_the_two_modes() {
    let (old, new) = trees(OLD, NEW);
    let text = "remove fn f\nadd fn g unlike fn f: \"g triples, f doubles: a new rule\"\n";
    let mapping = Mapping { old: &old, new: &new, text };
    let verdict = mapping.check();
    assert!(verdict.accepted(), "{}", verdict.report());
    assert_eq!(
        verdict.warnings().iter().map(|warning| warning.state.clone()).collect::<Vec<_>>(),
        vec![WarningState::Confirmed("g triples, f doubles: a new rule".to_string())]
    );
    assert!(
        result(verdict.report()).contains(", 0 warnings open, 1 confirmed;"),
        "{}",
        verdict.report()
    );
    let denied = mapping.check_denying();
    assert!(denied.accepted(), "{}", denied.report());
}

/// A change that the file states as a change in place gets no warning.
#[test]
fn a_stated_change_gets_no_warning() {
    let new = "fn a() {}\nfn f(x: u8) -> u8 {\n    let y = x + 1;\n    y * 3\n}\nfn z() {}\n";
    let (old, new) = trees(OLD, new);
    let verdict = Mapping {
        old: &old,
        new: &new,
        text: "in fn f { replace { 2 } => { 3 } }\n",
    }
    .check_denying();
    assert!(verdict.accepted(), "{}", verdict.report());
    assert!(verdict.warnings().is_empty(), "{:?}", verdict.warnings());
}

/// A run of code that one statement removes and a different one writes again is a warning of
/// 100 %; a `move` states it, and then the file has no warning.
#[test]
fn a_run_that_one_statement_removes_and_a_second_one_writes_is_a_warning() {
    let (old, new) = trees(
        "fn f() {\n    log((2.0f64).sqrt() * 3.5);\n}\n\nfn g() {}\n",
        "fn f() {}\n\nfn g() {\n    log((2.0f64).sqrt() * 3.5);\n}\n",
    );
    let moved = Mapping {
        old: &old,
        new: &new,
        text: "step \"The log goes to g.\" {\n    in fn f { remove { log((2.0f64).sqrt() * 3.5); } }\n    in fn g { add { log((2.0f64).sqrt() * 3.5); } }\n}\n",
    }
    .check();
    let warnings = moved.warnings();
    assert_eq!(
        warnings.iter().map(|warning| warning.percent).collect::<Vec<_>>(),
        vec![100],
        "{}",
        moved.report()
    );
    assert!(warnings[0].text.contains("the code possibly moved"), "{warnings:?}");
    let stated = Mapping {
        old: &old,
        new: &new,
        text: "step \"The log goes to g.\" {\n    move { log((2.0f64).sqrt() * 3.5); } to fn g\n}\n",
    }
    .check_denying();
    assert!(stated.accepted(), "{}", stated.report());
    assert!(stated.warnings().is_empty(), "{:?}", stated.warnings());
}

#[test]
fn reading_an_unchanged_file_keeps_the_confirmation_for_changed_code() {
    let (mut old, mut new) = trees(
        "fn f() { let x = compute(1, 2, 3); old_sink(x); }\nfn g() { keep(); }",
        "fn f() { old_sink(0); }\nfn g() { keep(); new_sink(compute(1, 2, 3)); }",
    );
    for files in [&mut old, &mut new] {
        files
            .texts
            .insert("other.rs".into(), "fn other() { compute(1, 2, 3); compute(1, 2, 3); }".to_string().into());
    }
    let intent = r#"file "src/lib.rs" {
        in fn f { replace { let x = compute(1, 2, 3); old_sink(x); } => { old_sink(0); } }
        in fn g { add { new_sink(compute(1, 2, 3)); } unlike { compute(1, 2, 3) }: "The second sink computes its own value." }
    }"#;
    for text in [intent.to_string(), format!("{intent}\nfile \"other.rs\" {{}}")] {
        let verdict = Mapping {
            old: &old,
            new: &new,
            text: &text,
        }
        .check_denying();
        assert!(verdict.accepted(), "{}", verdict.report());
        assert_eq!(verdict.warnings().len(), 1);
    }
}

/// A confirmation whose statement has no warning for the named thing refuses the file with
/// the word `UNLIKE`.
#[test]
fn a_confirmation_with_no_warning_is_refused() {
    let (old, new) = trees(OLD, NEW);
    let verdict = Mapping {
        old: &old,
        new: &new,
        text: "remove fn f\nadd fn g unlike fn a: \"not a copy of a\"\n",
    }
    .check();
    assert!(!verdict.accepted(), "{}", verdict.report());
    assert!(result(verdict.report()).starts_with("result: UNLIKE: "), "{}", verdict.report());
    assert!(
        verdict
            .report()
            .contains("UNLIKE: the confirmation `unlike fn a` (intent line 2) names no warning"),
        "{}",
        verdict.report()
    );
    assert_eq!(verdict.answers().len(), 1, "{:?}", verdict.answers());
}

/// A confirmation with an empty reason is an error of the intent file.
#[test]
fn a_confirmation_with_an_empty_reason_is_an_error() {
    let (old, new) = trees(OLD, NEW);
    let verdict = Mapping {
        old: &old,
        new: &new,
        text: "remove fn f\nadd fn g unlike fn f: \" \"\n",
    }
    .check();
    assert!(!verdict.accepted(), "{}", verdict.report());
    assert!(
        verdict.report().contains("the reason of an `unlike` confirmation is empty"),
        "{}",
        verdict.report()
    );
}

/// M2 counts only the names, the literals, and the operators; M3 leaves out the name of the
/// item itself, so two constants with other names and other strings are not similar.
#[test]
fn the_measures_count_the_leaves_with_content() {
    let old = "const A_NAME: &str = \"x\";\nfn k() {}\n";
    let new = "fn k() {}\nconst B_NAME: &str = \"y\";\n";
    let (old, new) = trees(old, new);
    let verdict = Mapping {
        old: &old,
        new: &new,
        text: "remove const A_NAME\nadd const B_NAME\n",
    }
    .check();
    assert!(verdict.equal(), "{}", verdict.report());
    let share = |measure: Measure| {
        let all = verdict.similar_by(measure);
        let added = all.iter().find(|thing| thing.added).cloned().expect("the added constant");
        (added.tokens, added.apart().map(|(_, percent, _)| percent))
    };
    assert_eq!(share(Measure::All), (8, Some(75)));
    assert_eq!(share(Measure::Content), (5, Some(60)));
    assert_eq!(share(Measure::Unnamed), (4, Some(75)));
}
