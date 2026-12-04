//! The tests of the mapping forms: named nodes, steps above files, composition, and the
//! trivia that belongs to a node.

use crate::coarse::Checker;
use crate::files::Files;
use crate::tests::Case;

/// Several old files, several new files, and an intent file.
pub(crate) struct Tree {
    pub(crate) old: &'static [(&'static str, &'static str)],
    pub(crate) new: &'static [(&'static str, &'static str)],
    pub(crate) intent: &'static str,
}

impl Tree {
    fn files(list: &[(&str, &str)]) -> Files {
        let mut files = Files::default();
        files
            .texts
            .extend(list.iter().map(|(path, text)| ((*path).to_string(), (*text).to_string())));
        files
    }

    pub(crate) fn check(&self) -> (String, bool) {
        let (old, new) = (Tree::files(self.old), Tree::files(self.new));
        crate::tests_order::Orders {
            old: &old,
            new: &new,
            text: self.intent,
        }
        .same();
        crate::tests_mutants::Mutants {
            old: &old,
            new: &new,
            text: self.intent,
        }
        .no_panic();
        let checked = Checker {
            old: &old,
            new: &new,
            text: self.intent,
        }
        .run();
        crate::tests_named::Named { checked: &checked }.each_pair_names_a_statement();
        crate::tests_named::Viewed {
            old: &old,
            new: &new,
            text: self.intent,
            checked: &checked,
        }
        .each_changed_line_prints();
        crate::tests_named::Narrowed {
            old: &old,
            new: &new,
            text: self.intent,
            checked: &checked,
        }
        .same_result();
        (checked.text, checked.accepted)
    }

    /// The check with the measure of an accepted file after it, as the command `check` prints.
    pub(crate) fn measured(&self) -> (String, bool) {
        let (text, accepted) = self.check();
        let (old, new) = (Tree::files(self.old), Tree::files(self.new));
        let checked = Checker {
            old: &old,
            new: &new,
            text: self.intent,
        }
        .run();
        let measure = checked.pairs.as_ref().map_or_else(String::new, |pairs| pairs.measure().text());
        (text + &measure, accepted)
    }

    /// The pairs text of a file whose result equals the new tree.
    pub(crate) fn equal(&self) {
        let (text, accepted) = self.check();
        assert!(accepted, "{text}");
    }

    pub(crate) fn not_equal(&self, wanted: &str) {
        let (text, accepted) = self.check();
        assert!(!accepted, "{text}");
        assert!(text.contains(wanted), "`{wanted}` is not in:\n{text}");
    }

    pub(crate) fn pairs(&self) -> String {
        let (old, new) = (Tree::files(self.old), Tree::files(self.new));
        let checked = Checker {
            old: &old,
            new: &new,
            text: self.intent,
        }
        .run();
        crate::tests_named::Named { checked: &checked }.images_one_to_one();
        checked
            .pairs
            .as_ref()
            .map_or(checked.text.clone(), |pairs| pairs.text() + &pairs.measure().text())
    }
}

const ITEMS: &str = "use a::b;\n\n/// The first.\n#[inline]\nfn first() {}\n\n// About the last.\nfn last() {}\n";

#[test]
fn add_by_name_reads_the_new_tree_and_needs_no_place() {
    let new = "use a::b;\n\n/// The first.\n#[inline]\nfn first() {}\n\n/// New.\nfn mid(x: u8) -> u8 {\n    x + 1\n}\n\n// About the last.\nfn last() {}\n";
    Case {
        old: ITEMS,
        new,
        intent: "add fn mid",
    }
    .equal();
    Case {
        old: ITEMS,
        new,
        intent: "add { fn mid … }",
    }
    .equal();
    let new = "/// Top.\nfn top() {}\nuse a::b;\n\n/// The first.\n#[inline]\nfn first() {}\n\n// About the last.\nfn last() {}\n";
    Case {
        old: ITEMS,
        new,
        intent: "add fn top",
    }
    .equal();
}

#[test]
fn add_by_name_is_false_when_the_old_tree_has_the_item() {
    let new = ITEMS.replace("fn first() {}", "fn first() { g() }");
    let new = Box::leak(new.into_boxed_str());
    Case {
        old: ITEMS,
        new,
        intent: "add fn first",
    }
    .not_equal("the old tree has fn `first` already, and no other statement gives it a new name");
    Case {
        old: ITEMS,
        new,
        intent: "replace fn first",
    }
    .not_equal("keep: old line 4 = new line 4: `#[inline]`");
    Case {
        old: ITEMS,
        new,
        intent: "replace { fn first() {} } => { fn first() { g() } }",
    }
    .equal();
}

#[test]
fn remove_takes_the_docs_attributes_and_comments_of_its_node() {
    let new = "use a::b;\n\n// About the last.\nfn last() {}\n";
    Case {
        old: ITEMS,
        new,
        intent: "remove fn first",
    }
    .equal();
    Case {
        old: ITEMS,
        new,
        intent: "remove { fn first() {} }",
    }
    .equal();
    let new = "use a::b;\n\n/// The first.\n#[inline]\nfn first() {}\n";
    Case {
        old: ITEMS,
        new,
        intent: "remove fn last",
    }
    .equal();
    Case {
        old: ITEMS,
        new: ITEMS,
        intent: "remove fn last",
    }
    .not_equal("the new tree still has fn `last`");
}

#[test]
fn add_before_an_item_goes_above_its_docs() {
    let new = "use a::b;\n\nfn zero() {}\n/// The first.\n#[inline]\nfn first() {}\n\n// About the last.\nfn last() {}\n";
    Case {
        old: ITEMS,
        new,
        intent: "add { fn zero() {} } before { fn first() {} }",
    }
    .equal();
}

#[test]
fn replace_keeps_the_docs_unless_the_pattern_names_them() {
    let new = ITEMS.replace("fn first() {}", "fn first() -> u8 { 1 }");
    let new = Box::leak(new.into_boxed_str());
    Case {
        old: ITEMS,
        new,
        intent: "replace { fn first() {} } => { fn first() -> u8 { 1 } }",
    }
    .equal();
    let new = "fn f() {\n    h();\n}\n";
    Case {
        old: "fn f() {\n    // a\n    g();\n}\n",
        new,
        intent: "replace {\n // a\n g(); } => { h(); }",
    }
    .equal();
}

#[test]
fn fields_variants_and_arms_own_their_separator() {
    let old = "struct S {\n    a: u8,\n    // c\n    b: u8,\n    d: u8,\n}\n";
    let new = "struct S {\n    a: u8,\n    d: u8,\n}\n";
    Case {
        old,
        new,
        intent: "in struct S { remove { b: u8 } }",
    }
    .equal();
    Case {
        old,
        new,
        intent: "in struct S { remove { b: u8, } }",
    }
    .equal();
    let old = "enum E {\n    A,\n    /// doc\n    B(u8),\n}\n";
    Case {
        old,
        new: "enum E {\n    A,\n}\n",
        intent: "remove { B(u8) }",
    }
    .equal();
    let new = "struct S {\n    a: u8,\n    // c\n    b: u8,\n    c: Vec<u8>,\n    d: u8,\n}\n";
    Case {
        old: "struct S {\n    a: u8,\n    // c\n    b: u8,\n    d: u8,\n}\n",
        new,
        intent: "add { c: … }",
    }
    .equal();
    let old = "fn f(x: u8) -> u8 {\n    match x {\n        0 => 1,\n        _ => 2,\n    }\n}\n";
    let new = "fn f(x: u8) -> u8 {\n    match x {\n        _ => 2,\n    }\n}\n";
    Case {
        old,
        new,
        intent: "remove { 0 => 1 }",
    }
    .equal();
}

#[test]
fn a_trailing_separator_does_not_count_except_where_it_has_a_meaning() {
    Case {
        old: "fn f() { g(a, b) }\n",
        new: "fn f() {\n    g(\n        a,\n        b,\n    )\n}\n",
        intent: "",
    }
    .equal();
    Case {
        old: "fn f() -> (u8,) { (a,) }\n",
        new: "fn f() -> (u8,) { (a) }\n",
        intent: "",
    }
    .not_equal("DIFFERS");
    Case {
        old: "fn f() { m!(a, b) }\n",
        new: "fn f() { m!(a, b,) }\n",
        intent: "",
    }
    .not_equal("DIFFERS");
}

#[test]
fn a_statement_pattern_fits_only_a_whole_statement() {
    let old = "fn f() { let x = a.g(1); a.h(2); }\n";
    let new = "fn f() { let x = a.g(1); a.h(2)?; }\n";
    Case {
        old,
        new,
        intent: "rewrite { a.$f:ident($..x); } => { a.$f($..x)?; }",
    }
    .equal();
}

#[test]
fn a_comment_at_the_edge_of_a_hole_stays_in_the_hole() {
    let old = "fn f() {\n    loop {\n        g();\n\n        // keep me\n        h();\n    }\n}\n";
    let new = "fn f() {\n    loop {\n        k();\n        g();\n\n        // keep me\n        h();\n    }\n}\n";
    Case {
        old,
        new,
        intent: "rewrite { loop { g(); $..b } } => { loop { k(); g(); $..b } }",
    }
    .not_equal("a finer form (the check accepts it in place of this statement):\n        in fn f {\n                add { k(); }");
    Case {
        old,
        new,
        intent: "rewrite { loop { $..b } } => { loop { k(); $..b } }",
    }
    .equal();
}

#[test]
fn a_repeated_hole_binds_equal_text() {
    let old = "fn f() { g(a, b); g(c, c); }\n";
    let new = "fn f() { g(a, b); h(c); }\n";
    Case {
        old,
        new,
        intent: "rewrite { g($x, $x) } => { h($x) }",
    }
    .equal();
}

#[test]
fn a_comment_that_moves_differs() {
    Case {
        old: "fn f() {\n    // note\n    a();\n    b();\n}\n",
        new: "fn f() {\n    a();\n    // note\n    b();\n}\n",
        intent: "",
    }
    .not_equal("a plain comment differs");
}

#[test]
fn a_comment_of_several_lines_is_one_unit() {
    Case {
        old: "// one\n// two\nfn f() {}\n",
        new: "// three\nfn f() {}\n",
        intent: "comment \"one\" => \"// three\"",
    }
    .equal();
}

#[test]
fn a_step_holds_statements_for_many_files() {
    let tree = Tree {
        old: &[
            ("src/a.rs", "fn a() { x.unwrap(); }\n"),
            ("src/b.rs", "fn b() { y.unwrap(); }\nfn c() {}\n"),
        ],
        new: &[("src/a.rs", "fn a() { x?; }\n"), ("src/b.rs", "fn b() { y?; }\n")],
        intent: "step \"Use the try operator.\" {\n rewrite { $e.unwrap() } => { $e? }\n file \"src/b.rs\" { remove fn c }\n}",
    };
    let (text, equal) = tree.check();
    assert!(equal, "{text}");
    assert!(text.contains("true at \"src/a.rs\" line 1; \"src/b.rs\" line 1"), "{text}");
}

#[test]
fn two_blocks_for_one_file_both_apply() {
    Case {
        old: "fn f() { g(1); }\nfn h() {}\n",
        new: "fn f() { g(2); }\n",
        intent: "file \"src/lib.rs\" { replace { g(1); } => { g(2); } }\nfile \"src/lib.rs\" { remove fn h }",
    }
    .equal();
}

#[test]
fn a_new_file_is_a_statement_and_its_items_can_be_named() {
    let old: &[(&str, &str)] = &[("src/lib.rs", "mod a;\n")];
    let new: &[(&str, &str)] = &[
        ("src/lib.rs", "mod a;\n"),
        ("src/a.rs", "//! A.\n\nuse x::y;\n\n/// F.\nfn f() {}\n\nstruct S;\n"),
    ];
    let (text, equal) = Tree {
        old,
        new,
        intent: "add file \"src/a.rs\"",
    }
    .check();
    assert!(equal && text.contains("statement 1 (intent line 1) add: true"), "{text}");
    let intent = "add file \"src/a.rs\" {\n add {\n //! A.\n }\n add { use x::y; } add fn f add struct S }";
    let (text, equal) = Tree { old, new, intent }.check();
    assert!(equal, "{text}");
    let (text, equal) = Tree {
        old,
        new,
        intent: "add file \"src/a.rs\" { add fn f }",
    }
    .check();
    assert!(!equal && text.contains("DIFFERS"), "{text}");
}

#[test]
fn a_rewrite_holds_inner_statements_for_its_holes() {
    let old = "fn f() {\n    loop {\n        // old note\n        g();\n    }\n}\n";
    let new = "fn f() {\n    while c {\n        // new note\n        g();\n    }\n}\n";
    Case {
        old,
        new,
        intent: "rewrite { loop { $..b } } => { while c { $..b } } { comment \"old note\" => \"// new note\" }",
    }
    .equal();
}

#[test]
fn a_rename_composes_with_a_rewrite_that_uses_the_new_name() {
    let old = "fn f(v: Vec<u8>) -> usize {\n    let n = v.len();\n    n + v.len()\n}\n";
    let new = "fn f(items: Vec<u8>) -> usize {\n    let n = items.count();\n    n + items.count()\n}\n";
    Case {
        old,
        new,
        intent: "in fn f { rename v => items  rewrite { $x.len() } => { $x.count() } }",
    }
    .equal();
}

#[test]
fn a_replace_reads_its_new_side_from_the_new_tree_at_a_run() {
    let old = "fn f(x: u8) -> u8 {\n    x + 1\n}\n";
    let new = "fn f(x: u16) -> u16 {\n    let y = x * 2;\n    y + 1\n}\n";
    Case {
        old,
        new,
        intent: "replace { fn f(x: u8) -> u8 … } => { fn f(x: u16) -> u16 … }",
    }
    .equal();
}

#[test]
fn the_order_of_the_statements_does_not_change_the_result() {
    let old = "fn f() { a(); b(); c(); }\nfn g() {}\n";
    let new = "fn f() { a(); x(); c(); }\nfn h() {}\n";
    let parts = ["replace { b(); } => { x(); }", "remove fn g", "add fn h"];
    let orders = [[0, 1, 2], [2, 1, 0], [1, 2, 0]];
    let intents: Vec<String> = orders
        .iter()
        .map(|order| order.iter().map(|k| parts[*k]).collect::<Vec<_>>().join("\n"))
        .collect();
    for intent in intents {
        Case {
            old,
            new,
            intent: Box::leak(intent.into_boxed_str()),
        }
        .equal();
    }
}

#[test]
fn a_true_statement_never_gives_a_result_that_does_not_parse() {
    Case {
        old: "fn f() { a(); b(); }\n",
        new: "fn f() { a(); x; b(); }\n",
        intent: "add { x } after { a(); }",
    }
    .not_equal("FALSE: its result does not parse");
}

#[test]
fn a_conflict_names_each_statement() {
    let old = "fn f() { a(); b(); c(); }\n";
    let intent = "replace { a(); b(); } => { a(); } replace { b(); c(); } => { c(); } replace { b(); } => { }";
    let (text, _) = Case { old, new: old, intent }.check();
    assert!(
        text.contains("statement 1 (intent line 1) replace: FALSE: it changes the same tokens as statement 2"),
        "{text}"
    );
}

#[test]
fn a_comment_in_a_code_block_that_takes_the_brace_is_named() {
    let intent = "replace { /// doc }\n => { x }";
    let (text, _) = Case {
        old: "fn f() {}\n",
        new: "fn f() {}\n",
        intent,
    }
    .check();
    assert!(text.contains("the `//` comment at line 1 takes the `}` after it"), "{text}");
}

#[test]
fn a_comment_before_a_run_of_items_does_not_stop_a_fit() {
    let old = "// c\nstatic A: u8 = 1;\n// d\nstatic B: u8 = 2;\nimpl X {}\n";
    Case {
        old,
        new: "impl X {}\n",
        intent: "remove { static A: u8 = 1; static B: u8 = 2; }",
    }
    .equal();
}

#[test]
fn add_after_a_node_goes_after_its_comment_on_the_same_line() {
    Case {
        old: "fn f() {\n    a(); // note\n    b();\n}\n",
        new: "fn f() {\n    a(); // note\n    c();\n    b();\n}\n",
        intent: "add { c(); }",
    }
    .equal();
    Case {
        old: "fn f() {\n    a(); // note\n    b();\n}\n",
        new: "fn f() {\n    a(); // note\n    c();\n    b();\n}\n",
        intent: "in fn f { add { c(); } after { a(); } }",
    }
    .equal();
}

#[test]
fn a_lifetime_renames_and_a_comment_is_added_at_a_line_end() {
    Case {
        old: "fn f<'a>(x: &'a u8) -> &'a u8 { x }\n",
        new: "fn f<'g>(x: &'g u8) -> &'g u8 { x }\n",
        intent: "rename 'a => 'g",
    }
    .equal();
    Case {
        old: "fn f() {\n    a();\n    b();\n}\n",
        new: "fn f() {\n    a(); // One.\n    b();\n}\n",
        intent: "add {\n// One.\n} after { a(); }",
    }
    .equal();
}
