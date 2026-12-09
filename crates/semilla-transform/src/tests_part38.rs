//! The tests of a doc line that moves to a different item, a kept comment above a node that a
//! different statement changes, the scopes of a `use` item and of a `let` with a tuple pattern,
//! and the review view of a raw string and of moved code.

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

    /// The pairs text of a file that the check accepts, after a check of the origin properties.
    fn pairs(&self, text: &str) -> String {
        let verdict = self.verdict(text);
        assert!(verdict.report().contains("result: EQUAL"), "{}", verdict.report());
        let properties = verdict.origin_properties().expect("an accepted file has origins");
        assert!(
            properties.one_answer.is_ok() && properties.two_ways.is_ok() && properties.node_images.is_ok(),
            "{}",
            properties.line()
        );
        verdict.pairs_text().expect("an accepted file has pairs")
    }
}

/// One step with the statements of one file.
fn step(body: &str) -> String {
    format!("step \"s\" {{\n    file \"src/lib.rs\" {{\n{body}    }}\n}}\n")
}

const DOCS_OLD: &str = "/// Doc of a.\nfn a() {\n    one();\n}\n\n#[test]\nfn b() {\n    two();\n}\n\nfn c() {\n    three();\n}\n";

#[test]
fn a_doc_line_that_moves_from_a_removed_item_is_no_link_of_it() {
    let lib = Lib::of(DOCS_OLD, "/// Doc of a.\n#[test]\nfn b() {\n    two();\n}\n\nfn c() {\n    three();\n}\n");
    let pairs = lib.pairs(&step("        move comment \"Doc of a.\" to before { fn b … }\n        remove fn a\n"));
    assert!(pairs.contains("removed src/lib.rs:1-4 fn a -> - by 2"), "{pairs}");
    assert!(
        pairs.contains("changed (in parts) src/lib.rs:6-9 fn b -> src/lib.rs:1-5 fn b by 1"),
        "{pairs}"
    );
    assert!(!pairs.contains("group"), "{pairs}");
}

#[test]
fn a_moved_item_with_its_docs_stays_one_moved_pair() {
    let lib = Lib::of(
        DOCS_OLD,
        "#[test]\nfn b() {\n    two();\n}\n\nfn c() {\n    three();\n}\n\n/// Doc of a.\nfn a() {\n    one();\n}\n",
    );
    let pairs = lib.pairs(&step("        move { fn a … } to after { fn c … }\n"));
    assert!(pairs.contains("moved src/lib.rs:1-4 fn a -> src/lib.rs:10-13 fn a by 1"), "{pairs}");
}

#[test]
fn an_item_that_gets_a_moved_doc_line_is_changed_not_moved() {
    let lib = Lib::of(
        DOCS_OLD,
        "fn a() {\n    one();\n}\n\n/// Doc of a.\n#[test]\nfn b() {\n    two();\n}\n\nfn c() {\n    three();\n}\n",
    );
    let pairs = lib.pairs(&step("        move comment \"Doc of a.\" to before { fn b … }\n"));
    assert!(
        pairs.contains("changed (in parts) src/lib.rs:6-9 fn b -> src/lib.rs:5-9 fn b by 1"),
        "{pairs}"
    );
    assert!(!pairs.contains("moved and changed"), "{pairs}");
}

const KEPT_OLD: &str = "fn f() {\n    let a = 1;\n    // A\n    let b = g(x);\n}\n";
const KEPT_NEW: &str = "fn f() {\n    let a = 1;\n    // A\n    let t = 2;\n    let b = g((x, t));\n}\n";

#[test]
fn a_kept_comment_stays_one_comment_when_a_different_statement_changes_its_node() {
    let lib = Lib::of(KEPT_OLD, KEPT_NEW);
    for edit in [
        "wrap { x } => { (…, t) }",
        "replace { g(x) } => { g((x, t)) }",
        "replace { let b = g(x); } => { let b = g((x, t)); }",
    ] {
        lib.pairs(&step(&format!("        add {{ let t = 2; }}\n        {edit}\n")));
    }
}

#[test]
fn a_comment_of_a_removed_node_or_of_two_nodes_is_written_by_the_add() {
    let removed = Lib::of(KEPT_OLD, "fn f() {\n    let a = 1;\n    // A\n    let t = 2;\n}\n");
    removed.pairs(&step("        add { let t = 2; }\n        remove { let b = g(x); }\n"));
    let two = Lib::of(
        KEPT_OLD,
        "fn f() {\n    let a = 1;\n    // A\n    let t = 2;\n    // A\n    let b = g((x, t));\n}\n",
    );
    two.pairs(&step("        add { let t = 2; }\n        wrap { x } => { (…, t) }\n"));
}

const USE_OLD: &str = "use crate::intent::{Anchor, Block, ScopeName};\nuse crate::ops::Found;\n\nfn f(e: Entry) {}\n";
const USE_NEW: &str =
    "use crate::intent::{Anchor, Block, Entry, ScopeName};\nuse crate::keptcomment::Head;\nuse crate::ops::Found;\n\nfn f(e: Entry) {}\n";
const USE_ADD: &str = "        add { use crate::keptcomment::Head; }\n";

#[test]
fn a_use_scope_names_its_new_node_when_the_count_of_use_items_changes() {
    let lib = Lib::of(USE_OLD, USE_NEW);
    for scope in [
        "in use { crate::intent::{Anchor, Block, ScopeName} }",
        "in use crate::intent",
        "in use crate",
    ] {
        lib.pairs(&step(&format!("        {scope} {{ add {{ Entry }} after {{ Block }} }}\n{USE_ADD}")));
    }
}

#[test]
fn a_use_scope_with_two_changed_items_has_no_new_node() {
    let new = "use crate::intent::{Anchor, Block, Entry, ScopeName};\nuse crate::intent::{Anchor, Block, ScopeName, Head};\nuse crate::ops::Found;\n\nfn f(e: Entry) {}\n";
    let lib = Lib::of(USE_OLD, new);
    let text = step(
        "        in use crate::intent { add { Entry } after { Block } }\n        add { use crate::intent::{Anchor, Block, ScopeName, Head}; }\n",
    );
    let report = lib.verdict(&text).report().to_string();
    assert!(report.contains("statement 1 (intent line 3) add: FALSE"), "{report}");
}

#[test]
fn a_type_goes_after_the_equal_first_tokens_of_its_let() {
    let lib = Lib::of(
        "fn f() {\n    let (edits, maps) = g();\n    let known = h();\n}\n",
        "fn f() {\n    let (edits, maps): (Vec<Edit>, Maps) = g();\n    let known: u8 = h();\n}\n",
    );
    lib.pairs(&step(
        "        in let { (edits, maps) } { add { : (Vec<Edit>, Maps) } }\n        in let known { add { : u8 } }\n",
    ));
    let changed = Lib::of("fn f() {\n    let known = h();\n}\n", "fn f() {\n    let mut known: u8 = h();\n}\n");
    let report = changed.verdict(&step("        in let known { add { : u8 } }\n")).report().to_string();
    assert!(report.contains("add: FALSE: the added node is a part of the list element"), "{report}");
}

#[test]
fn a_see_line_names_the_lines_of_its_statement() {
    let new = "struct T;\n\nimpl T {\n    fn h() -> u8 {\n        0\n    }\n\n    fn g() -> u8 {\n        let a = 1;\n        let b = a + 2;\n        b\n    }\n}\n\nfn f() -> u8 {\n    T::g()\n}\n";
    let lib = Lib::of("struct T;\n\nfn f() -> u8 {\n    let a = 1;\n    let b = a + 2;\n    b\n}\n", new);
    let text = step("        add impl { T }\n        move { let a = 1; … b } => { T::g() } to fn g in impl { T }\n");
    lib.pairs(&text);
    let view = lib.verdict(&text).review().expect("an accepted file has a view");
    assert!(view.contains("moved src/lib.rs:4 fn f -> src/lib.rs:9 impl T > fn g\n"), "{view}");
    assert!(!view.contains("see [1]"), "{view}");
}

/// The view of a change of one Rust file and of data files, each data file in a step of its own
/// statement list.
fn data_view(data: &[&str]) -> String {
    let texts = |rust: &str, data_text: &str| {
        let mut texts = BTreeMap::from([("src/lib.rs".to_string(), rust.to_string())]);
        texts.extend(data.iter().map(|path| ((*path).to_string(), data_text.to_string())));
        Files::from_texts(texts)
    };
    let (old, new) = (texts("fn f() {}\n", "a\n"), texts("fn f() {}\nfn g() {}\n", "b\nc\n"));
    let files = data
        .iter()
        .fold(String::new(), |files, path| files + &format!("    file \"{path}\" changed\n"));
    let text = format!("step \"s\" {{\n    file \"src/lib.rs\" {{\n        add fn g\n    }}\n{files}}}\n");
    let verdict = Mapping {
        old: &old,
        new: &new,
        text: &text,
    }
    .check();
    assert!(verdict.report().contains("result: EQUAL"), "{}", verdict.report());
    verdict.review().expect("an accepted file has a view")
}

#[test]
fn the_data_files_of_a_step_are_one_line_of_the_contents() {
    let view = data_view(&["data/cases/a.case", "data/cases/b.case", "data/cases/c.case"]);
    assert!(
        view.contains("  [2] … [4] 3 data files changed in \"data/cases\"  (changed -3 +6)\n"),
        "{view}"
    );
    let contents = view
        .split("contents:\n")
        .nth(1)
        .and_then(|rest| rest.split("\n\n").next())
        .unwrap_or_default();
    assert_eq!(contents.lines().count(), 3, "{view}");
    // Control: one data file keeps its own line.
    let view = data_view(&["data/a.case"]);
    assert!(view.contains("  [2] \"data/a.case\" changed  (changed -1 +2)\n"), "{view}");
}
