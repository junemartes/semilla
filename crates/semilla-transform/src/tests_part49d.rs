//! The tests of the better forms that `refine` writes (see "The better forms of the notes" in
//! `README.md`): the check makes no trial of a form, and `refine` proves each form with a
//! bound by a count of trials.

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

    /// The mapping of an intent file on the two trees.
    fn mapping<'a>(&'a self, text: &'a str) -> Mapping<'a> {
        Mapping {
            old: &self.old,
            new: &self.new,
            text,
        }
    }
}

/// A `let` whose value goes into an arm of a new `match` (a real `replace` that writes the kept
/// call `Eval::join(…)` again on its two sides).
const JOIN_OLD: &str = "fn add_found(old: &Src, point: usize, comma: Option<u8>, text: String) -> Parts {\n    let parts = Eval::join(old, point, comma, Part::Text(text));\n    Ok((vec![edit], parts))\n}\n";
const JOIN_NEW: &str = "fn add_found(old: &Src, point: usize, comma: Option<u8>, text: String) -> Parts {\n    let group = comma.and_then(|_| old.bare_use_leaf(point));\n    let (parts, brace) = match group {\n        Some((parts, brace)) => (parts, Some(brace)),\n        None => (Eval::join(old, point, comma, Part::Text(text)), None),\n    };\n    Ok((vec![edit], parts))\n}\n";
const JOIN_WEAK: &str = "step \"A leaf makes a group.\" {\n    replace { let parts = Eval::join(old, point, comma, Part::Text(text)); }\n    => { let group = comma.and_then(|_| old.bare_use_leaf(point));\n        let (parts, brace) = match group {\n            Some((parts, brace)) => (parts, Some(brace)),\n            None => (Eval::join(old, point, comma, Part::Text(text)), None),\n        }; }\n}\n";

/// The check makes no trial: its note names the weaker form and says that `refine` tries the
/// form; the note has no form. `refine` proves the form, and with a count of 0 trials it
/// writes nothing.
#[test]
fn the_check_makes_no_trial_and_refine_proves_the_form() {
    let lib = Lib::of(JOIN_OLD, JOIN_NEW);
    let verdict = lib.mapping(JOIN_WEAK).check();
    assert!(verdict.accepted(), "{}", verdict.report());
    let notes = verdict.notes_text();
    assert!(notes.contains("note: pasted code: statement 1"), "{notes}");
    assert!(notes.contains("run `refine` to try the form"), "{notes}");
    assert!(!notes.contains("writes the better form"), "{notes}");
    assert!(!notes.contains("let parts = $keep1"), "{notes}");
    assert!(verdict.notes().iter().all(|note| note.forms.is_empty()));
    assert!(verdict.refined_within(0).is_none());
    let refined = verdict.refined().expect("refine writes the form");
    assert!(refined.contains("let parts = $keep1;"), "{refined}");
}

/// Two runs of `refine` on one file give the same file.
#[test]
fn two_runs_of_refine_give_the_same_file() {
    let lib = Lib::of(JOIN_OLD, JOIN_NEW);
    let first = lib.mapping(JOIN_WEAK).check().refined();
    let second = lib.mapping(JOIN_WEAK).check().refined();
    assert!(first.is_some());
    assert_eq!(first, second);
}

impl Lib {
    /// The file after `refine`, and the count of the open warnings of the check of the file
    /// before and after.
    fn refined(&self, text: &str) -> (String, usize, usize) {
        let open = |text: &str| {
            let verdict = self.mapping(text).check();
            assert!(verdict.accepted(), "{}", verdict.report());
            verdict.warnings().iter().filter(|warning| warning.open()).count()
        };
        let refined = self.mapping(text).check().refined().expect("refine writes a form");
        (refined.clone(), open(text), open(&refined))
    }
}

/// Code of a removed field goes into a branch of a new `let` that an `add` writes with a `…`
/// (as in a real file: `add { let ((start, end), _) = if gone { … } else { … }; }`): `refine`
/// writes the new code of the branch with a hole, and an inner `move` fills it.
#[test]
fn refine_states_code_that_goes_into_new_code_as_a_move_into_a_hole() {
    let lib = Lib::of(
        "fn f(site: Site, gone: bool) -> Out {\n    let start = site.lo;\n    Out { start, end: site.toks[site.hi - 1].end }\n}\n",
        "fn f(site: Site, gone: bool) -> Out {\n    let start = site.lo;\n    let (s, end) = if gone { (start, 0) } else { (start, site.toks[site.hi - 1].end) };\n    Out { start, end }\n}\n",
    );
    let (refined, before, after) = lib.refined("step \"The end comes from a branch.\" {\n    add { let (s, end) = if gone { … } else { … }; } after { let start = site.lo; }\n    replace { end: site.toks[site.hi - 1].end } => { end }\n}\n");
    assert!(refined.contains("else { (start, $moved) }"), "{refined}");
    assert!(refined.contains("{ move { site.toks[site.hi - 1].end } to $moved }"), "{refined}");
    assert_eq!((before, after), (1, 0), "{refined}");
}

/// A `let` that a `remove` takes away and an inner `add` of an extract writes again (as in a
/// real file: `remove { let count = … ; }` and `add { let count = … } before { out.push( … ); }`):
/// `refine` writes one `move` after the extract.
#[test]
fn refine_states_a_removed_and_added_let_as_one_move() {
    let lib = Lib::of(
        "struct J {\n    d: Vec<u8>,\n}\n\nimpl J {\n    pub fn lines(&self) -> Vec<String> {\n        let count = |class: u8| self.d.iter().filter(|x| **x == class).count();\n        let mut out = Vec::new();\n        out.push(format!(\"{}\", count(1)));\n        out.push(format!(\"{}\", count(2)));\n        out\n    }\n}\n",
        "struct J {\n    d: Vec<u8>,\n}\n\nimpl J {\n    pub fn lines(&self) -> Vec<String> {\n        let mut out = Vec::new();\n        out.extend(self.tail());\n        out\n    }\n\n    fn tail(&self) -> Vec<String> {\n        let count = |class: u8| self.d.iter().filter(|x| **x == class).count();\n        let mut out = vec![format!(\"{}\", count(1))];\n        out.push(format!(\"{}\", count(2)));\n        out\n    }\n}\n",
    );
    let (refined, before, after) = lib.refined("step \"The tail is a method.\" {\n    in fn lines in impl { J } {\n        remove { let count = … ; }\n        move { out.push(format!(\"{}\", count(1))); … out } => { out.extend(self.tail()); out } to fn tail in impl { J } after { pub fn lines … } {\n            add { let count = |class: u8| self.d.iter().filter(|x| **x == class).count(); } before { out.push(format!(\"{}\", count(1))); }\n            replace { out.push(format!(\"{}\", count(1))); } => { let mut out = vec![format!(\"{}\", count(1))]; }\n        }\n    }\n}\n");
    assert!(
        refined.contains("move { let count = … ; } to before { out.push(format!(\"{}\", count(1))); }"),
        "{refined}"
    );
    assert!(!refined.contains("remove"), "{refined}");
    assert_eq!((before, after), (1, 0), "{refined}");
}

impl Lib {
    /// The text of the notes of an accepted file.
    fn notes(&self, text: &str) -> String {
        let verdict = self.mapping(text).check();
        assert!(verdict.accepted(), "{}", verdict.report());
        verdict.notes_text()
    }
}

/// A note "pasted code" whose statement has no candidate of `refine` (the kept tokens are at
/// the start and the end of the statement) does not name `refine`.
#[test]
fn a_note_with_no_candidate_does_not_name_refine() {
    let lib = Lib::of(
        "fn f(out: &str, text: String) {\n    std::fs::write(out, &text).unwrap();\n}\n",
        "fn f(out: &str, text: String) {\n    std::fs::write(out, text).unwrap();\n}\n",
    );
    let notes =
        lib.notes("step \"The text moves into the write.\" {\n    replace { std::fs::write(out, &text) } => { std::fs::write(out, text) }\n}\n");
    assert!(notes.contains("note: pasted code: statement 1"), "{notes}");
    assert!(!notes.contains("refine"), "{notes}");
}

/// The note "one shape" of three `add` statements shows the shape as an `add`, and does not name
/// `refine`: `refine` has no form for it. A group of `replace` statements shows its `rewrite`,
/// which `refine` tries.
#[test]
fn a_note_one_shape_shows_its_form_by_its_real_kind() {
    let fields = |extra: &[&str]| {
        let lines = ["A", "B", "C"]
            .iter()
            .zip(extra)
            .map(|(name, field)| format!("struct {name} {{\n    x: u8,\n{field}}}\n"));
        lines.collect::<Vec<String>>().join("\n")
    };
    let lib = Lib::of(
        &fields(&["", "", ""]),
        &fields(&["    a: Vec<crate::m::K>,\n", "    b: Vec<crate::n::L>,\n", "    c: Vec<crate::o::M>,\n"]),
    );
    let notes = lib.notes("step \"Each struct gets a list.\" {\n    in struct A { add { a: Vec<crate::m::K> } }\n    in struct B { add { b: Vec<crate::n::L> } }\n    in struct C { add { c: Vec<crate::o::M> } }\n}\n");
    assert!(notes.contains("have one shape: `add { $h1: Vec<crate::$h2::$h3> }`"), "{notes}");
    assert!(!notes.contains("`rewrite`"), "{notes}");
    assert!(!notes.contains("refine"), "{notes}");
    let lib = Lib::of(
        "fn f(a: &[u8], b: &[u8], c: &[u8]) {\n    g(a.get(0));\n    h(b.get(0));\n    k(c.get(0));\n}\n",
        "fn f(a: &[u8], b: &[u8], c: &[u8]) {\n    g(a.first());\n    h(b.first());\n    k(c.first());\n}\n",
    );
    let notes = lib.notes("step \"The first element.\" {\n    replace { a.get(0) } => { a.first() }\n    replace { b.get(0) } => { b.first() }\n    replace { c.get(0) } => { c.first() }\n}\n");
    assert!(
        notes.contains("one `rewrite` with holes can say them: `rewrite { $h1.get(0) } => { $h1.first() }`"),
        "{notes}"
    );
    assert!(notes.contains("run `refine` to try the form"), "{notes}");
}

/// A named hole for kept code stands for whole nodes: the closure `|(_, other)| other.h.get(k)`
/// of the new side is no whole node of the old side (its old body also holds `== s.h.get(k)`),
/// so no form cuts it into two holes with no written token between them. The statement has no
/// candidate, so its note does not name `refine`.
#[test]
fn a_named_hole_never_cuts_one_node_into_two_holes() {
    let lib = Lib::of(
        "fn f(group: &[(u8, H)], s: &H, k: usize) -> bool {\n    let same = group.iter().all(|(_, other)| other.h.get(k) == s.h.get(k));\n    ok(same)\n}\n",
        "fn f(group: &[(u8, H)], s: &H, k: usize) -> bool {\n    let values: Vec<Option<&u8>> = group.iter().map(|(_, other)| other.h.get(k)).collect();\n    ok(values.iter().all(|v| *v == s.h.get(k)))\n}\n",
    );
    let text = "step \"The values come first.\" {\n    replace { let same = group.iter().all(|(_, other)| other.h.get(k) == s.h.get(k)); } => { let values: Vec<Option<&u8>> = group.iter().map(|(_, other)| other.h.get(k)).collect(); }\n    replace { ok(same) } => { ok(values.iter().all(|v| *v == s.h.get(k))) }\n}\n";
    let notes = lib.notes(text);
    assert!(notes.contains("note: pasted code: statement 1"), "{notes}");
    assert!(!notes.contains("refine"), "{notes}");
    let refined = lib.mapping(text).check().refined().unwrap_or_default();
    assert!(!refined.contains("$keep"), "{refined}");
}

/// The line of `refine` for a note names the word "note" one time.
#[test]
fn the_refine_line_of_a_note_names_the_note_one_time() {
    let lib = Lib::of(JOIN_OLD, JOIN_NEW);
    let verdict = lib.mapping(JOIN_WEAK).check();
    let line = verdict.notes()[0].refine_line();
    assert_eq!(line, "refine: the better form of a note (pasted code, intent line 2)");
}

/// A new named hole never stands next to a hole that the statement already has: the condition
/// `local && !found` before the hole `$keep1` of a block gets no hole of its own.
#[test]
fn a_named_hole_never_stands_next_to_a_hole_of_the_statement() {
    let lib = Lib::of(
        "fn f(local: bool, found: bool) -> u8 {\n    if local && !found && ready() { one() } else { two() }\n}\n",
        "fn f(local: bool, found: bool) -> u8 {\n    if (local && !found && ready()) || other() { one() } else { two() }\n}\n",
    );
    let text = "step \"The test takes one more case.\" {\n    replace { if local && !found && ready() $keep1 else $keep2 } => { if (local && !found && ready()) || other() $keep1 else $keep2 }\n}\n";
    let refined = lib.mapping(text).check().refined().unwrap_or_default();
    assert!(!refined.contains("$keep3"), "{refined}");
}
