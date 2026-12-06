//! The tests of the gaps of the coarse rule: an old element that becomes two or more new
//! elements (and the reverse).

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

    /// The report of a check.
    fn report(&self, text: &str) -> String {
        self.verdict(text).report().to_string()
    }

    /// True when the check accepts the file.
    fn accepts(&self, text: &str) -> bool {
        self.verdict(text).accepted()
    }
}

/// A method body whose tail call becomes a statement and a new tail.
fn tail_split() -> (&'static str, &'static str) {
    (
        "struct S;\nimpl S {\n    fn f(&self) -> Option<u8> {\n        self.a()\n    }\n}\n",
        "struct S;\nimpl S {\n    fn f(&self) -> Option<u8> {\n        self.a()?;\n        self.b()\n    }\n}\n",
    )
}

#[test]
fn the_finer_form_of_a_split_statement_is_accepted() {
    let (old, new) = tail_split();
    let lib = Lib::of(old, new);
    let text = "step \"s\" { in fn f { wrap { self.a() } => { …?; } add { self.b() } after { self.a() } } }\n";
    assert!(lib.accepts(text), "{}", lib.report(text));
}

#[test]
fn a_statement_that_becomes_two_new_statements_with_no_old_node_is_not_coarse() {
    let lib = Lib::of("fn f() -> u8 {\n    a()\n}\n", "fn f() -> u8 {\n    b();\n    c()\n}\n");
    let text = "step \"s\" { replace { a() } => { b(); c() } }\n";
    assert!(lib.accepts(text), "{}", lib.report(text));
}

#[test]
fn two_statements_that_become_two_statements_are_the_decision_of_the_writer() {
    let lib = Lib::of("fn f() -> u8 {\n    a();\n    b()\n}\n", "fn f() -> u8 {\n    a()?;\n    c()\n}\n");
    let text = "step \"s\" { replace { a(); b() } => { a()?; c() } }\n";
    assert!(lib.accepts(text), "{}", lib.report(text));
}
