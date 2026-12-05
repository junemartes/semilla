//! The tests of the review view: each new line prints, each changed line prints under the
//! statement that changes it, and each place of a statement prints its lines.

use crate::files::Files;
use crate::mapping::Mapping;
use crate::viewfold::ViewFold;

/// Two trees: one file `src/lib.rs` (`of`), or the files of a list (`trees`).
pub(crate) struct Lib {
    old: Files,
    new: Files,
}

impl Lib {
    pub(crate) fn of(old: &str, new: &str) -> Lib {
        Lib::trees(&[("src/lib.rs", old)], &[("src/lib.rs", new)])
    }

    /// Two trees with the files of each list: the path and the text of each file.
    pub(crate) fn trees(old: &[(&str, &str)], new: &[(&str, &str)]) -> Lib {
        let files = |list: &[(&str, &str)]| Files::from_texts(list.iter().map(|(path, text)| ((*path).to_string(), (*text).to_string())).collect());
        Lib {
            old: files(old),
            new: files(new),
        }
    }

    /// The view of an accepted file with the folds of `fold`; the properties of the view lines
    /// and of the view statements hold.
    pub(crate) fn view(&self, text: &str, fold: ViewFold) -> String {
        self.verdict(text, fold).1
    }

    /// True when the file is accepted, and the exact measure of a file whose result equals the
    /// new tree (also when the rule of the mixed holes refuses a statement).
    pub(crate) fn measured(&self, text: &str) -> (bool, Option<crate::Exact>) {
        let verdict = Mapping {
            old: &self.old,
            new: &self.new,
            text,
        }
        .check();
        (verdict.accepted(), verdict.exact())
    }

    /// The verdict of an accepted file and its view with the folds of `fold`; the property
    /// of the view lines holds.
    pub(crate) fn verdict<'a>(&'a self, text: &'a str, fold: ViewFold) -> (crate::Verdict<'a>, String) {
        let verdict = Mapping {
            old: &self.old,
            new: &self.new,
            text,
        }
        .check();
        assert!(verdict.accepted(), "{}", verdict.report());
        let lines = verdict.view_lines().unwrap_or_default();
        let view = verdict.review_with(fold).unwrap_or_default();
        assert!(lines.complete() && lines.statements_complete(), "{}\n{view}", lines.text());
        (verdict, view)
    }
}

/// A function `name` with `count` lines of `let` statements.
fn long_fn(name: &str, count: usize) -> String {
    let body = (0..count).fold(String::new(), |text, k| text + &format!("    let v{k} = {k};\n"));
    format!("fn {name}() {{\n{body}}}\n")
}

#[test]
fn each_line_of_a_new_function_prints_and_a_removed_one_folds_above_the_limit() {
    let lib = Lib::of(
        &format!("fn a() {{}}\n{}", long_fn("gone", 50)),
        &format!("fn a() {{}}\n{}", long_fn("made", 50)),
    );
    let intent = "step \"s\" {\n    remove fn gone\n    add fn made\n}\n";
    let view = lib.view(intent, ViewFold::Removed);
    assert!(view.contains("+   52      let v49 = 49;"), "{view}");
    assert!(!view.contains("more lines\n"), "{view}");
    assert!(view.contains("more removed lines (`review --full` prints them)"), "{view}");
    let full = lib.view(intent, ViewFold::Carried);
    assert!(full.contains("-   52      let v49 = 49;") && !full.contains("more removed"), "{full}");
    let folded = lib.view(intent, ViewFold::Large);
    assert!(folded.contains("… 42 more lines") && !folded.contains("+   52"), "{folded}");
}

#[test]
fn a_long_new_doc_text_and_a_new_table_print_in_full() {
    let doc = (0..12).fold(String::new(), |text, k| text + &format!("/// Line {k} of the doc.\n"));
    let table = (0..20).fold(String::new(), |text, k| text + &format!("    {k},\n"));
    let new = format!("fn a() {{}}\n{doc}const T: [u8; 20] = [\n{table}];\n");
    let lib = Lib::of("fn a() {}\n", &new);
    let view = lib.view("step \"s\" {\n    add const T\n}\n", ViewFold::Removed);
    assert!(view.contains("Line 11 of the doc.") && view.contains("+   34      19,"), "{view}");
    let folded = lib.view("step \"s\" {\n    add const T\n}\n", ViewFold::Large);
    assert!(folded.contains("more doc lines") && folded.contains("table of 20 literals"), "{folded}");
}

#[test]
fn each_changed_line_prints_under_the_statement_that_changes_it() {
    let lib = Lib::of("fn one() {\n    a(1);\n    b(1);\n}\n", "fn two() {\n    a(1);\n    b(2);\n}\n");
    let view = lib.view(
        "step \"s\" {\n    replace { fn one } => { fn two }\n    replace { b(1) } => { b(2) }\n}\n",
        ViewFold::Removed,
    );
    let second = &view[view.rfind("[2] replace").unwrap_or(0)..];
    assert!(second.contains("-    3  b(1);") && second.contains("+    3  b(2);"), "{view}");
    assert!(!view.contains("see [1]") && !view.contains("by [1], [2]"), "{view}");
    assert!(view.contains("[2] replace { b(1) } => { b(2) }  (changed -1 +1)"), "{view}");
}

#[test]
fn a_line_of_two_statements_prints_under_the_first_with_a_mark_of_each() {
    let lib = Lib::of(
        "fn a() {\n    let v = f(1, 2);\n    w();\n}\n",
        "fn a() {\n    let v = g(1, 3);\n    w();\n}\n",
    );
    let view = lib.view(
        "step \"s\" {\n    replace { f } => { g }\n    replace { 2 } => { 3 }\n}\n",
        ViewFold::Removed,
    );
    assert!(view.contains("+    2 [1][2]  let v = g(1, 3);"), "{view}");
    assert!(view.contains("see [1]: src/lib.rs:2, old src/lib.rs:2"), "{view}");
}

#[test]
fn each_place_of_a_statement_prints_its_lines_and_equal_places_fold() {
    let old = "fn a() -> u8 {\n    x().unwrap()\n}\n\nfn b() -> u8 {\n    y().unwrap()\n}\n\nfn c() -> u8 {\n    x().unwrap()\n}\n\nfn d() -> u8 {\n    z().unwrap()\n}\n";
    let lib = Lib::of(old, &old.replace(".unwrap()", ".expect(\"e\")"));
    let view = lib.view(
        "step \"s\" {\n    rewrite { $a.unwrap() } => { $a.expect(\"e\") }\n}\n",
        ViewFold::Removed,
    );
    for line in [
        "+    6  y().expect(\"e\")",
        "+   14  z().expect(\"e\")",
        "… the same changed lines as src/lib.rs:2 …",
    ] {
        assert!(view.contains(line), "{line}\n{view}");
    }
    assert!(!view.contains("more places"), "{view}");
}

#[test]
fn the_text_of_a_statement_prints_in_full() {
    let lib = Lib::of(
        "fn a() -> u8 {\n    x()\n}\n",
        "fn a() -> u8 {\n    match y {\n        1 => 2,\n        _ => 3,\n    }\n}\n",
    );
    let view = lib.view(
        "step \"s\" {\n    replace { x() } => {\n        match y {\n            1 => 2,\n            _ => 3,\n        }\n    }\n}\n",
        ViewFold::Removed,
    );
    assert!(view.contains("_ => 3,\n") && !view.contains("{ … }"), "{view}");
}

#[test]
fn a_moved_run_names_the_old_lines_of_its_comment_and_its_code() {
    let old = "fn f(c: bool) {\n    // one\n    // two\n    a();\n    b();\n}\n";
    let new = "fn f(c: bool) {\n    if c {\n        // one\n        // two\n        a();\n        b();\n    }\n}\n";
    let lib = Lib::of(old, new);
    let view = lib.view("step \"s\" {\n    wrap { a(); b(); } => { if c { … } }\n}\n", ViewFold::Removed);
    assert!(view.contains("… 4 lines, moved from src/lib.rs:2-5 …"), "{view}");
}
