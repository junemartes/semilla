//! The tests of the finer forms of the rule of equal elements: the trials check them, the
//! answer prints the accepted one, and `refine` writes it; and the time of the tables of a tree.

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

    /// The refined text of a coarse file; the check accepts it.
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

/// A closure that stays whole while its call changes.
const MAP_OR: &str = "pub fn f(v: Option<u8>) -> u8 {\n    v.map_or(0, |x| x + 1)\n}\n";
const MAP_UNWRAP: &str = "pub fn f(v: Option<u8>) -> u8 {\n    v.map(|x| x + 1).unwrap_or(7)\n}\n";

#[test]
fn a_closure_that_stays_gets_a_hole_in_the_finer_form() {
    let lib = Lib::of(MAP_OR, MAP_UNWRAP);
    let text = "step \"s\" {\n    replace { v.map_or(0, |x| x + 1) } => { v.map(|x| x + 1).unwrap_or(7) }\n}\n";
    let report = lib.report(text);
    assert!(report.contains("COARSE"), "{report}");
    assert!(
        report.contains("a finer form (the check accepts it in place of this statement)"),
        "{report}"
    );
    let refined = lib.refined(text);
    assert!(
        refined.contains("v.map_or(0, $keep1)") && refined.contains("v.map($keep1).unwrap_or(7)"),
        "{refined}"
    );
}

#[test]
fn the_statement_with_the_hole_is_accepted_as_it_is() {
    // Control: the form that the answer gives is no coarse statement.
    let lib = Lib::of(MAP_OR, MAP_UNWRAP);
    let report = lib.report("step \"s\" {\n    replace { v.map_or(0, $c) } => { v.map($c).unwrap_or(7) }\n}\n");
    assert!(report.contains("result: EQUAL"), "{report}");
}

#[test]
fn a_parameter_that_stays_gets_a_hole_at_its_place() {
    // The parameter text occurs two times in the new site: the hole goes at the occurrence of
    // the equal element, the parameter of the closure at the same place of the chain (the
    // argument of the call before `collect`), not at a text that the statement writes again.
    let old = "pub fn f(v: &[u8]) -> Vec<u8> {\n    v.iter().filter_map(|n| Some(*n + 1)).collect()\n}\n";
    let new = "pub fn f(v: &[u8]) -> Vec<u8> {\n    v.iter().filter(|n| **n > 0).map(|n| *n + 2).collect()\n}\n";
    let lib = Lib::of(old, new);
    let text = "step \"s\" {\n    replace { v.iter().filter_map(|n| Some(*n + 1)) } => { v.iter().filter(|n| **n > 0).map(|n| *n + 2) }\n}\n";
    let refined = lib.refined(text);
    assert!(
        refined.contains("filter_map(|$keep1|") && refined.contains("map(|$keep1| *n + 2)"),
        "{refined}"
    );
}

#[test]
fn a_statement_with_no_equal_element_is_no_unit() {
    // Control: no element stays, so the statement is not coarse.
    let lib = Lib::of(MAP_OR, "pub fn f(v: Option<u8>) -> u8 {\n    v.unwrap_or(7)\n}\n");
    let report = lib.report("step \"s\" {\n    replace { v.map_or(0, |x| x + 1) } => { v.unwrap_or(7) }\n}\n");
    assert!(report.contains("result: EQUAL"), "{report}");
}

#[test]
fn a_coarse_answer_shows_also_when_a_different_file_differs() {
    // The coarse rule runs on the files whose result equals the new file; the trials of the
    // forms run there too.
    let files = |a: &str, b: &str| {
        Files::from_texts(BTreeMap::from([
            ("src/lib.rs".to_string(), a.to_string()),
            ("src/b.rs".to_string(), b.to_string()),
        ]))
    };
    let (old, new) = (files(MAP_OR, "pub fn g() {}\n"), files(MAP_UNWRAP, "pub fn g() { h(); }\n"));
    let text = "step \"s\" {\n    file \"src/lib.rs\" {\n        replace { v.map_or(0, |x| x + 1) } => { v.map(|x| x + 1).unwrap_or(7) }\n    }\n}\n";
    let report = Mapping { old: &old, new: &new, text }.check().report().to_string();
    assert!(report.contains("NOT EQUAL") && report.contains("v.map($keep1).unwrap_or(7)"), "{report}");
}

#[test]
fn a_source_shares_its_tables_with_its_copies() {
    let src = crate::source::Source::parse("mod m { fn a() {} }\nstruct S;\n");
    let copy = src.clone();
    let names: Vec<&str> = copy.items().iter().map(|item| item.name.as_str()).collect();
    assert_eq!(names, ["m", "a", "S"]);
    assert!(std::ptr::eq(src.items(), copy.items()));
    let block = src.node_of((2, 10), semilla_syntax::rs::SyntaxKind::ITEM_LIST);
    assert!(block.is_some_and(|node| node.text() == "{ fn a() {} }"));
}
