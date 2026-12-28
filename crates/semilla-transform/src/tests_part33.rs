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
}

/// A closure that stays whole while its call changes.
const MAP_OR: &str = "pub fn f(v: Option<u8>) -> u8 {\n    v.map_or(0, |x| x + 1)\n}\n";
const MAP_UNWRAP: &str = "pub fn f(v: Option<u8>) -> u8 {\n    v.map(|x| x + 1).unwrap_or(7)\n}\n";

#[test]
fn the_statement_with_the_hole_is_accepted_as_it_is() {
    // Control: the form that the answer gives is no coarse statement.
    let lib = Lib::of(MAP_OR, MAP_UNWRAP);
    let report = lib.report("step \"s\" {\n    replace { v.map_or(0, $c) } => { v.map($c).unwrap_or(7) }\n}\n");
    assert!(report.contains("result: EQUAL"), "{report}");
}

#[test]
fn a_statement_with_no_equal_element_is_no_unit() {
    // Control: no element stays, so the statement is not coarse.
    let lib = Lib::of(MAP_OR, "pub fn f(v: Option<u8>) -> u8 {\n    v.unwrap_or(7)\n}\n");
    let report = lib.report("step \"s\" {\n    replace { v.map_or(0, |x| x + 1) } => { v.unwrap_or(7) }\n}\n");
    assert!(report.contains("result: EQUAL"), "{report}");
}

#[test]
fn a_source_shares_its_tables_with_its_copies() {
    let src = crate::source::Source::parse("mod m { fn a() {} }\nstruct S;\n", semilla_syntax::lang::Lang::Rust);
    let copy = src.clone();
    let names: Vec<&str> = copy.items().iter().map(|item| item.name.as_str()).collect();
    assert_eq!(names, ["m", "a", "S"]);
    assert!(std::ptr::eq(src.items(), copy.items()));
    let block = src.node_of((2, 10), semilla_syntax::rs::SyntaxKind::ITEM_LIST);
    assert!(block.is_some_and(|node| node.text() == "{ fn a() {} }"));
}
