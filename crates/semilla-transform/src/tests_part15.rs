//! The tests of the property of the review view: it prints each changed line of the two trees
//! one time, also for code that moves into new code or out of removed code with an inner edit.

use crate::tests_mapping::Trees;

const FLAT: &str = "pub struct Tool {\n    pub n: u32,\n}\n\nimpl Tool {\n    pub fn b(&self) -> u32 {\n        self.n.wrapping_add(1)\n    }\n}\n";
const NESTED: &str = "pub struct Tool {\n    pub n: u32,\n}\n\nmod ops {\n    impl super::Tool {\n        pub fn b(&self) -> u32 {\n            self.n.wrapping_add(2)\n        }\n    }\n}\n";
const WRAP: &str = "wrap { impl Tool … } => { mod ops { … } }\nin impl { Tool } { replace { Tool } => { super::Tool } replace { 1 } => { 2 } }";

/// The view of an accepted file, and the last line of its property.
fn view(trees: &Trees, text: &str) -> (String, String) {
    let verdict = trees.mapping(text).check();
    assert!(verdict.accepted(), "{}", verdict.report());
    let lines = verdict.view_lines().map_or_else(String::new, |lines| lines.text());
    (verdict.review().unwrap_or_default(), lines)
}

/// A wrap with inner edits: the old lines that the inner statements change show with `-`, and
/// the lines count as changed, not as new.
#[test]
fn a_wrap_with_an_inner_replace_shows_the_old_lines() {
    let (text, lines) = view(&Trees::of(FLAT, NESTED), WRAP);
    assert!(lines.contains("view lines: complete (2 old, 4 new)"), "{lines}\n{text}");
    for wanted in [
        "+    6  impl {+super::+}Tool {",
        "-    7  self.n.wrapping_add([-1-])",
        "+    8      self.n.wrapping_add({+2+})",
    ] {
        assert!(text.contains(wanted), "`{wanted}` is not in:\n{text}");
    }
    assert!(
        text.contains("(new 2, moved 1)") && text.contains("[3] replace { 1 } => { 2 }  (changed -1 +1)"),
        "{text}"
    );
    // Control: the same move with no inner edit of a line keeps each moved line.
    let same = NESTED.replace("wrapping_add(2)", "wrapping_add(1)");
    let (text, lines) = view(
        &Trees::of(FLAT, &same),
        "wrap { impl Tool … } => { mod ops { … } }\nin impl { Tool } { replace { Tool } => { super::Tool } }",
    );
    assert!(lines.contains("view lines: complete (1 old, 3 new)"), "{lines}\n{text}");
    assert!(!text.contains("wrapping_add(1)\n") || !text.contains("-    7"), "{text}");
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
        text.contains("-    3  out.push([-dir-]);") && text.contains("+    5      out.push({+d+});"),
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

/// A moved impl that loses a method: the line diff pairs lines by their tokens, so the lines
/// that stay are kept and the removed method shows one time.
#[test]
fn the_lines_of_a_moved_pair_follow_the_tokens() {
    let old =
        "impl G {\n    fn get(&self) -> u8 {\n        self.level\n    }\n\n    fn max(&self) -> u8 {\n        self.level\n    }\n}\n\nmod m {}\n";
    let new = "mod m {\n    impl G {\n        fn get(&self) -> u8 {\n            self.level\n        }\n    }\n}\n";
    let (text, lines) = view(&Trees::of(old, new), "move { impl G { … } } to mod m { remove fn max }");
    assert!(lines.contains("view lines: complete"), "{lines}\n{text}");
    assert_eq!(text.matches("fn max(&self)").count(), 1, "{text}");
    assert!(!text.contains("-    3"), "{text}");
}
