//! The tests of the honest `add`: the place of an added node is shown in the result, two
//! statements never add one node, and the wrong `false` answers of the fit are gone.

use crate::tests::Case;

#[test]
fn add_after_the_first_of_two_equal_lines_is_false_with_the_neighbors() {
    Case {
        old: "fn f() {\n    a();\n    b();\n    a();\n}\n",
        new: "fn f() {\n    a();\n    b();\n    a();\n    x();\n}\n",
        intent: "add { x(); }",
    }
    .not_equal("the result has it between `b();` and `a();`; the new tree has it between `a();` and the edge of the list");
    Case {
        old: "fn f() {\n    a();\n    b();\n    a();\n}\n",
        new: "fn f() {\n    a();\n    b();\n    a();\n    x();\n}\n",
        intent: "add { x(); } after { b(); a(); }",
    }
    .equal();
}

#[test]
fn add_next_to_the_new_side_of_a_replace_is_false_until_the_place_is_given() {
    let (old, new) = ("fn f() {\n    p();\n    q();\n}\n", "fn f() {\n    p();\n    q2();\n    x();\n}\n");
    Case {
        old,
        new,
        intent: "replace { q(); } => { q2(); }\nadd { x(); }",
    }
    .not_equal("statement 2 (intent line 2) add: FALSE: the node of new line 4 is at a wrong place");
    Case {
        old,
        new,
        intent: "replace { q(); } => { q2(); }\nadd { x(); } after { q(); }",
    }
    .equal();
}

#[test]
fn two_statements_that_add_one_node_are_a_conflict() {
    Case {
        old: "fn f() {\n    a1();\n}\nfn g() {\n    a2();\n}\n",
        new: "fn f() {\n    a1();\n    z();\n}\nfn g() {\n    a2();\n    z();\n}\n",
        intent: "add { z(); }\nin fn g { add { z(); } }",
    }
    .not_equal("it adds the node of new line 7 that statement 2 adds too");
}

#[test]
fn add_with_full_text_and_a_place_keeps_the_docs_of_the_new_tree() {
    Case {
        old: "fn a() {}\n",
        new: "fn a() {}\n\n/// Doc of b.\nfn b() {}\n",
        intent: "add { fn b() {} } after { fn a() {} }",
    }
    .equal();
}

#[test]
fn add_of_an_item_that_the_old_scope_has_is_false() {
    Case {
        old: "struct S;\n\nfn level() {}\n",
        new: "struct S;\n\n#[inline]\nfn level() {}\n",
        intent: "add { #[inline] fn level() {} }",
    }
    .not_equal("the old tree has fn `level` already");
    Case {
        old: "struct S;\n\n/// Doc.\nfn level() {}\n",
        new: "struct S;\n\n/// Doc.\n#[inline]\nfn level() {}\n",
        intent: "add { #[inline] }",
    }
    .equal();
}

#[test]
fn add_of_a_match_arm_with_an_attribute_parses() {
    Case {
        old: "fn f(x: u8) -> u8 {\n    match x {\n        0 => 1,\n        _ => 2,\n    }\n}\n",
        new: "fn f(x: u8) -> u8 {\n    match x {\n        0 => 1,\n        #[cfg(test)]\n        1 => 3,\n        _ => 2,\n    }\n}\n",
        intent: "add { #[cfg(test)] 1 => 3 }",
    }
    .equal();
}

#[test]
fn a_trailing_comma_does_not_count_in_the_fit_of_a_pattern() {
    Case {
        old: "fn f() {\n    g(1);\n}\n",
        new: "fn f() {\n    g(1, 2);\n}\n",
        intent: "add { 2, }",
    }
    .equal();
    Case {
        old: "fn f() {\n    g(\n        1,\n        2,\n    );\n}\n",
        new: "fn f() {\n    g(1, 3);\n}\n",
        intent: "replace { g(1, 2) } => { g(1, 3) }",
    }
    .equal();
}

#[test]
fn a_move_and_an_add_at_one_place_take_their_order_from_the_new_tree() {
    Case {
        old: "fn f() {\n    a();\n    m();\n    b();\n}\n",
        new: "fn f() {\n    a();\n    b();\n    x();\n    m();\n}\n",
        intent: "move { m(); } to after { b(); }\nadd { x(); }",
    }
    .equal();
}

#[test]
fn an_inner_replace_of_the_whole_moved_node_composes() {
    Case {
        old: "fn f() {\n    a();\n    m();\n    b();\n}\n",
        new: "fn f() {\n    a();\n    b();\n    m2();\n}\n",
        intent: "move { m(); } to after { b(); } { replace { m(); } => { m2(); } }",
    }
    .equal();
}

#[test]
fn statements_after_a_brace_with_no_pair_are_not_checked() {
    let (text, equal) = Case {
        old: "fn f() {\n    a();\n}\nfn g() {\n    a();\n}\n",
        new: "fn f() {\n    b();\n}\nfn g() {\n    a();\n}\n",
        intent: "step \"s\" {\n    in fn f {\n        rewrite { a() } => { b() }\n}\n",
    }
    .check();
    assert!(!equal, "{text}");
    assert!(text.contains("has no `}`, so no statement from there to line 4 is checked"), "{text}");
    assert!(!text.contains("rewrite: true"), "{text}");
}

#[test]
fn a_comment_of_the_pattern_below_the_docs_keeps_the_docs() {
    Case {
        old: "/// Doc.\n#[inline]\n// note\nfn f() {}\n",
        new: "/// Doc.\n#[inline]\n// new note\nfn f() {}\n",
        intent: "replace { // note\nfn f() {} } => { // new note\nfn f() {} }",
    }
    .equal();
}

#[test]
fn a_false_statement_shows_its_holes_and_its_result_line() {
    Case {
        old: "fn f() {\n    g(a, b);\n}\n",
        new: "fn f() {\n    g(b, a);\n}\n",
        intent: "rewrite { g($x, $y) } => { g($x, $y,, ) }",
    }
    .not_equal("the holes at its first site: $x = `a`, $y = `b`");
}
