//! The tests of doc lines that stay at their lines under a new item, of the pairs and the
//! origins of a closure body that goes into a new block, of a doc run that moves and changes,
//! of `move comment` with two hits, of a `"` in the text of a statement, and of a shorthand
//! field that gets a value.

use std::collections::BTreeMap;

use crate::files::Files;
use crate::mapping::{Mapping, Verdict};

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

    fn verdict<'a>(&'a self, text: &'a str) -> Verdict<'a> {
        Mapping {
            old: &self.old,
            new: &self.new,
            text,
        }
        .check()
    }

    /// The text of the pairs of an accepted file whose origin properties hold.
    fn pairs(&self, text: &str) -> String {
        let verdict = self.verdict(text);
        assert!(verdict.accepted(), "{}", verdict.report());
        let properties = verdict.origin_properties().expect("an accepted file has origins");
        assert!(
            properties.one_answer.is_ok() && properties.two_ways.is_ok() && properties.node_images.is_ok(),
            "{}",
            properties.line()
        );
        verdict.pairs_text().unwrap_or_default()
    }

    /// The report of a check.
    fn report(&self, text: &str) -> String {
        self.verdict(text).report().to_string()
    }
}

#[test]
fn an_old_doc_run_that_becomes_the_head_of_the_doc_of_a_new_item_moves() {
    let lib = Lib::of("/// A.\nfn b() {}\n", "/// A.\n/// C.\nfn c() {}\nfn b() {}\n");
    let pairs = lib.pairs("add fn c");
    assert!(
        pairs.contains("moved src/lib.rs:1 fn b > doc `/// A.` -> src/lib.rs:1 fn c > doc `/// A.` by 1"),
        "{pairs}"
    );
    assert!(pairs.contains("added - -> src/lib.rs:2 fn c > doc `/// C.` by 1"), "{pairs}");
    assert!(!pairs.contains("removed"), "{pairs}");
}

#[test]
fn an_old_doc_run_stays_above_an_attribute_of_its_old_item() {
    let lib = Lib::of("/// A.\n#[inline]\nfn b() {}\n", "/// A.\n/// C.\nfn c() {}\n#[inline]\nfn b() {}\n");
    let pairs = lib.pairs("add fn c");
    assert!(pairs.contains("moved src/lib.rs:1 fn b > doc `/// A.`"), "{pairs}");
    assert!(!pairs.contains("removed"), "{pairs}");
}

#[test]
fn a_doc_run_that_the_new_tree_has_two_times_is_written_by_the_add() {
    let lib = Lib::of("/// A.\nfn b() {}\n", "/// A.\n/// C.\nfn c() {}\n/// A.\nfn b() {}\n");
    let pairs = lib.pairs("add fn c");
    assert!(pairs.contains("kept src/lib.rs:1-2 fn b -> src/lib.rs:4-5 fn b"), "{pairs}");
    assert!(!pairs.contains("moved"), "{pairs}");
}

#[test]
fn a_doc_statement_of_the_old_item_states_its_doc_lines() {
    let lib = Lib::of("/// A.\nfn b() {}\n", "/// A.\n/// C.\nfn c() {}\nfn b() {}\n");
    let pairs = lib.pairs("add fn c\ndoc fn b");
    assert!(pairs.contains("removed src/lib.rs:1 fn b > doc `/// A.` -> - by 2"), "{pairs}");
}

#[test]
fn a_closure_body_that_goes_into_a_new_block_is_moved_in_the_pairs_and_in_the_origins() {
    let old = "fn f(o: Option<u8>) -> u8 {\n    o.map_or(0, |x| g(x))\n}\n";
    let new = "fn f(o: Option<u8>) -> u8 {\n    o.map_or(0, |x| {\n        g(x)\n    })\n}\n";
    let lib = Lib::of(old, new);
    let text = "replace { o.map_or(0, |$p| $b) } => { o.map_or(0, |$p| { $b }) }";
    let pairs = lib.pairs(text);
    assert!(
        pairs.contains("moved src/lib.rs:2 fn f > expr `o.map_or(0, …` > expr `g(x)` -> src/lib.rs:3 fn f > expr `o.map_or(0, …` > expr `g(x)` by 1"),
        "{pairs}"
    );
    let verdict = lib.verdict(text);
    let at = new.find("g(x)").expect("the call is in the new text");
    let (_, origin) = verdict.token_origin("src/lib.rs", at).expect("an accepted file has origins");
    assert!(format!("{origin:?}").contains("Moved(1)"), "{origin:?}");
}

#[test]
fn a_doc_run_that_stays_has_the_origin_of_the_add_that_takes_it() {
    let lib = Lib::of("/// A.\nfn b() {}\n", "/// A.\n/// C.\nfn c() {}\nfn b() {}\n");
    let verdict = lib.verdict("add fn c");
    let (_, origin) = verdict.token_origin("src/lib.rs", 0).expect("an accepted file has origins");
    assert!(format!("{origin:?}").contains("Moved(1)"), "{origin:?}");
}

const DOC_OLD: &str = "/// A x.\nfn a() {}\nfn b() {}\n";
const DOC_NEW: &str = "fn a() {}\n/// A y.\nfn b() {}\n";

#[test]
fn a_doc_line_that_moves_and_changes_in_one_statement_is_moved_and_changed() {
    let lib = Lib::of(DOC_OLD, DOC_NEW);
    let moved = "moved and changed src/lib.rs:1 fn a > doc `/// A x.` -> src/lib.rs:2 fn b > doc `/// A y.` by 1,2";
    let pairs = lib.pairs("move comment \"A x\" to before { fn b … } { text \"x\" => \"y\" }");
    assert!(pairs.contains(moved), "{pairs}");
    assert!(!pairs.contains("removed") && !pairs.contains("added"), "{pairs}");
    let pairs = lib.pairs("move { /// A x.\n} to before { fn b … } { text \"x\" => \"y\" }");
    assert!(pairs.contains(moved), "{pairs}");
}

#[test]
fn a_doc_line_that_changes_at_its_place_stays_changed() {
    let lib = Lib::of(DOC_OLD, &DOC_OLD.replace("A x.", "A y."));
    let pairs = lib.pairs("text \"x\" => \"y\"");
    assert!(
        pairs.contains("  changed src/lib.rs:1 fn a > doc `/// A x.` -> src/lib.rs:1 fn a > doc `/// A y.` by 1"),
        "{pairs}"
    );
}

const TWO_OLD: &str =
    "fn a() {\n    // The place.\n    let x = 1;\n    let y = 2;\n}\n\nfn b() {\n    // The place.\n    let x = 1;\n    let y = 2;\n}\n";

#[test]
fn a_move_comment_with_two_hits_names_their_lines_and_a_scope_chooses_one() {
    let new = TWO_OLD.replacen("    // The place.\n    let x = 1;\n", "    let x = 1;\n    // The place.\n", 1);
    let lib = Lib::of(TWO_OLD, &new);
    let report = lib.report("move comment \"The place\" to before { let y = 2; }");
    assert!(
        report.contains("hold the text \"The place\" at \"src/lib.rs\" line 2, \"src/lib.rs\" line 8; one is needed: name a scope"),
        "{report}"
    );
    lib.pairs("in fn a { move comment \"The place\" to before { let y = 2; } }");
}

#[test]
fn an_answer_prints_a_text_with_a_quote_in_the_form_of_the_file() {
    let lib = Lib::of(
        "fn f() -> &'static str {\n    \"a \\\" b\"\n}\n",
        "fn f() -> &'static str {\n    \"c \\\" b\"\n}\n",
    );
    let report = lib.report("text \"x \\\\\\\"\" => \"c\"");
    assert!(report.contains("holds the text \"x \\\\\\\"\""), "{report}");
    lib.pairs("text \"a \\\\\\\" b\" => \"c \\\\\\\" b\"");
}
