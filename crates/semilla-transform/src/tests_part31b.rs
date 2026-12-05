//! The tests of the exact rule of a finer form: a unit of the rules of parts 29 and 31 makes
//! its statement coarse only with a finer form that the check accepts, else it is a note; and
//! the refined file that the check writes from those forms.

use std::collections::BTreeMap;

use crate::files::Files;
use crate::mapping::Mapping;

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

    /// The report of a check.
    fn report(&self, text: &str) -> String {
        Mapping {
            old: &self.old,
            new: &self.new,
            text,
        }
        .check()
        .report()
        .to_string()
    }

    /// The refined text of a file that is coarse, after it is checked: the check accepts it.
    fn refined(&self, text: &str) -> String {
        let verdict = Mapping {
            old: &self.old,
            new: &self.new,
            text,
        }
        .check();
        assert!(!verdict.accepted(), "{}", verdict.report());
        let refined = verdict.refined().unwrap_or_else(|| panic!("no refined text: {}", verdict.report()));
        let report = self.report(&refined);
        assert!(report.contains("result: EQUAL"), "{refined}\n{report}");
        refined
    }
}

/// A fn with two `let` statements of one type; the first one loses its type.
const TWO_LETS: &str = "pub fn f() -> u8 {\n    let a: u8 = 1;\n    let b: u8 = 2;\n    a + b\n}\n";
const ONE_TYPE: &str = "pub fn f() -> u8 {\n    let a = 1;\n    let b: u8 = 2;\n    a + b\n}\n";

#[test]
fn the_refined_file_of_a_slot_unit_has_the_finer_form() {
    let lib = Lib::of(TWO_LETS, ONE_TYPE);
    let refined = lib.refined("step \"s\" {\n    replace { a: u8 } => { a }\n}\n");
    assert!(
        refined.contains("in fn f {\n        in let { a } {\n            remove { : u8 }\n        }\n    }"),
        "{refined}"
    );
}

#[test]
fn the_refined_file_of_a_split_has_the_finer_form() {
    let old = "struct S;\nimpl S {\n    fn f(&self) -> Option<u8> {\n        self.a()\n    }\n}\n";
    let new = "struct S;\nimpl S {\n    fn f(&self) -> Option<u8> {\n        self.a()?;\n        self.b()\n    }\n}\n";
    let refined = Lib::of(old, new).refined("step \"s\" { replace { self.a() } => { self.a()?; self.b() } }\n");
    assert!(refined.contains("wrap { self.a() } => { … ?; }"), "{refined}");
    assert!(refined.contains("add { self.b() } after { self.a() }"), "{refined}");
}

#[test]
fn two_coarse_statements_of_one_step_are_both_refined_and_comments_stay() {
    let old = "pub struct S {\n    inner: u8,\n    other: u8,\n}\n";
    let new = "pub struct S {\n    pub(crate) inner: u8,\n    pub(crate) other: u8,\n}\n";
    let text = "// The head.\nstep \"s\" {\n    // The first field.\n    replace { inner: u8, } => { pub(crate) inner: u8, }\n\n    // The second field.\n    replace { other: u8, } => { pub(crate) other: u8, }\n}\n";
    let refined = Lib::of(old, new).refined(text);
    let want = "// The head.\nstep \"s\" {\n    // The first field.\n    in struct S {\n        add { pub(crate) } before { inner }\n    }\n\n    // The second field.\n    in struct S {\n        add { pub(crate) } before { other }\n    }\n}\n";
    assert_eq!(refined, want);
}

#[test]
fn a_statement_in_a_scope_chain_keeps_its_scopes_and_gets_no_second_one() {
    let lib = Lib::of(TWO_LETS, ONE_TYPE);
    let refined = lib.refined("step \"s\" {\n    in fn f {\n        replace { a: u8 } => { a }\n    }\n}\n");
    assert_eq!(
        refined,
        "step \"s\" {\n    in fn f {\n        in let { a } {\n            remove { : u8 }\n        }\n    }\n}\n"
    );
}

#[test]
fn a_rewrite_with_one_coarse_site_keeps_its_other_site_with_except() {
    let old = "pub fn f(t: T) -> u8 {\n    let (a, b) = t;\n    a + b\n}\npub fn g(a: u8, b: u8) -> u8 {\n    h((a, b))\n}\n";
    let new = "pub fn f(t: T) -> u8 {\n    let (a, b, c) = t;\n    a + b\n}\npub fn g(a: u8, b: u8) -> u8 {\n    h((a, b, c))\n}\n";
    let lib = Lib::of(old, new);
    let refined = lib.refined("step \"s\" { rewrite { (a, b) } => { (a, b, c) } }\n");
    assert!(refined.contains("rewrite { (a, b) } => { (a, b, c) } except in fn f"), "{refined}");
    assert!(refined.contains("add { c } after { b }"), "{refined}");
}

#[test]
fn a_unit_with_no_accepted_finer_form_is_a_note_and_the_file_is_accepted() {
    let old = "pub fn m(v: &[(u8, u8)]) -> usize {\n    v.iter().filter(|(x, _)| *x > 0).count() + v.iter().filter(|(_, y)| *y > 0).count()\n}\n";
    let new =
        "pub fn m(v: &[(u8, u8, u8)]) -> usize {\n    v.iter().filter(|(x, _, _)| *x > 0).count() + v.iter().filter(|(_, y)| *y > 0).count()\n}\n";
    let lib = Lib::of(old, new);
    let report = lib.report("step \"s\" {\n    replace { (u8, u8) } => { (u8, u8, u8) }\n    replace { |(x, _)| } => { |(x, _, _)| }\n}\n");
    assert!(report.contains("result: EQUAL"), "{report}");
    assert!(report.contains("note: possibly coarse: it writes again"), "{report}");
    assert!(report.contains("no finer form that the check accepts"), "{report}");
    assert!(report.contains("possibly coarse;"), "{report}");
}
