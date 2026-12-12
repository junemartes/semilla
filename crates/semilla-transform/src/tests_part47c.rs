//! The tests of the confirmations and of the view of the warnings of the similarity: the
//! suggested confirmation parses and confirms its warning, a confirmation that does not parse
//! is an error at its line, the review view shows each warning, a warning covers the notes
//! "possibly moved" of its pair, and the items of an added file get a warning (see "The
//! warnings of the similarity" in `README.md`).

use crate::files::Files;
use crate::mapping::Mapping;
use crate::warnings::WarningState;

/// The trees of a list of files `(path, text)`.
fn files(list: &[(&str, &str)]) -> Files {
    Files::from_texts(list.iter().map(|(path, text)| ((*path).to_string(), (*text).to_string())).collect())
}

/// One small example: the old files, the new files, and an intent file with open warnings.
struct Example {
    old: Vec<(&'static str, &'static str)>,
    new: Vec<(&'static str, &'static str)>,
    text: &'static str,
}

/// A run whose first tokens cut a bracket: `assert ! ( values [ 0`.
const RUN_OLD: &str = "fn f() {\n    assert!(values[0].rounds.is_some(), \"first\");\n}\n\nfn g() {}\n";
const RUN_NEW: &str = "fn f() {}\n\nfn g() {\n    assert!(values[0].rounds.is_some(), \"first\");\n}\n";
const RUN_TEXT: &str = "in fn f {\n    remove { assert!(values[0].rounds.is_some(), \"first\"); }\n}\nin fn g {\n    add { assert!(values[0].rounds.is_some(), \"first\"); }\n}\n";

/// A function at a different place with an edit.
const FN_OLD: &str = "fn a() {}\nfn f(x: u8) -> u8 {\n    let y = x + 1;\n    y * 2\n}\nfn z() {}\n";
const FN_NEW: &str = "fn a() {}\nfn z() {}\nfn g(x: u8) -> u8 {\n    let y = x + 1;\n    y * 3\n}\n";

/// An `impl` at a different place with an edit.
const IMPL_OLD: &str = "struct S;\nstruct T;\nimpl S {\n    fn a(&self) -> u8 {\n        let b = 1 + 2;\n        b * 3\n    }\n}\nfn z() {}\n";
const IMPL_NEW: &str = "struct S;\nstruct T;\nfn z() {}\nimpl T {\n    fn a(&self) -> u8 {\n        let b = 1 + 2;\n        b * 4\n    }\n}\n";

/// A test function that goes, and its edited copy in an added file.
const COPY_OLD: &str = "mod b;\nfn old_test() {\n    let lib = setup(\"fn f() {}\", \"fn g() {}\");\n    lib.check(\"step a\", \"step b\", 42);\n    assert!(lib.ok());\n}\n\nfn z() {}\n";
const COPY_LIB: &str = "mod b;\nmod c;\n\nfn z() {}\n";
const COPY_C: &str = "fn new_test() {\n    let lib = setup(\"fn f() {}\", \"fn g() {}\");\n    lib.check(\"step a\", \"step b\", 43);\n    assert!(lib.ok());\n}\n\nfn w() {}\n";
const COPY_TEXT: &str = "remove fn old_test\nadd { mod c; }\nadd file \"src/c.rs\"\n";

impl Example {
    fn all() -> Vec<Example> {
        vec![
            Example {
                old: vec![("src/lib.rs", RUN_OLD)],
                new: vec![("src/lib.rs", RUN_NEW)],
                text: RUN_TEXT,
            },
            Example {
                old: vec![("src/lib.rs", FN_OLD)],
                new: vec![("src/lib.rs", FN_NEW)],
                text: "remove fn f\nadd fn g\n",
            },
            Example {
                old: vec![("src/lib.rs", IMPL_OLD)],
                new: vec![("src/lib.rs", IMPL_NEW)],
                text: "remove impl { S }\nadd impl { T }\n",
            },
            Example {
                old: vec![
                    ("src/lib.rs", "mod a;\n"),
                    ("src/a.rs", "fn alpha(x: u8) -> u8 {\n    let y = x + 1;\n    y * 2\n}\n"),
                ],
                new: vec![
                    ("src/lib.rs", "mod b;\n"),
                    ("src/b.rs", "fn beta(x: u8) -> u8 {\n    let y = x + 1;\n    y * 3\n}\n"),
                ],
                text: "replace { mod a; } => { mod b; }\nremove file \"src/a.rs\"\nadd file \"src/b.rs\"\n",
            },
            Example {
                old: vec![("src/lib.rs", COPY_OLD), ("src/b.rs", "fn y() {}\n")],
                new: vec![("src/lib.rs", COPY_LIB), ("src/b.rs", "fn y() {}\n"), ("src/c.rs", COPY_C)],
                text: COPY_TEXT,
            },
        ]
    }

    /// Checks the file of the example, then for each warning the file with the suggested
    /// confirmation of that warning and a reason.
    fn confirm_each(&self) {
        let (old, new) = (files(&self.old), files(&self.new));
        let open = Mapping {
            old: &old,
            new: &new,
            text: self.text,
        }
        .check();
        assert!(open.accepted(), "{}", open.report());
        assert!(!open.warnings().is_empty(), "no warning:\n{}", open.report());
        let confirmed = open.warnings().iter().map(|warning| {
            assert!(warning.text.contains(&format!("`unlike {}: \"reason\"`", warning.name)), "{warning:?}");
            (warning.thing.clone(), self.confirmed(warning.line, &warning.name))
        });
        for (thing, text) in confirmed {
            Example::confirms((&old, &new), &thing, &text);
        }
    }

    /// The check of the file `text` with a confirmation accepts it, and the warning of `thing`
    /// is confirmed.
    fn confirms((old, new): (&Files, &Files), thing: &str, text: &str) {
        let verdict = Mapping { old, new, text }.check();
        assert!(verdict.accepted(), "{text}\n{}", verdict.report());
        let state = verdict.warnings().iter().find(|that| that.thing == thing).map(|that| &that.state);
        assert_eq!(
            state,
            Some(&WarningState::Confirmed("a new thing".to_string())),
            "{text}\n{}",
            verdict.report()
        );
    }

    /// The intent file with the confirmation `unlike NAME: "REASON"` at the end of line
    /// `line` (from 1).
    fn confirmed(&self, line: usize, name: &str) -> String {
        self.text
            .lines()
            .enumerate()
            .map(|(k, text)| {
                if k + 1 == line {
                    format!("{text} unlike {name}: \"a new thing\"\n")
                } else {
                    format!("{text}\n")
                }
            })
            .collect()
    }
}

/// For each warning of each example, the intent file with the suggested confirmation and a
/// reason parses, the warning is confirmed, and the option that denies warnings accepts the
/// file when each warning of it is confirmed.
#[test]
fn the_suggested_confirmation_of_each_warning_parses_and_confirms_it() {
    for example in Example::all() {
        example.confirm_each();
    }
}

/// The name of a run whose first tokens cut a bracket closes each bracket after a `…`.
#[test]
fn the_name_of_a_run_closes_its_brackets() {
    let (old, new) = (files(&[("src/lib.rs", RUN_OLD)]), files(&[("src/lib.rs", RUN_NEW)]));
    let verdict = Mapping {
        old: &old,
        new: &new,
        text: RUN_TEXT,
    }
    .check();
    let names: Vec<&str> = verdict.warnings().iter().map(|warning| warning.name.as_str()).collect();
    assert_eq!(names, vec!["{ assert ! ( values [ 0 … ] ) }"], "{}", verdict.report());
}

/// A confirmation that does not parse is an error of the intent file at its line, and the
/// check goes on with the next statement.
#[test]
fn a_confirmation_that_does_not_parse_is_an_error_at_its_line() {
    let (old, new) = (files(&[("src/lib.rs", RUN_OLD)]), files(&[("src/lib.rs", RUN_NEW)]));
    let text = "in fn f {\n    remove { assert!(values[0].rounds.is_some(), \"first\"); }\n}\nin fn g {\n    add { assert!(values[0].rounds.is_some(), \"first\"); }\n        unlike { assert ! ( values [ 0 }: \"a new assert\"\n}\nin fn f {\n    replace { } => { }\n}\n";
    let verdict = Mapping { old: &old, new: &new, text }.check();
    let report = verdict.report();
    assert!(!verdict.accepted(), "{report}");
    let errors: Vec<&str> = report.lines().filter(|line| line.starts_with("ERROR ")).collect();
    assert_eq!(errors.len(), 1, "{report}");
    assert!(errors[0].starts_with("ERROR intent line 6: "), "{report}");
    assert!(errors[0].contains("brackets"), "{report}");
    let statements = report.lines().filter(|line| line.starts_with("statement ")).count();
    assert_eq!(statements, 3, "{report}");
}

/// The review view prints each open warning at its statement with the pair, the place of the
/// compared thing, and the share, and each confirmed warning with its reason; the head counts
/// them.
#[test]
fn the_review_view_shows_each_warning() {
    let (old, new) = (files(&[("src/lib.rs", FN_OLD)]), files(&[("src/lib.rs", FN_NEW)]));
    let open = Mapping {
        old: &old,
        new: &new,
        text: "remove fn f\nadd fn g\n",
    }
    .check();
    let view = open.review().unwrap_or_default();
    assert!(view.contains("warnings: 1 open, 0 confirmed\n"), "{view}");
    let line = view.lines().find(|line| line.contains("warning (open)")).unwrap_or_default();
    assert!(
        line.contains("the added fn g is 90 % similar to the removed fn f at old src/lib.rs:2"),
        "{view}"
    );
    let text = "remove fn f\nadd fn g unlike fn f: \"g triples\"\n";
    let confirmed = Mapping { old: &old, new: &new, text }.check();
    let view = confirmed.review().unwrap_or_default();
    assert!(view.contains("warnings: 0 open, 1 confirmed\n"), "{view}");
    assert!(
        view.contains("warning (confirmed: \"g triples\"): the added fn g is 90 % similar to the removed fn f at old src/lib.rs:2"),
        "{view}"
    );
    let data = confirmed.review_data(crate::ViewFold::Large).unwrap_or_default();
    let shown: usize = data.steps.iter().flat_map(|step| &step.statements).map(|stmt| stmt.warnings.len()).sum();
    assert_eq!(shown, 1, "{data:?}");
}

/// A confirmed run warning covers the notes "possibly moved" of its pair of statements; an
/// open one prints them one time, under the warning.
#[test]
fn a_run_warning_covers_the_notes_of_its_pair() {
    let old = "fn f() {\n    let converted = verdict.converted();\n    assert_eq!(converted.len(), 1, \"{converted:?}\");\n}\n\nfn g() {}\n";
    let new = "fn f() {}\n\nfn g() {\n    let converted = verdict.converted();\n    assert_eq!(converted.len(), 1, \"{converted:?}\");\n}\n";
    let (old, new) = (files(&[("src/lib.rs", old)]), files(&[("src/lib.rs", new)]));
    let body = "let converted = verdict.converted();\n        assert_eq!(converted.len(), 1, \"{converted:?}\");";
    let text = format!("in fn f {{\n    remove {{ {body} }}\n}}\nin fn g {{\n    add {{ {body} }}\n}}\n");
    let open = Mapping {
        old: &old,
        new: &new,
        text: &text,
    }
    .check();
    assert_eq!(open.warnings().len(), 1, "{}", open.report());
    let measure = open.measure().unwrap_or_default();
    assert!(!measure.contains("possibly moved:"), "{measure}");
    let under = open
        .report()
        .lines()
        .filter(|line| line.contains("possibly moved: old src/lib.rs:"))
        .count();
    assert!(under > 0, "{}", open.report());
    let name = open.warnings()[0].name.clone();
    let text = format!("in fn f {{\n    remove {{ {body} }}\n}}\nin fn g {{\n    add {{ {body} }} unlike {name}: \"a new check\"\n}}\n");
    let confirmed = Mapping {
        old: &old,
        new: &new,
        text: &text,
    }
    .check();
    assert!(!confirmed.warnings()[0].open(), "{}", confirmed.report());
    let all = confirmed.report().to_string() + &confirmed.measure().unwrap_or_default();
    assert!(!all.contains("possibly moved: old"), "{all}");
}

/// An edited copy of a function in an added file gets the warning of a whole function, as a
/// copy in a file that stays does.
#[test]
fn an_edited_copy_in_an_added_file_gets_a_whole_item_warning() {
    let old = files(&[("src/lib.rs", COPY_OLD), ("src/b.rs", "fn y() {}\n")]);
    let new = files(&[("src/lib.rs", COPY_LIB), ("src/b.rs", "fn y() {}\n"), ("src/c.rs", COPY_C)]);
    let verdict = Mapping {
        old: &old,
        new: &new,
        text: COPY_TEXT,
    }
    .check();
    let pairs: Vec<(&str, &str)> = verdict
        .warnings()
        .iter()
        .filter(|warning| !warning.run)
        .map(|warning| (warning.thing.as_str(), warning.other.as_str()))
        .collect();
    assert!(pairs.contains(&("fn new_test", "fn old_test")), "{}", verdict.report());
}

#[test]
fn strict_replay_flags_an_edited_macro_hidden_in_a_new_file() {
    let old = files(&[("a.rs", "macro_rules! log { () => { report(message, severity, context) } }")]);
    let new = files(&[
        ("a.rs", ""),
        ("b.rs", "macro_rules! log { () => { report(message, severity, context, target) } }"),
    ]);
    let verdict = Mapping {
        old: &old,
        new: &new,
        text: r#"file "a.rs" { remove macro log } add file "b.rs""#,
    }
    .check_denying();
    assert!(!verdict.accepted(), "{}", verdict.report());
    assert!(
        verdict.warnings().iter().any(|w| !w.run && w.thing == "macro log"),
        "{}",
        verdict.report()
    );
}

#[test]
fn the_review_does_not_claim_that_a_shadowed_macro_was_removed() {
    let old = files(&[("a.rs", "macro_rules! two { () => { 2 } }")]);
    let new = files(&[("a.rs", "macro_rules! two { () => { 2 } } macro_rules! two { () => { 3 } }")]);
    let verdict = Mapping {
        old: &old,
        new: &new,
        text: "add { macro_rules! two { () => { 3 } } } after { macro_rules! two { () => { 2 } } }",
    }
    .check();
    let review = verdict.review().unwrap();
    assert!(review.contains("similar to the old macro two at old a.rs:1"), "{review}");
}
