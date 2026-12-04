//! The tests of the pairs, of the granularity rule, and of the review view.

use crate::coarse::{Checked, Checker};
use crate::files::Files;
use crate::review::Review;

/// An old tree, a new tree, and an intent file.
struct Pair {
    old: &'static [(&'static str, &'static str)],
    new: &'static [(&'static str, &'static str)],
    intent: &'static str,
}

impl Pair {
    fn files(list: &[(&str, &str)]) -> Files {
        let mut files = Files::default();
        files
            .texts
            .extend(list.iter().map(|(path, text)| ((*path).to_string(), (*text).to_string())));
        files
    }

    fn run(&self) -> Checked {
        let checked = Checker {
            old: &Pair::files(self.old),
            new: &Pair::files(self.new),
            text: self.intent,
        }
        .run();
        crate::tests_named::Named { checked: &checked }.images_one_to_one();
        checked
    }

    /// The pairs text and the measure text of a file whose result equals the new tree.
    fn pairs(&self) -> (String, String, bool) {
        let checked = self.run();
        let pairs = checked.pairs.as_ref().unwrap_or_else(|| panic!("{}", checked.text));
        let measure = pairs.measure();
        assert_eq!(measure.uncovered, 0, "{}", pairs.text());
        (pairs.text(), measure.text(), checked.accepted)
    }

    fn review(&self) -> String {
        let checked = self.run();
        let pairs = checked.pairs.as_ref().unwrap_or_else(|| panic!("{}", checked.text));
        Review {
            pairs,
            entries: &checked.entries,
            text: self.intent,
            old: &Pair::files(self.old),
            new: &Pair::files(self.new),
        }
        .text()
    }
}

const OLD: &[(&str, &str)] = &[(
    "src/lib.rs",
    "pub struct Pair(pub u32, pub u16);\n\npub fn depot(g: u32) -> u32 {\n    let a = g + 1;\n    let b = a * 2;\n    b\n}\n",
)];
const NEW: &[(&str, &str)] = &[(
    "src/lib.rs",
    "pub struct Pair(pub u32, pub u16);\n\npub fn depot(g: u32) -> u32 {\n    let a = g + 7;\n    let b = a * 2;\n    let c = b;\n    c\n}\n",
)];

#[test]
fn pairs_name_each_element_down_to_the_statement() {
    let (text, measure, accepted) = Pair {
        old: OLD,
        new: NEW,
        intent: "in fn depot {\n replace { let a = g + 1; } => { let a = g + 7; }\n wrap { b } => { let c = …; }\n add { c } after { b }\n}",
    }
    .pairs();
    assert!(accepted, "{text}");
    assert!(text.contains("kept src/lib.rs:1 struct Pair -> src/lib.rs:1 struct Pair"), "{text}");
    assert!(
        text.contains("  changed src/lib.rs:4 fn depot > stmt `let a = g + 1 …` -> src/lib.rs:4 fn depot > stmt `let a = g + 7 …` by 1"),
        "{text}"
    );
    assert!(
        text.contains("  kept src/lib.rs:5 fn depot > stmt `let b = a * 2 …` -> src/lib.rs:5"),
        "{text}"
    );
    assert!(
        text.contains("  changed src/lib.rs:6 fn depot > expr `b` -> src/lib.rs:6 fn depot > stmt `let c = b;` by 2"),
        "{text}"
    );
    assert!(text.contains("  added - -> src/lib.rs:7 fn depot > expr `c` by 3"), "{text}");
    assert!(measure.contains("changed one to one 3 (own tokens 2); groups 0"), "{measure}");
}

#[test]
fn a_replace_of_a_run_with_an_equal_statement_is_coarse_and_shows_an_accepted_finer_form() {
    let checked = Pair {
        old: OLD,
        new: NEW,
        intent: "replace { let a = g + 1; let b = a * 2; b } => { let a = g + 7; let b = a * 2; let c = b; c }",
    }
    .run();
    assert!(!checked.accepted, "{}", checked.text);
    let text = checked.text;
    assert!(text.contains("keep: old line 5 = new line 5: `let b = a * 2;`"), "{text}");
    assert!(text.contains("a finer form (the check accepts it in place of this statement)"), "{text}");
    assert!(text.contains("result: COARSE: 1 statements, 0 false, 1 coarse"), "{text}");
}

#[test]
fn a_replaced_item_with_an_equal_statement_is_coarse() {
    let checked = Pair {
        old: OLD,
        new: NEW,
        intent: "replace fn depot",
    }
    .run();
    assert!(checked.text.contains("keep: old line 3 = new line 3: `g: u32`"), "{}", checked.text);
    assert!(
        checked.text.contains("keep: old line 5 = new line 5: `let b = a * 2;`"),
        "{}",
        checked.text
    );
}

#[test]
fn a_pair_of_one_with_one_and_a_group_with_no_equal_element_are_not_coarse() {
    let new = &[(
        "src/lib.rs",
        "pub struct Pair(pub u32, pub u16);\n\npub fn depot(g: u32) -> u32 {\n    let x = g;\n    x\n}\n",
    )];
    let (text, _, accepted) = Pair {
        old: OLD,
        new,
        intent: "replace { let a = g + 1; let b = a * 2; b } => { let x = g; x }",
    }
    .pairs();
    assert!(accepted, "{text}");
    assert!(text.contains("group 3 to 2"), "{text}");
}

#[test]
fn a_swap_written_as_a_replace_is_coarse_and_a_move_is_not() {
    let new = &[(
        "src/lib.rs",
        "pub struct Pair(pub u16, pub u32);\n\npub fn depot(g: u32) -> u32 {\n    let a = g + 1;\n    let b = a * 2;\n    b\n}\n",
    )];
    let swap = Pair {
        old: OLD,
        new,
        intent: "replace { pub u32, pub u16 } => { pub u16, pub u32 }",
    }
    .run();
    assert!(!swap.accepted && swap.text.contains("COARSE"), "{}", swap.text);
    let (text, _, accepted) = Pair {
        old: OLD,
        new,
        intent: "move { pub u16 } to before { pub u32 }",
    }
    .pairs();
    assert!(accepted, "{text}");
    assert!(
        text.contains("moved src/lib.rs:1 struct Pair > field `pub u16` -> src/lib.rs:1 struct Pair > field `pub u16`"),
        "{text}"
    );
}

#[test]
fn an_item_that_a_removed_file_has_and_an_added_file_has_is_coarse() {
    let old = &[("src/a.rs", "pub fn keep() -> u8 {\n    1\n}\n")];
    let new = &[("src/b.rs", "pub fn keep() -> u8 {\n    1\n}\n")];
    let checked = Pair {
        old,
        new,
        intent: "remove file \"src/a.rs\"\nadd file \"src/b.rs\"",
    }
    .run();
    assert!(checked.text.contains("keep: old line 1 = new line 1"), "{}", checked.text);
    let (text, _, accepted) = Pair {
        old,
        new,
        intent: "file \"src/a.rs\" => \"src/b.rs\" {}",
    }
    .pairs();
    assert!(
        accepted && text.contains("moved with its file src/a.rs:1-3 fn keep -> src/b.rs:1-3 fn keep by 1"),
        "{text}"
    );
}

#[test]
fn the_order_of_the_statements_does_not_change_the_pairs() {
    let one = "in fn depot {\n replace { let a = g + 1; } => { let a = g + 7; }\n replace { $k:stmt b } => { $k let c = b; c }\n}";
    let two = "in fn depot {\n replace { $k:stmt b } => { $k let c = b; c }\n replace { let a = g + 1; } => { let a = g + 7; }\n}";
    let a = Pair {
        old: OLD,
        new: NEW,
        intent: one,
    }
    .pairs()
    .0;
    let b = Pair {
        old: OLD,
        new: NEW,
        intent: two,
    }
    .pairs()
    .0;
    let cut = |text: &str| {
        text.lines()
            .map(|line| line.split(" by ").next().unwrap_or_default().to_string())
            .collect::<Vec<_>>()
    };
    assert_eq!(cut(&a), cut(&b));
}

#[test]
fn a_move_into_a_different_parent_is_a_moved_pair() {
    let old = &[("src/lib.rs", "fn a() {\n    x();\n    y();\n}\n\nfn b() {\n    z();\n}\n")];
    let new = &[("src/lib.rs", "fn a() {\n    x();\n}\n\nfn b() {\n    y();\n    z();\n}\n")];
    let (text, measure, accepted) = Pair {
        old,
        new,
        intent: "move { y(); } to before { z(); }",
    }
    .pairs();
    assert!(accepted, "{text}");
    assert!(
        text.contains("moved src/lib.rs:3 fn a > stmt `y();` -> src/lib.rs:6 fn b > stmt `y();` by 1"),
        "{text}"
    );
    assert!(measure.contains("moved 1"), "{measure}");
}

#[test]
fn the_review_shows_a_new_item_in_full_with_its_unsafe_flag() {
    let new = &[(
        "src/lib.rs",
        "pub struct Pair(pub u32, pub u16);\n\npub fn depot(g: u32) -> u32 {\n    let a = g + 1;\n    let b = a * 2;\n    b\n}\n\n#[cfg(unix)]\n#[must_use]\npub fn level(g: u32) -> u32 {\n    unsafe { g }\n}\n",
    )];
    let text = Pair {
        old: OLD,
        new,
        intent: "step \"Add a level.\" { add fn level }",
    }
    .review();
    assert!(text.contains("step \"Add a level.\"\n  [1] add fn level\n"), "{text}");
    assert!(
        text.contains(
            "+    9  #[cfg(unix)]\n      +   10  #[must_use]\n      +   11  pub fn level(g: u32) -> u32 {\n      +   12      unsafe { g }\n"
        ),
        "{text}"
    );
    assert!(!text.contains("public API"), "{text}");
    assert!(text.contains("  [1] `unsafe` tokens grow from 0 to 1: src/lib.rs fn level\n"), "{text}");
}
