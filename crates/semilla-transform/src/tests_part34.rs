//! The tests of the elements of a macro input, the place of an equal element, the view lines
//! of a moved node, `refine` with false statements, and the leaves of a `use` tree.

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

#[test]
fn an_added_field_in_a_macro_input_goes_to_its_place_among_the_fields() {
    let old = "fn t() {\n    let v = vec![Cmp { graphs: Vec::new(), done: f(Vec::new(), 1) }];\n    let w = Cmp { graphs: Vec::new(), done: f(Vec::new(), 1) };\n}\n";
    let new = "fn t() {\n    let v = vec![Cmp { calls: Vec::new(), graphs: Vec::new(), done: f(Vec::new(), 1) }];\n    let w = Cmp { calls: Vec::new(), graphs: Vec::new(), done: f(Vec::new(), 1) };\n}\n";
    Lib::of(old, new).equal(&step("    add { calls: Vec::new() }\n"));
}

#[test]
fn an_added_last_field_and_an_added_argument_in_a_macro_input_go_to_their_place() {
    let old = "fn t() {\n    let u = vec![Cmp { graphs: Vec::new() }];\n    let s = format!(\"{} {}\", a, c);\n}\n";
    let new = "fn t() {\n    let u = vec![Cmp { graphs: Vec::new(), more: 2 }];\n    let s = format!(\"{} {}\", a, b, c);\n}\n";
    Lib::of(old, new).equal(&step("    add { more: 2 }\n    add { b }\n"));
}

#[test]
fn an_added_token_inside_an_element_of_a_macro_input_keeps_its_anchor() {
    let old = "fn t() {\n    assert!(lib.accepts(text), \"{}\", text);\n}\n";
    let new = "fn t() {\n    assert!(!lib.accepts(text), \"{}\", text);\n}\n";
    Lib::of(old, new).equal(&step("    add { ! } before { lib.accepts(text) }\n"));
}

#[test]
fn an_equal_parameter_of_a_different_closure_is_no_kept_element() {
    let old = "fn t(new: &S) -> Option<I> {\n    let item = new.all().filter(|node| node.ok()).find_map(|node| I::of(node));\n    item\n}\n";
    let new = "fn t(new: &S) -> Option<I> {\n    let item = new.nodes().iter().find_map(|node| I::of(node.clone()));\n    item\n}\n";
    let text = step(
        "    replace { new.all().filter(|node| node.ok()).find_map(|node| I::of(node)) } => { new.nodes().iter().find_map(|node| I::of(node.clone())) }\n",
    );
    let report = Lib::of(old, new).report(&text);
    assert!(report.contains("(old column 61, new column 45)"), "{report}");
    assert!(!report.contains("filter(|$keep1|"), "{report}");
}

#[test]
fn an_equal_parameter_at_a_new_index_of_its_list_is_still_kept() {
    let old = "fn u(a: u8) -> u8 {\n    let x = a + 1;\n    x\n}\nfn w() {\n    run(|a, b| a + b);\n}\n";
    let new = "fn u(b: u16, a: u8) -> u16 {\n    let x = a + 1;\n    x.into()\n}\nfn w() {\n    run(|a, b| a * b);\n}\n";
    let report = Lib::of(old, new).report(&step("    replace fn u\n    replace { |a, b| a + b } => { |a, b| a * b }\n"));
    assert!(report.contains("keep: old line 1 = new line 1: `a: u8`"), "{report}");
    assert!(
        report.contains("replace { |$keep1, $keep2| a + b } => { |$keep1, $keep2| a * b }"),
        "{report}"
    );
}

/// The view lines of an accepted change of two trees, each a map of a path to a text.
fn two_file_lines(old: &[(&str, &str)], new: &[(&str, &str)], text: &str) -> String {
    let files = |list: &[(&str, &str)]| Files::from_texts(list.iter().map(|(path, body)| ((*path).to_string(), (*body).to_string())).collect());
    let (old, new) = (files(old), files(new));
    let verdict = Mapping { old: &old, new: &new, text }.check();
    assert!(verdict.accepted(), "{}", verdict.report());
    verdict.view_lines().map_or_else(String::new, |lines| lines.text())
}

/// A `match` that moves out of `let form` into a new function of a new impl in a file that the
/// view prints first, with an inner edit of each arm.
const MATCH_OLD: &str = "pub struct C {\n    kind: String,\n    name: String,\n}\n\npub fn call(call: &C) -> String {\n    let form = match call.kind.as_str() {\n        \"bang\" => format!(\"{}!\", call.name),\n        \"attr\" => format!(\"#[{}]\", call.name),\n        kind => format!(\"{kind} {}\", call.name),\n    };\n    form\n}\n";
const MATCH_NEW: &str =
    "pub struct C {\n    kind: String,\n    name: String,\n}\n\npub fn call(call: &C) -> String {\n    let form = call.form();\n    form\n}\n";
const MATCH_IMPL: &str = "use crate::C;\n\nimpl C {\n    pub fn new() -> C {\n        C { kind: String::new(), name: String::new() }\n    }\n\n    fn form(&self) -> String {\n        match self.kind.as_str() {\n            \"bang\" => format!(\"{}!\", self.name),\n            \"attr\" => format!(\"#[{}]\", self.name),\n            kind => format!(\"{kind} {}\", self.name),\n        }\n    }\n}\n";

#[test]
fn the_old_arms_of_a_moved_and_changed_match_print_one_time() {
    let text = "step \"s\" {\n    file \"z.rs\" {\n        move { match call.kind.as_str() { … } } => { call.form() } to fn form in impl { C } in file \"b.rs\" {\n            rewrite { call.$f } => { self.$f }\n        }\n    }\n    in file \"b.rs\" {\n        add { use crate::C; }\n        add impl { C }\n    }\n}\n";
    let lines = two_file_lines(&[("z.rs", MATCH_OLD)], &[("z.rs", MATCH_NEW), ("b.rs", MATCH_IMPL)], text);
    assert!(lines.contains("view lines: complete"), "{lines}");
    // Control: the view prints the source file first; the moved arms show there.
    let text = text.replace("z.rs", "a.rs");
    let lines = two_file_lines(&[("a.rs", MATCH_OLD)], &[("a.rs", MATCH_NEW), ("b.rs", MATCH_IMPL)], &text);
    assert!(lines.contains("view lines: complete"), "{lines}");
}

#[test]
fn a_false_statement_in_a_different_file_does_not_stop_the_forms_of_refine() {
    let files = |a: &str, b: &str| {
        Files::from_texts(BTreeMap::from([
            ("src/lib.rs".to_string(), a.to_string()),
            ("src/b.rs".to_string(), b.to_string()),
        ]))
    };
    let old = files("pub fn f(v: Option<u8>) -> u8 {\n    v.map_or(0, |x| x + 1)\n}\n", "pub fn g() {}\n");
    let new = files(
        "pub fn f(v: Option<u8>) -> u8 {\n    v.map(|x| x + 1).unwrap_or(7)\n}\n",
        "pub fn g() { h(); }\n",
    );
    let text = "step \"s\" {\n    file \"src/lib.rs\" {\n        replace { v.map_or(0, |x| x + 1) } => { v.map(|x| x + 1).unwrap_or(7) }\n    }\n    file \"src/b.rs\" {\n        add { k(); }\n    }\n}\n";
    let verdict = Mapping { old: &old, new: &new, text }.check();
    assert!(verdict.report().contains("add: FALSE"), "{}", verdict.report());
    let refined = verdict.refined().unwrap_or_else(|| panic!("no refined text: {}", verdict.report()));
    assert!(
        refined.contains("v.map($keep1).unwrap_or(7)") && refined.contains("add { k(); }"),
        "{refined}"
    );
    let again = Mapping {
        old: &old,
        new: &new,
        text: &refined,
    }
    .check();
    assert!(
        !again.report().contains("COARSE: it") && again.report().contains("add: FALSE"),
        "{}",
        again.report()
    );
}

#[test]
fn an_item_added_after_an_item_of_a_macro_input_with_no_comma_keeps_its_anchor() {
    // A token tree with no `,` has no runs as elements: the anchor names its child nodes.
    let old = "m! {\n    mod unix;\n}\n";
    let new = "m! {\n    mod unix;\n    mod extra;\n}\n";
    Lib::of(old, new).equal(&step("    add { mod extra; } after { mod unix; }\n"));
}
