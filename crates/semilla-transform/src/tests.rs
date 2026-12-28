//! The tests of the statements: for each kind of edit, a true case and false cases.

use crate::coarse::Checker;
use crate::files::{Files, Outcome};
use crate::intent::Parser;
use crate::inventory::Inventory;

/// One old file, one new file, and an intent file.
pub(crate) struct Case {
    pub(crate) old: &'static str,
    pub(crate) new: &'static str,
    pub(crate) intent: &'static str,
}

impl Case {
    fn files(text: &str) -> Files {
        let mut files = Files::default();
        files.texts.insert("src/lib.rs".to_string(), text.to_string().into());
        files
    }

    pub(crate) fn check(&self) -> (String, bool) {
        let (old, new) = (Case::files(self.old), Case::files(self.new));
        crate::tests_order::Orders {
            old: &old,
            new: &new,
            text: self.intent,
        }
        .same();
        crate::tests_mutants::Mutants {
            old: &old,
            new: &new,
            text: self.intent,
        }
        .no_panic();
        let checked = Checker {
            old: &old,
            new: &new,
            text: self.intent,
        }
        .run();
        crate::tests_named::Named { checked: &checked }.each_pair_names_a_statement();
        crate::tests_named::Viewed {
            old: &old,
            new: &new,
            text: self.intent,
            checked: &checked,
        }
        .each_changed_line_prints();
        crate::tests_named::Narrowed {
            old: &old,
            new: &new,
            text: self.intent,
            checked: &checked,
        }
        .same_result();
        crate::tests_part25::Traced {
            old: &old,
            new: &new,
            checked: &checked,
        }
        .origins_agree();
        (checked.text, checked.accepted)
    }

    /// The check with the measure of an accepted file after it, as the command `check` prints.
    pub(crate) fn measured(&self) -> (String, bool) {
        let (text, accepted) = self.check();
        let (old, new) = (Case::files(self.old), Case::files(self.new));
        let checked = Checker {
            old: &old,
            new: &new,
            text: self.intent,
        }
        .run();
        let measure = checked.pairs.as_ref().map_or_else(String::new, |pairs| pairs.measure().text());
        (text + &measure, accepted)
    }

    pub(crate) fn equal(&self) {
        let (text, equal) = self.check();
        assert!(equal, "{text}");
    }

    /// The answer `wanted` of a switch of the rule "a hole is context" (`HOLE:` or `SIMILAR:`):
    /// the check refuses the file with it when the switch is on, and accepts the file when it
    /// is off.
    pub(crate) fn refused(&self, wanted: &str) {
        if Case::switch(wanted) {
            self.not_equal(wanted);
        } else {
            self.equal();
        }
    }

    /// True when the switch of the answer `wanted` (`SIMILAR:`, else `HOLE:`) is on.
    pub(crate) fn switch(wanted: &str) -> bool {
        if wanted.starts_with("SIMILAR") {
            crate::convert::REFUSE_SIMILAR_WHOLE
        } else {
            crate::convert::REFUSE_HOLE_OVER_CHANGE
        }
    }

    pub(crate) fn not_equal(&self, wanted: &str) {
        let (text, equal) = self.check();
        assert!(!equal, "{text}");
        assert!(text.contains(wanted), "`{wanted}` is not in:\n{text}");
    }

    pub(crate) fn inventory(&self) -> String {
        let (old, new) = (Case::files(self.old), Case::files(self.new));
        let outcome = Outcome::apply(&old, &new, &Parser::parse(self.intent, semilla_syntax::lang::Lang::Rust));
        Inventory {
            result: &outcome.files,
            new: &new,
            side: "result",
        }
        .text()
        .0
    }
}

const OLD: &str = "pub struct Gauge {\n    pub level: u32,\n}\n\nimpl Gauge {\n    pub fn get(&self) -> u32 {\n        let a = self.level + 1;\n        a * 2\n    }\n}\n\npub fn depot(g: &Gauge) -> u32 {\n    let a = g.level + 1;\n    let b = a * 2;\n    b\n}\n";

#[test]
fn replace_statement_is_true() {
    let new = "pub struct Gauge {\n    pub level: u32,\n}\n\nimpl Gauge {\n    pub fn get(&self) -> u32 {\n        let a = self.level + 1;\n        a * 2\n    }\n}\n\npub fn depot(g: &Gauge) -> u32 {\n    let a = g.level + 7;\n    let b = a * 2;\n    b\n}\n";
    let intent = "file \"src/lib.rs\" { in fn depot { replace { let a = g.level + 1; } => { let a = g.level + 7; } } }";
    Case { old: OLD, new, intent }.equal();
}

#[test]
fn pattern_that_almost_fits_is_false() {
    let new = OLD.replace("g.level + 1", "g.level + 7");
    let new: &'static str = Box::leak(new.into_boxed_str());
    let intent = "file \"src/lib.rs\" { in fn depot { replace { let a = g.level + 2; } => { let a = g.level + 7; } } }";
    Case { old: OLD, new, intent }.not_equal("the pattern has `2`, the tree has `1`");
}

#[test]
fn statement_that_changes_more_than_the_diff_is_false() {
    let new = Box::leak(OLD.replace("g.level + 1", "g.level + 7").into_boxed_str());
    let intent = "file \"src/lib.rs\" { in fn depot { replace { let a = g.level + 1; let b = a * 2; } => { let a = g.level + 7; let b = a * 3; } } }";
    Case { old: OLD, new, intent }.not_equal("first token that differs: the new tree has `2`");
}

#[test]
fn two_statements_on_one_node_are_false() {
    let new = Box::leak(OLD.replace("g.level + 1", "g.level + 7").into_boxed_str());
    let intent = "file \"src/lib.rs\" { in fn depot { replace { let a = g.level + 1; let b = a * 2; } => { let a = g.level + 7; let b = a * 2; } replace { let b = a * 2; b } => { let b = a * 2; b } } }";
    Case { old: OLD, new, intent }.not_equal("it changes the same tokens as statement 1");
    let intent = "file \"src/lib.rs\" { in fn depot { replace { g.level + 1 } => { g.level + 7 } replace { g.level + 1 } => { g.level + 7 } } }";
    Case { old: OLD, new, intent }.not_equal("it changes the same tokens as statement 1");
}

#[test]
fn a_site_inside_a_replaced_node_has_no_effect() {
    let new = Box::leak(OLD.replace("g.level + 1", "g.level + 7").into_boxed_str());
    let intent =
        "file \"src/lib.rs\" { in fn depot { replace { let a = g.level + 1; } => { let a = g.level + 7; } replace { g.level } => { g.level } } }";
    let (text, equal) = Case { old: OLD, new, intent }.check();
    assert!(!equal, "{text}");
    assert!(
        text.contains("replace: FALSE: no site has an effect: each site lies in code that statement 1 removes or replaces"),
        "{text}"
    );
    let intent = "file \"src/lib.rs\" { replace { let a = g.level + 1; } => { let a = g.level + 7; } rewrite { g.level } => { g.level } }";
    let (text, _) = Case { old: OLD, new, intent }.check();
    assert!(
        text.contains("note: no effect at \"src/lib.rs\" line 13: the code there is removed or replaced by statement 1"),
        "{text}"
    );
}

#[test]
fn hole_bound_to_two_runs_is_false() {
    let old = "fn f(x: u8, y: u8) -> u8 { x + y }\n";
    let new = "fn f(x: u8, y: u8) -> u8 { x * 2 }\n";
    let intent = "file \"src/lib.rs\" { rewrite { $a + $a } => { $a * 2 } }";
    Case { old, new, intent }.not_equal("fits no site");
}

#[test]
fn hole_bound_twice_to_one_run_is_true() {
    let old = "fn f(x: u8) -> u8 { x + x }\n";
    let new = "fn f(x: u8) -> u8 { x * 2 }\n";
    let intent = "file \"src/lib.rs\" { rewrite { $a + $a } => { $a * 2 } }";
    Case { old, new, intent }.equal();
}

#[test]
fn rewrite_applies_at_each_site_and_binds_a_whole_node() {
    let old = "fn f(a: Option<u8>, b: Option<u8>) -> u8 { a.unwrap() + b.unwrap() }\n";
    let new = "fn f(a: Option<u8>, b: Option<u8>) -> u8 { a.expect(\"a\") + b.expect(\"a\") }\n";
    let intent = "file \"src/lib.rs\" { in fn f { rewrite { $x:expr.unwrap() } => { $x.expect(\"a\") } } }";
    Case { old, new, intent }.equal();
}

#[test]
fn rewrite_with_no_site_is_false() {
    let old = "fn f(a: u8) -> u8 { a }\n";
    let intent = "file \"src/lib.rs\" { rewrite { $x.unwrap() } => { $x.expect(\"a\") } }";
    Case { old, new: old, intent }.not_equal("fits no site");
}

#[test]
fn ident_hole_rejects_a_longer_node() {
    let old = "fn f() -> u8 { g.h.unwrap() }\n";
    let new = "fn f() -> u8 { g.h.expect(\"a\") }\n";
    let intent = "file \"src/lib.rs\" { rewrite { $x:ident.unwrap() } => { $x.expect(\"a\") } }";
    Case { old, new, intent }.not_equal("NOT EQUAL");
}

#[test]
fn add_after_an_anchor_and_at_the_end_of_an_impl() {
    let new = Box::leak(
        OLD.replace("        a * 2\n    }\n}", "        a * 2\n    }\n\n    pub fn put(&mut self) {}\n}")
            .replace("    pub level: u32,\n", "    pub level: u32,\n    pub room: u8,\n")
            .into_boxed_str(),
    );
    let intent = "file \"src/lib.rs\" {\n in impl { Gauge } { add { pub fn put(&mut self) {} } at end }\n in struct Gauge { add { pub room: u8, } after { pub level: u32, } }\n}";
    Case { old: OLD, new, intent }.equal();
}

#[test]
fn remove_an_item() {
    let new = "pub struct Gauge {\n    pub level: u32,\n}\n\nimpl Gauge {\n    pub fn get(&self) -> u32 {\n        let a = self.level + 1;\n        a * 2\n    }\n}\n";
    let intent = "file \"src/lib.rs\" { remove { pub fn depot($..p) -> u32 { $..body } } }";
    Case {
        old: OLD,
        new: Box::leak(format!("{new}\n").into_boxed_str()),
        intent,
    }
    .equal();
}

#[test]
fn move_with_an_inner_rename() {
    let old = "fn a() {}\nfn b(x: u8) -> u8 { x }\nfn c() {}\n";
    let new = "fn a() {}\nfn c() {}\nfn b(y: u8) -> u8 { y }\n";
    let intent = "file \"src/lib.rs\" { move { fn b($..p) -> u8 { $..body } } to after { fn c() {} } { rename x => y } }";
    Case { old, new, intent }.equal();
}

#[test]
fn rename_in_a_scope_only() {
    let old = "fn a(x: u8) -> u8 { x }\nfn b(x: u8) -> u8 { x }\n";
    let new = "fn a(y: u8) -> u8 { y }\nfn b(x: u8) -> u8 { x }\n";
    Case {
        old,
        new,
        intent: "file \"src/lib.rs\" { in fn a { rename x => y } }",
    }
    .equal();
    Case {
        old,
        new,
        intent: "file \"src/lib.rs\" { rename x => y }",
    }
    .not_equal("first token that differs");
}

#[test]
fn comment_change() {
    let old = "// the old note\nfn a() {}\n";
    let new = "// the new note\nfn a() {}\n";
    Case {
        old,
        new,
        intent: "file \"src/lib.rs\" { comment \"old note\" => \"// the new note\" }",
    }
    .equal();
    Case {
        old,
        new,
        intent: "file \"src/lib.rs\" { }",
    }
    .not_equal("a plain comment differs");
}

#[test]
fn doc_comment_is_a_token() {
    let old = "/// One.\nfn a() {}\n";
    let new = "/// Two.\nfn a() {}\n";
    Case {
        old,
        new,
        intent: "file \"src/lib.rs\" { replace { /// One.\n } => { /// Two.\n } }",
    }
    .equal();
    Case {
        old,
        new,
        intent: "file \"src/lib.rs\" { }",
    }
    .not_equal("`/// Two.`");
}
