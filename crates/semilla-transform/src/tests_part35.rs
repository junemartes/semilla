//! The tests of the leaves of a `use` tree as list elements, the scope of a `use` item, and
//! the braces that follow the count of the leaves.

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

    /// The report of a check that accepts the file.
    fn equal(&self, text: &str) -> String {
        let report = self.report(text);
        assert!(report.contains("result: EQUAL"), "{report}");
        report
    }
}

/// One step that holds the statements.
fn step(body: &str) -> String {
    format!("step \"s\" {{\n{body}}}\n")
}

const ONE: &str = "use a::B;\nuse x::B;\n\nfn f() {}\n";
const TWO: &str = "use a::{B, C};\nuse x::B;\n\nfn f() {}\n";

#[test]
fn an_added_leaf_after_a_leaf_with_no_braces_makes_a_group() {
    let lib = Lib::of(ONE, TWO);
    lib.equal(&step("    in use { a::B } {\n        add { C } after { B }\n    }\n"));
    lib.equal(&step("    in stmt { use a::B } {\n        add { C } after { B }\n    }\n"));
    lib.equal(&step("    in use a {\n        add { C } after { B }\n    }\n"));
}

#[test]
fn an_added_leaf_before_a_leaf_with_no_braces_makes_a_group_in_that_order() {
    let new = "use a::{A, B};\nuse x::B;\n\nfn f() {}\n";
    let lib = Lib::of(ONE, new);
    lib.equal(&step("    in use a {\n        add { A } before { B }\n    }\n"));
    let report = lib.report(&step("    in use a {\n        add { A } after { B }\n    }\n"));
    assert!(report.contains("add: FALSE: the node of new line 1 is at a wrong place"), "{report}");
}

#[test]
fn a_removed_leaf_of_a_group_of_two_takes_the_braces_away() {
    let lib = Lib::of(TWO, ONE);
    lib.equal(&step("    in use a {\n        remove { C }\n    }\n"));
    // Control: the leaf `self` needs its braces, so the group stays.
    let old = "use a::{self, C};\n\nfn f() {}\n";
    let new = "use a::{self};\n\nfn f() {}\n";
    Lib::of(old, new).equal(&step("    remove { C }\n"));
    // Control: a group of one leaf in the new tree is a statement of its own.
    let report = Lib::of(TWO, "use a::{B};\nuse x::B;\n\nfn f() {}\n").report(&step("    remove { C }\n"));
    assert!(report.contains("DIFFERS"), "{report}");
}

#[test]
fn a_replace_that_writes_a_kept_leaf_again_is_coarse_with_the_form_of_the_leaf() {
    let report = Lib::of(ONE, TWO).report(&step("    replace { use a::B; } => { use a::{B, C}; }\n"));
    assert!(report.contains("result: COARSE"), "{report}");
    assert!(report.contains("in use { a::B } {"), "{report}");
    assert!(report.contains("add { C } after { B }"), "{report}");
    let report = Lib::of(TWO, ONE).report(&step("    replace { use a::{B, C}; } => { use a::B; }\n"));
    assert!(report.contains("remove { C }"), "{report}");
}

#[test]
fn a_leaf_with_a_rename_is_one_element_and_an_anchor() {
    let old = "use a::B as X;\n\nfn f() {}\n";
    let new = "use a::{B as X, C};\n\nfn f() {}\n";
    Lib::of(old, new).equal(&step("    add { C } after { B as X }\n"));
}

#[test]
fn a_new_path_of_a_leaf_is_a_change_of_the_item_and_a_kept_leaf() {
    // Control: the leaf keeps its tokens and its place, and the path before it changes.
    let old = "use a::B;\n\nfn f() {}\n";
    let new = "use z::B;\n\nfn f() {}\n";
    let lib = Lib::of(old, new);
    let report = lib.report(&step("    replace { use a::B; } => { use z::B; }\n"));
    assert!(report.contains("result: COARSE"), "{report}");
    lib.equal(&step("    replace { use a::$k; } => { use z::$k; }\n"));
}
