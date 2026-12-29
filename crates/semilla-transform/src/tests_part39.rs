//! The quality notes of an accepted intent file: each rule with a file that gets the note and
//! a file that says the edit in its true form and gets none.

use std::collections::BTreeMap;

use crate::files::Files;
use crate::mapping::Mapping;
use crate::notes::{NoteRule, Notes};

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

    /// The rules of the notes of an accepted file, and the report.
    fn rules(&self, text: &str) -> (Vec<NoteRule>, String) {
        let verdict = Mapping {
            old: &self.old,
            new: &self.new,
            text,
        }
        .check();
        assert!(verdict.accepted(), "{}", verdict.report());
        let report = format!("{}{}", verdict.report(), verdict.notes_text());
        (verdict.notes().iter().map(|note| note.rule).collect(), report)
    }

    /// Asserts that the weak file gets a note of the rule, and that the true form gets none.
    fn pair(&self, rule: NoteRule, (weak, true_form): (&str, &str)) {
        let (rules, report) = self.rules(weak);
        assert!(rules.contains(&rule), "{report}");
        let (rules, report) = self.rules(true_form);
        assert!(!rules.contains(&rule), "{report}");
    }
}

#[test]
fn a_comment_that_one_statement_removes_and_a_second_one_writes_is_a_moved_comment() {
    let lib = Lib::of(
        "fn f() {\n    // the counter starts at one here\n    let a = 1;\n}\n\nfn g() {\n    let b = 2;\n}\n",
        "fn f() {\n    let a = 1;\n}\n\nfn g() {\n    // the counter starts at one here\n    let b = 2;\n}\n",
    );
    lib.pair(
        NoteRule::MovedComment,
        (
            "step \"The note goes to g.\" {\n    comment \"the counter starts\" => \"\"\n    in fn g { add comment \"// the counter starts at one here\" before { let b = 2; } }\n}\n",
            "step \"The note goes to g.\" {\n    move comment \"the counter starts\" to before { let b = 2; }\n}\n",
        ),
    );
}

#[test]
fn a_replace_that_writes_its_old_side_again_is_pasted_code() {
    let lib = Lib::of(
        "fn f(values: &[u32], weights: &[u32]) -> usize {\n    values.iter().copied().count() / weights.len()\n}\n",
        "fn f(values: &[u32], weights: &[u32]) -> usize {\n    values.iter().copied().count() / weights.len() + 1\n}\n",
    );
    lib.pair(
        NoteRule::Pasted,
        (
            "step \"One more.\" {\n    replace { values.iter().copied().count() / weights.len() } => { values.iter().copied().count() / weights.len() + 1 }\n}\n",
            "step \"One more.\" {\n    wrap { values.iter().copied().count() / weights.len() } => { … + 1 }\n}\n",
        ),
    );
}

#[test]
fn a_small_replace_is_no_pasted_code() {
    let lib = Lib::of("fn f(a: u8) -> u8 {\n    a + 1\n}\n", "fn f(a: u8) -> u8 {\n    a + 2\n}\n");
    let (rules, report) = lib.rules("step \"Two.\" {\n    replace { a + 1 } => { a + 2 }\n}\n");
    assert!(rules.is_empty(), "{report}");
    assert!(report.contains("0 files differ\n"), "{report}");
}

#[test]
fn a_cut_that_hides_a_new_function_names_it() {
    let lib = Lib::of("fn a() {}\n", "fn a() {}\n\nfn alpha() {}\n\nfn beta() {}\n\nfn gamma() {}\n");
    lib.pair(
        NoteRule::HiddenName,
        (
            "step \"Three new functions.\" {\n    add { fn alpha … fn gamma() {} }\n}\n",
            "step \"Three new functions.\" {\n    add fn alpha\n    add fn beta\n    add fn gamma\n}\n",
        ),
    );
}

#[test]
fn three_statements_of_one_shape_are_one_rewrite() {
    let lib = Lib::of(
        "fn a(x: &[u8]) -> Option<&u8> {\n    x.get(0)\n}\n\nfn b(y: &[u8]) -> Option<&u8> {\n    y.get(0)\n}\n\nfn c(z: &[u8]) -> Option<&u8> {\n    z.get(0)\n}\n",
        "fn a(x: &[u8]) -> Option<&u8> {\n    x.first()\n}\n\nfn b(y: &[u8]) -> Option<&u8> {\n    y.first()\n}\n\nfn c(z: &[u8]) -> Option<&u8> {\n    z.first()\n}\n",
    );
    lib.pair(
        NoteRule::OneShape,
        (
            "step \"First.\" {\n    replace { x.get(0) } => { x.first() }\n    replace { y.get(0) } => { y.first() }\n    replace { z.get(0) } => { z.first() }\n}\n",
            "step \"First.\" {\n    rewrite { $v.get(0) } => { $v.first() }\n}\n",
        ),
    );
}

#[test]
fn two_steps_with_one_text_get_a_note() {
    let lib = Lib::of(
        "fn a() -> u8 {\n    1\n}\n\nfn b() -> u8 {\n    2\n}\n",
        "fn a() -> u8 {\n    3\n}\n\nfn b() -> u8 {\n    4\n}\n",
    );
    lib.pair(
        NoteRule::StepText,
        (
            "step \"The value changes.\" {\n    replace { 1 } => { 3 }\n}\n\nstep \"The value changes again.\" {\n    replace { 2 } => { 4 }\n}\n",
            "step \"The value of a changes.\" {\n    replace { 1 } => { 3 }\n}\n\nstep \"The value of b goes up by two.\" {\n    replace { 2 } => { 4 }\n}\n",
        ),
    );
}

/// The text of a step with more than three statements cannot say what each of them does.
#[test]
fn a_long_step_with_a_part_in_no_substep_gets_a_note() {
    let text = |numbers: [u8; 4]| {
        let names = ["a", "b", "c", "d"];
        std::array::from_fn::<String, 4, _>(|at| format!("fn {}() -> u8 {{\n    {}\n}}\n", names[at], numbers[at])).concat()
    };
    let lib = Lib::of(&text([1, 2, 3, 4]), &text([11, 22, 33, 44]));
    let [one, two, three, four] = [(1, 11), (2, 22), (3, 33), (4, 44)].map(|(old, new)| format!("replace {{ {old} }} => {{ {new} }}"));
    let low = format!("step \"The low numbers get a second digit.\" {{ {one} {two} }}");
    let high = format!("step \"No caller adds to the high ones.\" {{ {three} {four} }}");
    let step = |parts: &str| format!("step \"Use larger numbers. No caller changes.\" {{\n    {parts}\n}}\n");
    lib.pair(
        NoteRule::StepText,
        (&step(&format!("{one} {two} {three} {four}")), &step(&format!("{low} {high}"))),
    );
    let (_, report) = lib.rules(&step(&format!("{low} {three} {four}")));
    assert!(
        report.contains("step at intent line 1: 2 of the 4 statements of the step are in no substep"),
        "{report}"
    );
}

#[test]
fn the_result_line_counts_the_notes() {
    let lib = Lib::of(
        "fn a() -> u8 {\n    1\n}\n\nfn b() -> u8 {\n    2\n}\n",
        "fn a() -> u8 {\n    3\n}\n\nfn b() -> u8 {\n    4\n}\n",
    );
    let (_, report) =
        lib.rules("step \"The value changes.\" {\n    replace { 1 } => { 3 }\n}\n\nstep \"The value changes.\" {\n    replace { 2 } => { 4 }\n}\n");
    assert!(report.contains("0 files differ; 1 quality note\n"), "{report}");
    assert!(
        report.contains("quality notes: 1 (a note does not change the result)\n  note: step text: step at intent line 1:"),
        "{report}"
    );
}

#[test]
fn the_end_of_a_text_ends_its_last_sentence() {
    assert_eq!(Notes::sentences("Do A. Do B"), 2);
    assert_eq!(Notes::sentences("Do A. Do B."), 2);
    assert_eq!(Notes::sentences("Do A; then do B. "), 2);
    assert_eq!(Notes::sentences("Do A"), 1);
    assert_eq!(Notes::sentences("Version 1.5 of A."), 1);
    assert_eq!(Notes::sentences("  "), 0);
}

#[test]
fn a_step_note_names_the_line_of_its_step() {
    let lib = Lib::of(
        "fn a() -> u8 {\n    1\n}\n\nfn b() -> u8 {\n    2\n}\n",
        "fn a() -> u8 {\n    3\n}\n\nfn b() -> u8 {\n    4\n}\n",
    );
    let (_, report) = lib.rules(
        "\n// The two values.\nstep \"The value changes.\" {\n    replace { 1 } => { 3 }\n}\n\nstep \"The value changes.\" {\n    replace { 2 } => { 4 }\n}\n",
    );
    assert!(
        report.contains("note: step text: step at intent line 3: the steps at intent lines 7 have"),
        "{report}"
    );
}
