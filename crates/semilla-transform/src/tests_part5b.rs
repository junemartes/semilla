//! The tests of the regressions and limits that the real files found: the sites of an `add`
//! in a renamed item, the cost of the search for finer forms, and the order of statements.

use crate::coarse::Checker;
use crate::tests::Case;

#[test]
fn an_add_applies_inside_an_item_that_a_different_statement_gives_a_new_header() {
    Case {
        old: "impl A {\n    /// d\n    fn one() {}\n}\n\n/// d\nfn two() {}\n",
        new: "impl B {\n    /// d\n    #[cold]\n    fn one() {}\n}\n\n/// d\n#[cold]\nfn two() {}\n",
        intent: "replace { impl A } => { impl B }\nadd { #[cold] }",
    }
    .equal();
}

#[test]
fn an_add_applies_inside_an_item_that_a_replace_renames() {
    Case {
        old: "fn one() {\n    a();\n}\n\nfn three() {\n    c();\n}\n",
        new: "fn two() {\n    a();\n    b();\n}\n\nfn three() {\n    c();\n    b();\n}\n",
        intent: "replace { fn one } => { fn two }\nadd { b(); }",
    }
    .equal();
}

/// A pair of `count` functions, each changed by a coarse `replace fn`, and its intent file.
struct Coarse {
    count: usize,
}

impl Coarse {
    fn texts(&self) -> (String, String, String) {
        let body = |k: usize, last: &str| format!("    let a = 1;\n    let b = 2;\n    let c = {last};\n    a + b + c + {k}\n");
        let old = (0..self.count).map(|k| format!("fn f{k}(x: u8) -> u8 {{\n{}}}\n\n", body(k, "3")));
        let new = (0..self.count).map(|k| format!("fn f{k}<T>(x: u8, y: T) -> u8 {{\n{}}}\n\n", body(k, "4")));
        let intent = (0..self.count).map(|k| format!("replace fn f{k}\n"));
        (old.collect(), new.collect(), intent.collect())
    }

    fn applies(&self) -> (usize, String) {
        let (old, new, intent) = self.texts();
        let files = |text: &str| {
            let mut files = crate::files::Files::default();
            files.texts.insert("src/lib.rs".to_string(), text.to_string());
            files
        };
        let checked = Checker {
            old: &files(&old),
            new: &files(&new),
            text: &intent,
        }
        .run();
        (checked.applies, checked.text)
    }
}

#[test]
fn the_count_of_applies_of_a_check_does_not_grow_with_the_coarse_statements() {
    let (few, _) = Coarse { count: 2 }.applies();
    let (many, text) = Coarse { count: 12 }.applies();
    assert!(text.contains("no finer form that the check accepts"), "{text}");
    // The trials of the forms of each statement: their count is bounded by the count of the
    // forms, so it grows at most linearly with the coarse statements.
    assert!(many <= 8 * 12 && few <= 8 * 2, "applies: {few} for 2 coarse statements, {many} for 12");
}

#[test]
fn a_moved_item_whose_key_an_inner_statement_changes_takes_its_place_from_its_tokens() {
    let tree = crate::tests_map::Tree {
        old: &[("src/a.rs", "pub struct S;\n\nimpl T for S {\n    fn x() {}\n}\n\nfn g() {}\n")],
        new: &[
            ("src/a.rs", "pub struct S;\n"),
            ("src/b.rs", "use z;\n\nimpl S {\n    fn x() {}\n}\n\nfn g() {}\n\nconst C: u8 = 1;\n"),
        ],
        intent: "move { fn g() {} } to file \"src/b.rs\" at end\nmove { impl T for S { … } } to file \"src/b.rs\" at end { replace { impl T for S } => { impl S } }\nfile \"src/b.rs\" { add { use z; } add { const C: u8 = 1; } }",
    };
    let (text, accepted) = tree.check();
    assert!(accepted, "{text}");
}

#[test]
fn two_moves_of_changed_items_to_one_end_keep_the_order_of_the_new_tree() {
    let tree = crate::tests_map::Tree {
        old: &[("src/a.rs", "impl T for S {\n    fn x() {}\n}\n\nimpl U for S {\n    fn y() {}\n}\n")],
        new: &[
            ("src/a.rs", ""),
            ("src/b.rs", "impl S {\n    fn y() {}\n}\n\nimpl S {\n    fn x() {}\n}\n"),
        ],
        intent: "move { impl T for S { … } } to file \"src/b.rs\" at end { replace { impl T for S } => { impl S } }\nmove { impl U for S { … } } to file \"src/b.rs\" at end { replace { impl U for S } => { impl S } }",
    };
    let (text, accepted) = tree.check();
    assert!(accepted, "{text}");
}

#[test]
fn an_add_anchored_at_a_node_that_moves_to_a_different_file_is_false_with_the_cause() {
    let intents = [
        "add { mod b; } before { fn f() {} }\nmove { fn f() {} } to file \"src/b.rs\" at end",
        "add { mod b; } after { fn f() {} }\nmove { fn f() {} } to file \"src/b.rs\" at end",
    ];
    let rejected: Vec<String> = intents
        .iter()
        .map(|intent| {
            crate::tests_map::Tree {
                old: &[("src/lib.rs", "fn a() {}\n\n/// F.\nfn f() {}\n\nfn c() {}\n")],
                new: &[("src/lib.rs", "fn a() {}\n\nmod b;\n\nfn c() {}\n"), ("src/b.rs", "/// F.\nfn f() {}\n")],
                intent,
            }
            .check()
        })
        .filter(|(text, accepted)| !accepted && text.contains("add: FALSE: its code is not") && text.contains("fn f() { … } in the result"))
        .map(|(text, _)| text)
        .collect();
    // Part 5g: the anchor `fn f` moves to `src/b.rs`, and the new tree has `mod b;` in
    // `src/lib.rs`, so the add is not next to the image of its anchor.
    assert_eq!(rejected.len(), 2, "{rejected:?}");
}
