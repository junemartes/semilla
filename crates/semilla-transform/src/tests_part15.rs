//! The tests of the property of the review view: it prints each changed line of the two trees
//! one time, also for code that moves into new code or out of removed code with an inner edit.

use crate::tests_mapping::Trees;

/// The view of an accepted file, and the last line of its property.
fn view(trees: &Trees, text: &str) -> (String, String) {
    let verdict = trees.mapping(text).check();
    assert!(verdict.accepted(), "{}", verdict.report());
    let lines = verdict.view_lines().map_or_else(String::new, |lines| lines.text());
    (verdict.review().unwrap_or_default(), lines)
}

/// The statement of a wrap with a replace inside: one old line and one new line are changed.
#[test]
fn a_wrapped_statement_with_an_inner_replace_is_changed_not_new() {
    let old = "fn f(dir: u8) -> Vec<u8> {\n    let mut out = Vec::new();\n    out.push(dir);\n    out\n}\n";
    let new =
        "fn f(dir: u8) -> Vec<u8> {\n    let mut out = Vec::new();\n    let d = dir + 1;\n    if d > 1 {\n        out.push(d);\n    }\n    out\n}\n";
    let intent = "add { let d = dir + 1; } after { let mut out = Vec::new(); }\nwrap { out.push(dir); } => { if d > 1 { … } } { replace { push(dir) } => { push(d) } }";
    let (text, lines) = view(&Trees::of(old, new), intent);
    assert!(lines.contains("view lines: complete"), "{lines}\n{text}");
    assert!(
        text.contains("-    3  out.push(«dir»);") && text.contains("+    5      out.push(«d»);"),
        "{text}"
    );
}

/// A changed plain comment above an item shows its line under its statement.
#[test]
fn a_changed_comment_above_an_item_shows_its_line() {
    let (text, lines) = view(
        &Trees::of("// the old note\nfn a() {}\n", "// the new note\nfn a() {}\n"),
        "comment \"old note\" => \"// the new note\"",
    );
    assert!(lines.contains("view lines: complete (1 old, 1 new)"), "{lines}\n{text}");
    assert!(
        text.contains("-    1  // the old note") && text.contains("+    1  // the new note"),
        "{text}"
    );
}

/// A removed run of attributes in the input of a macro takes no separator.
#[test]
fn a_removed_attribute_in_a_macro_input_keeps_the_separators() {
    let old = "table!(\n    A = 1,\n    #[cfg(unix)]\n    B = 2,\n);\n";
    let new = "table!(\n    A = 1,\n    B = 2,\n);\n";
    let (_, lines) = view(&Trees::of(old, new), "remove { #[cfg(unix)] }");
    assert!(lines.contains("view lines: complete (1 old, 0 new)"), "{lines}");
    // Control: a removed element with no `,` after it at the end of the input takes the one before it.
    let (_, lines) = view(&Trees::of("t!(A = 1, B = 2);\n", "t!(A = 1);\n"), "remove { B = 2 }");
    assert!(lines.contains("view lines: complete"), "{lines}");
}
