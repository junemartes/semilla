//! The tests of the better forms of the notes: `refine` writes the better form of each note of
//! a weaker form when the check accepts it (see "The better forms of the notes" in
//! `README.md`).

use std::collections::BTreeMap;

use crate::files::Files;
use crate::mapping::Mapping;
use crate::notes::NoteRule;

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

    /// The notes text of an accepted file, and the refined text.
    fn noted(&self, text: &str) -> (String, Option<String>) {
        let verdict = Mapping {
            old: &self.old,
            new: &self.new,
            text,
        }
        .check();
        assert!(verdict.accepted(), "{}", verdict.report());
        (verdict.notes_text(), verdict.refined())
    }

    /// True when the check accepts the file.
    fn accepts(&self, text: &str) -> bool {
        Mapping {
            old: &self.old,
            new: &self.new,
            text,
        }
        .check()
        .accepted()
    }

    /// The rules of the notes of the file.
    fn rules(&self, text: &str) -> Vec<NoteRule> {
        Mapping {
            old: &self.old,
            new: &self.new,
            text,
        }
        .check()
        .notes()
        .iter()
        .map(|note| note.rule)
        .collect()
    }
}

/// A `let` whose value goes into an arm of a new `match`: the statement writes the kept call
/// again on its two sides.
const JOIN_OLD: &str = "fn add_found(old: &Src, point: usize, comma: Option<u8>, text: String) -> Parts {\n    let parts = Eval::join(old, point, comma, Part::Text(text));\n    Ok((vec![edit], parts))\n}\n";
const JOIN_NEW: &str = "fn add_found(old: &Src, point: usize, comma: Option<u8>, text: String) -> Parts {\n    let group = comma.and_then(|_| old.bare_use_leaf(point));\n    let (parts, brace) = match group {\n        Some((parts, brace)) => (parts, Some(brace)),\n        None => (Eval::join(old, point, comma, Part::Text(text)), None),\n    };\n    Ok((vec![edit], parts))\n}\n";

#[test]
fn a_replace_that_writes_a_kept_call_again_gets_the_form_with_a_named_hole() {
    let lib = Lib::of(JOIN_OLD, JOIN_NEW);
    let weak = "step \"A leaf makes a group.\" {\n    replace { let parts = Eval::join(old, point, comma, Part::Text(text)); }\n    => { let group = comma.and_then(|_| old.bare_use_leaf(point));\n        let (parts, brace) = match group {\n            Some((parts, brace)) => (parts, Some(brace)),\n            None => (Eval::join(old, point, comma, Part::Text(text)), None),\n        }; }\n}\n";
    let (notes, refined) = lib.noted(weak);
    assert!(notes.contains("note: pasted code: statement 1"), "{notes}");
    let refined = refined.expect("refine writes the form");
    assert!(refined.contains("let parts = $keep1;"), "{refined}");
    assert!(refined.contains("None => ($keep1, None)"), "{refined}");
    assert!(lib.accepts(&refined), "{refined}");
    assert!(!lib.rules(&refined).contains(&NoteRule::Pasted), "{refined}");
}

#[test]
fn a_replace_with_the_kept_call_in_a_hole_gets_no_note() {
    let lib = Lib::of(JOIN_OLD, JOIN_NEW);
    let exact = "step \"A leaf makes a group.\" {\n    replace { let parts = $j; }\n    => { let group = comma.and_then(|_| old.bare_use_leaf(point));\n        let (parts, brace) = match group {\n            Some((parts, brace)) => (parts, Some(brace)),\n            None => ($j, None),\n        }; }\n}\n";
    let (notes, refined) = lib.noted(exact);
    assert!(!notes.contains("pasted code"), "{notes}");
    assert!(refined.is_none());
}

/// A `//` line directly above an `add` with a `…` names the new functions (as in a real file:
/// `// fn local, fn binds, fn parts.` above `add { impl NameUse { … } }`): no note "hidden
/// name". A comment that is not directly above the statement does not name them.
#[test]
fn a_comment_directly_above_the_statement_names_the_new_names() {
    let lib = Lib::of("fn a() {}\n", "fn a() {}\n\nfn alpha() {}\n\nfn beta() {}\n\nfn gamma() {}\n");
    let above = "step \"Three new functions.\" {\n    // fn alpha, fn beta, fn gamma.\n    add { fn alpha … fn gamma() {} }\n}\n";
    assert!(!lib.rules(above).contains(&NoteRule::HiddenName), "{above}");
    let apart = "step \"Three new functions.\" {\n    // fn alpha, fn beta, fn gamma.\n    replace { fn a() {} } => { fn a() {} }\n    add { fn alpha … fn gamma() {} }\n}\n";
    let (notes, _) = lib.noted(apart);
    assert!(notes.contains("hidden name"), "{notes}");
}

/// A `rename` in one function to the name of a second function that exists, while the first
/// function stays: a call goes to a different function, no name changes.
#[test]
fn a_rename_to_an_existing_function_that_leaves_the_old_one_is_no_rename() {
    let lib = Lib::of(
        "fn a() {}\n\nfn b() {}\n\nfn c() {\n    a();\n}\n\nfn d() {\n    a();\n}\n",
        "fn a() {}\n\nfn b() {}\n\nfn c() {\n    b();\n}\n\nfn d() {\n    a();\n}\n",
    );
    let weak = "step \"c calls b.\" {\n    in fn c { rename a => b }\n}\n";
    let (notes, _) = lib.noted(weak);
    assert!(notes.contains("note: no rename: statement 1"), "{notes}");
    assert!(notes.contains("`replace { a } => { b }`"), "{notes}");
    assert!(
        !lib.rules("step \"c calls b.\" {\n    in fn c { replace { a() } => { b() } }\n}\n")
            .contains(&NoteRule::NoRename)
    );
}

/// Three `replace` statements of one edit at three sites: the note `one shape` prints the one
/// `rewrite`, and `refine` writes it in place of the three when the check accepts it.
#[test]
fn three_replaces_of_one_edit_get_the_proved_rewrite() {
    let lib = Lib::of(
        "fn a(x: &[u8]) -> Option<&u8> {\n    x.get(0)\n}\n\nfn b(y: &[u8]) -> Option<&u8> {\n    y.get(0)\n}\n\nfn c(z: &[u8]) -> Option<&u8> {\n    z.get(0)\n}\n",
        "fn a(x: &[u8]) -> Option<&u8> {\n    x.first()\n}\n\nfn b(y: &[u8]) -> Option<&u8> {\n    y.first()\n}\n\nfn c(z: &[u8]) -> Option<&u8> {\n    z.first()\n}\n",
    );
    let weak = "step \"First.\" {\n    replace { x.get(0) } => { x.first() }\n    replace { y.get(0) } => { y.first() }\n    replace { z.get(0) } => { z.first() }\n}\n";
    let (notes, refined) = lib.noted(weak);
    assert!(notes.contains("note: one shape: statement 1"), "{notes}");
    assert!(notes.contains("{ $h1.get(0) } => { $h1.first() }"), "{notes}");
    let refined = refined.expect("refine writes the rewrite");
    assert!(refined.contains("rewrite { $h1.get(0) } => { $h1.first() }"), "{refined}");
    assert_eq!(refined.matches("rewrite").count(), 1, "{refined}");
    assert!(!refined.contains("replace"), "{refined}");
    assert!(lib.accepts(&refined), "{refined}");
}

/// A `rename` of a local binding whose new name is also an item of the old tree renames a
/// thing: no note.
#[test]
fn a_rename_of_a_local_binding_is_a_rename() {
    let lib = Lib::of(
        "fn a() {}\n\nfn b() {}\n\nfn c() {\n    let a = 1;\n    g(a);\n}\n",
        "fn a() {}\n\nfn b() {}\n\nfn c() {\n    let b = 1;\n    g(b);\n}\n",
    );
    let exact = "step \"A new name.\" {\n    in fn c { rename a => b }\n}\n";
    assert!(!lib.rules(exact).contains(&NoteRule::NoRename), "{exact}");
}

/// Two functions that swap their names: each `rename fn` writes the name of a definition, so
/// it is a rename.
#[test]
fn two_functions_that_swap_their_names_are_renames() {
    let lib = Lib::of(
        "pub fn first(x: u32) -> u32 {\n    x + 1\n}\n\npub fn second(x: u32) -> u32 {\n    x * 2\n}\n\npub fn run(x: u32) -> u32 {\n    first(x) + second(x)\n}\n",
        "pub fn second(x: u32) -> u32 {\n    x + 1\n}\n\npub fn first(x: u32) -> u32 {\n    x * 2\n}\n\npub fn run(x: u32) -> u32 {\n    second(x) + first(x)\n}\n",
    );
    let exact = "step \"The two functions swap their names.\" {\n    rename fn first => second\n    rename fn second => first\n}\n";
    assert!(!lib.rules(exact).contains(&NoteRule::NoRename), "{exact}");
}
