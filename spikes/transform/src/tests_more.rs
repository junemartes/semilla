//! The tests of the scopes, of the errors of the intent file, of the files, and of the
//! inventory.

use crate::tests::Case;

const OLD: &str = "struct Gauge;\nimpl Gauge {\n    fn get(&self) -> u8 { 1 }\n}\nimpl Clone for Gauge {\n    fn clone(&self) -> Self { Gauge }\n}\nfn get() -> u8 { 1 }\n";

#[test]
fn impl_scope_by_its_header() {
    let new = Box::leak(
        OLD.replace("fn clone(&self) -> Self { Gauge }", "fn clone(&self) -> Self { Self }")
            .into_boxed_str(),
    );
    let intent = "file \"src/lib.rs\" { in impl { Clone for Gauge } { in fn clone { replace { Gauge } => { Self } } } }";
    Case { old: OLD, new, intent }.equal();
}

#[test]
fn scope_that_is_not_found_lists_the_candidates() {
    let intent = "file \"src/lib.rs\" { in impl { Copy for Gauge } { replace { 1 } => { 2 } } }";
    Case { old: OLD, new: OLD, intent }
        .not_equal("the candidates: in impl {Gauge} (\"src/lib.rs\" line 2), in impl {Clone for Gauge} (\"src/lib.rs\" line 5)");
}

#[test]
fn ambiguous_scope_and_pattern_list_their_lines() {
    let intent = "file \"src/lib.rs\" { in fn get { replace { 1 } => { 2 } } }";
    Case { old: OLD, new: OLD, intent }.not_equal("fits 2 sites, at \"src/lib.rs\" line 3, \"src/lib.rs\" line 8");
    let intent = "file \"src/lib.rs\" { replace { { 1 } } => { { 2 } } }";
    Case { old: OLD, new: OLD, intent }.not_equal("fits 2 sites, at \"src/lib.rs\" line 3, \"src/lib.rs\" line 8");
}

#[test]
fn a_scope_with_two_items_is_two_places() {
    let old = "struct G;\nimpl G {\n    fn a() -> u8 { 1 }\n}\nimpl G {\n    fn b() -> u8 { 1 }\n}\n";
    let new = "struct G;\nimpl G {\n    fn a() -> u8 { 1 }\n}\nimpl G {\n    fn b() -> u8 { 2 }\n}\n";
    Case {
        old,
        new,
        intent: "file \"src/lib.rs\" { in impl { G } { in fn b { replace { 1 } => { 2 } } } }",
    }
    .equal();
    Case {
        old,
        new,
        intent: "file \"src/lib.rs\" { in impl { G } { replace { fn b() -> u8 { 1 } } => { fn b() -> u8 { 2 } } } }",
    }
    .equal();
}

#[test]
fn a_parse_error_keeps_the_other_statements() {
    let new = Box::leak(OLD.replace("fn get() -> u8 { 1 }", "fn get() -> u8 { 3 }").into_boxed_str());
    let intent = "file \"src/lib.rs\" {\n replace { 1 } => oops;\n in fn get { replace { 7 } => { 3 } }\n in impl { Gauge } { in fn get { replace { 1 } => { 1 } } }\n}";
    let (text, equal) = Case { old: OLD, new, intent }.check();
    assert!(!equal);
    assert!(text.contains("intent line 2: a block `{ … }` expected, found `oops` (line 2)"), "{text}");
    assert!(text.contains("statement 2 (intent line 4) replace: true"), "{text}");
}

#[test]
fn a_false_statement_does_not_change_a_different_one() {
    let new = Box::leak(OLD.replace("fn get() -> u8 { 1 }", "fn get() -> u8 { 3 }").into_boxed_str());
    let intent = "file \"src/lib.rs\" { replace { fn get() -> u8 { 1 } } => { fn get() -> u8 { 3 } } replace { nothing here } => { x } }";
    let (text, _) = Case { old: OLD, new, intent }.check();
    assert!(
        text.contains("statement 1 (intent line 1) replace: true at \"src/lib.rs\" line 8"),
        "{text}"
    );
    assert!(text.contains("statement 2 (intent line 1) replace: FALSE"), "{text}");
}

#[test]
fn a_statement_with_no_file_applies_in_each_file() {
    let new = Box::leak(OLD.replace("{ 1 }", "{ 2 }").into_boxed_str());
    Case {
        old: OLD,
        new,
        intent: "step \"Two.\" { rewrite { { 1 } } => { { 2 } } }",
    }
    .equal();
}

#[test]
fn a_file_that_the_new_tree_lacks_needs_a_statement() {
    let old = "fn a() {}\n";
    let (text, equal) = Case {
        old,
        new: old,
        intent: "remove file \"src/lib.rs\"",
    }
    .check();
    assert!(!equal);
    assert!(text.contains("the old tree must have the file and the new tree must not"), "{text}");
}

#[test]
fn a_layout_change_is_equal() {
    let old = "fn a() -> u8 { 1 }\n";
    let new = "fn a() -> u8 {\n    1\n}\n";
    Case { old, new, intent: "" }.equal();
}

#[test]
fn run_hole_stays_in_its_group() {
    let old = "fn a(x: u8) {}\nfn b() {}\n";
    let new = "fn a(x: u8, y: u8) {}\nfn b() {}\n";
    Case {
        old,
        new,
        intent: "file \"src/lib.rs\" { replace { fn a($..p) } => { fn a($..p, y: u8) } }",
    }
    .equal();
}

#[test]
fn inventory_names_each_unit_that_is_not_mapped() {
    let new = "struct Gauge;\nimpl Gauge {\n    fn get(&self) -> u8 { 2 }\n    fn put(&self) {}\n}\nimpl Clone for Gauge {\n    fn clone(&self) -> Self { Gauge }\n}\n";
    let text = Case { old: OLD, new, intent: "" }.inventory();
    assert!(
        text.contains("CHANGED: file \"src/lib.rs\" in impl {Gauge} in fn get (result lines 3-3; new lines 3-3)"),
        "{text}"
    );
    assert!(text.contains("part not in new (result line 3): { 1 }"), "{text}");
    assert!(
        text.contains("NEW, NOT MAPPED: file \"src/lib.rs\" in impl {Gauge} in fn put (new lines 4-4)"),
        "{text}"
    );
    assert!(text.contains("NOT IN NEW: file \"src/lib.rs\" in fn get (result lines 8-8)"), "{text}");
}

#[test]
fn macro_text_keeps_its_dollar_signs() {
    let old = "macro_rules! m {\n    ($( $(#[$cfg:meta])* fn $f:ident; )*) => { $( $(#[$cfg])* fn $f() {} )* };\n}\n";
    let new = "macro_rules! m {\n    ($( fn $f:ident; )*) => { $( fn $f() {} )* };\n}\nmacro_rules! n {\n    ($t:ty) => {};\n}\n";
    let intent = "file \"src/lib.rs\" {\n rewrite { $$(#[$$cfg:meta])* fn } => { fn }\n rewrite { $$(#[$$cfg])* fn } => { fn }\n add { macro_rules! n { ($t:ty) => {}; } } at end\n}";
    Case { old, new, intent }.equal();
    let intent = "file \"src/lib.rs\" { rewrite { $(#[$cfg:meta])* fn } => { fn } }";
    Case { old, new: old, intent }.not_equal("FALSE");
}
