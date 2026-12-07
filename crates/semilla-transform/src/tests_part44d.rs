//! The tests of the separators in the review data: a `,` that goes or comes with a list element
//! is a part of that element for the kind of a change (a removed, an added, or a moved node).

use crate::files::Files;
use crate::mapping::Mapping;

/// Two trees with one file `src/lib.rs`.
struct Trees {
    old: Files,
    new: Files,
}

impl Trees {
    fn of(old: &str, new: &str) -> Trees {
        let files = |text: &str| Files::from_texts([("src/lib.rs".to_string(), text.to_string())].into_iter().collect());
        Trees {
            old: files(old),
            new: files(new),
        }
    }

    /// The review view of an accepted file.
    fn review(&self, text: &str) -> String {
        let mapping = Mapping {
            old: &self.old,
            new: &self.new,
            text,
        };
        mapping.check().review().unwrap_or_default()
    }
}

/// The review view of an accepted file `src/lib.rs`.
fn review(old: &str, new: &str, text: &str) -> String {
    Trees::of(old, new).review(text)
}

/// A `remove` of the last field with its `,` shows a removed block, not a changed block of the
/// struct: the `,` of the line goes with the field.
#[test]
fn a_removed_last_field_with_its_comma_is_a_removed_block() {
    let old = "#[derive(Clone)]\npub struct Point {\n    pub x: i32,\n    pub y: i32,\n}\n";
    let new = "#[derive(Clone)]\npub struct Point {\n    pub x: i32,\n}\n";
    let view = review(old, new, "file \"src/lib.rs\" {\n    remove { pub y: i32 }\n}\n");
    assert!(view.contains("lines: new 0, removed 1, changed -0 +0"), "{view}");
    assert!(view.contains("(removed 1)"), "{view}");
    assert!(view.contains("- src/lib.rs:4 struct Point\n"), "{view}");
}

/// The same for a field in the middle: the `,` after the removed field goes with it.
#[test]
fn a_removed_middle_field_with_its_comma_is_a_removed_block() {
    let old = "pub struct P {\n    pub x: i32,\n    pub y: i32,\n    pub z: i32,\n}\n";
    let new = "pub struct P {\n    pub x: i32,\n    pub z: i32,\n}\n";
    let view = review(old, new, "remove { pub y: i32 }\n");
    assert!(view.contains("(removed 1)"), "{view}");
    assert!(view.contains("- src/lib.rs:3 struct P\n"), "{view}");
}

/// The control: a removed parameter on a line with code that stays is a changed line. The
/// `,` stays a token of the list, so the view shows the old line with its marks, and the new
/// line, which holds no token that the statement makes, as context after it.
#[test]
fn a_removed_parameter_on_a_line_that_stays_is_a_changed_line() {
    let view = review("fn f(a: u8, b: u8, c: u8) {}\n", "fn f(a: u8, c: u8) {}\n", "remove { b: u8 }\n");
    assert!(view.contains("(changed -1 +0)"), "{view}");
    assert!(
        view.contains("    -    1  fn f(a: u8, [-b: u8,-] c: u8) {}\n         1  fn f(a: u8, c: u8) {}\n"),
        "{view}"
    );
    assert!(view.contains("src/lib.rs:1 -> 1 fn f\n"), "{view}");
}

/// An added last field with its trailing `,` shows an added block: the `,` comes with the field.
#[test]
fn an_added_last_field_with_its_comma_is_an_added_block() {
    let old = "pub struct P {\n    pub x: i32,\n}\n";
    let new = "pub struct P {\n    pub x: i32,\n    pub y: i32,\n}\n";
    let view = review(old, new, "add { pub y: i32 }\n");
    assert!(view.contains("(new 1)"), "{view}");
    assert!(view.contains("+ src/lib.rs:3 struct P\n"), "{view}");
}

/// A field that a move carries to a different struct with its `,` shows a moved block, and
/// the two structs show no changed block.
#[test]
fn a_moved_field_with_its_comma_is_a_moved_block() {
    let old = "pub struct P {\n    pub a: u8,\n    pub b: u32,\n    pub c: u32,\n}\npub struct Q {\n    pub d: u8,\n}\n";
    let new = "pub struct P {\n    pub a: u8,\n    pub c: u32,\n}\npub struct Q {\n    pub d: u8,\n    pub b: u32,\n}\n";
    let view = review(old, new, "move { pub b: u32 } to after { pub d: u8 }\n");
    assert!(view.contains("moved src/lib.rs:3 struct P -> src/lib.rs:7 struct Q\n"), "{view}");
    assert!(!view.contains("-> 1-4 struct P"), "{view}");
}

/// The property of a pair "moved" leaves out a trailing `,`: the `,` at the end of the arms of
/// a match that a `wrap` holds in its `…` is the image of the old `,`, and the compare does not
/// count it, so it is no kept token of the moved match.
#[test]
fn a_moved_pair_with_a_kept_trailing_comma_agrees_with_the_origins() {
    let old = "fn f(x: u8) {\n    match x {\n        0 => a(),\n        _ => b(),\n    }\n}\n";
    let new = "fn f(x: u8) {\n    if c {\n        match x {\n            0 => a(),\n            _ => b(),\n        }\n    }\n}\n";
    let trees = Trees::of(old, new);
    let verdict = Mapping {
        old: &trees.old,
        new: &trees.new,
        text: "wrap { match x { … } } => { if c { … } }\n",
    }
    .check();
    assert!(verdict.accepted(), "{}", verdict.report());
    let properties = verdict.origin_properties().expect("an accepted file has origins");
    assert!(properties.node_images.is_ok(), "{}", properties.line());
}
