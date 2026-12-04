//! The tests of the relations between two places: a new file that moves and adds fill, and
//! an old item that gets a new name while a new item takes the old name.

use crate::tests::Case;
use crate::tests_map::Tree;

const OLD_A: &[(&str, &str)] = &[("src/a.rs", "fn f() {}\nfn g() {}\nfn h() {}\n")];
const NEW_AB: &[(&str, &str)] = &[
    ("src/a.rs", "fn g() {}\n"),
    ("src/b.rs", "use x;\nfn f() {}\nconst C: u8 = 1;\nfn h() {}\nconst D: u8 = 2;\n"),
];

#[test]
fn adds_find_their_place_among_the_nodes_that_moves_put_in_a_new_file() {
    let tree = Tree {
        old: OLD_A,
        new: NEW_AB,
        intent: "move { fn h() {} } to file \"src/b.rs\" at end\nmove { fn f() {} } to file \"src/b.rs\" at end\nfile \"src/b.rs\" { add { use x; } add { const C: u8 = 1; } add { const D: u8 = 2; } }",
    };
    let (text, accepted) = tree.check();
    assert!(accepted, "{text}");
    let pairs = tree.pairs();
    assert!(pairs.contains("moved src/a.rs:1 fn f -> src/b.rs:2 fn f by 2"), "{pairs}");
    assert!(pairs.contains("added - -> src/b.rs:3 const C by 4"), "{pairs}");
}

#[test]
fn add_file_with_a_body_holds_the_adds_among_the_moves() {
    let (text, accepted) = Tree {
        old: OLD_A,
        new: NEW_AB,
        intent: "add file \"src/b.rs\" { add { use x; } add { const C: u8 = 1; } add { const D: u8 = 2; } }\nmove { fn h() {} } to file \"src/b.rs\" at end\nmove { fn f() {} } to file \"src/b.rs\" at start",
    }
    .check();
    assert!(accepted, "{text}");
}

#[test]
fn add_file_whole_and_a_move_into_it_are_a_conflict() {
    let (text, accepted) = Tree {
        old: OLD_A,
        new: NEW_AB,
        intent: "add file \"src/b.rs\"\nmove { fn h() {} } to file \"src/b.rs\" at end\nmove { fn f() {} } to file \"src/b.rs\" at end",
    }
    .check();
    assert!(!accepted);
    assert!(
        text.contains("statement 1 (intent line 1) add: FALSE: conflict: `add file \"src/b.rs\"` takes the whole file"),
        "{text}"
    );
    assert!(text.contains("statement 2 (intent line 2) move: FALSE: conflict"), "{text}");
    assert!(text.contains("statement 3 (intent line 3) move: FALSE: conflict"), "{text}");
}

#[test]
fn an_anchor_in_a_new_file_fits_the_moved_code() {
    let tree = |intent| Tree {
        old: OLD_A,
        new: NEW_AB,
        intent,
    };
    let (text, accepted) = tree("move { fn h() {} } to file \"src/b.rs\" at end\nmove { fn f() {} } to file \"src/b.rs\" at end\nfile \"src/b.rs\" { add { use x; } add { const C: u8 = 1; } after { fn f() {} } add { const D: u8 = 2; } }").check();
    assert!(accepted, "{text}");
    let (text, accepted) = tree("move { fn h() {} } to file \"src/b.rs\" at end\nmove { fn f() {} } to file \"src/b.rs\" at end\nfile \"src/b.rs\" { add { use x; } add { const C: u8 = 1; } after { fn k() {} } add { const D: u8 = 2; } }").check();
    assert!(
        !accepted && text.contains("statement 4 (intent line 3) add: FALSE: the anchor fits no one node of the code that moves into \"src/b.rs\""),
        "{text}"
    );
}

#[test]
fn a_move_into_a_new_file_with_a_missing_add_differs() {
    let (text, accepted) = Tree {
        old: OLD_A,
        new: NEW_AB,
        intent: "move { fn h() {} } to file \"src/b.rs\" at end\nmove { fn f() {} } to file \"src/b.rs\" at end\nfile \"src/b.rs\" { add { use x; } add { const D: u8 = 2; } }",
    }
    .check();
    assert!(!accepted);
    assert!(text.contains("file \"src/b.rs\" DIFFERS"), "{text}");
}

const LEVEL_OLD: &str = "fn level(x: u8) -> u8 {\n    let a = x + 1;\n    a * 2\n}\nfn user() -> u8 {\n    level(3)\n}\n";
const LEVEL_NEW: &str = "fn generic_level<T: Into<u8>>(x: T) -> u8 {\n    let a = x.into() + 1;\n    a * 2\n}\nfn level(x: u8) -> u8 {\n    generic_level(x)\n}\nfn user() -> u8 {\n    level(3)\n}\n";

#[test]
fn a_new_item_takes_the_name_of_an_old_item_that_gets_a_new_name() {
    let tree = Tree {
        old: &[("src/lib.rs", LEVEL_OLD)],
        new: &[("src/lib.rs", LEVEL_NEW)],
        intent: "replace { fn level(x: u8) } => { fn generic_level<T: Into<u8>>(x: T) }\nreplace { x + 1 } => { x.into() + 1 }\nadd fn level",
    };
    let (text, accepted) = tree.check();
    assert!(accepted, "{text}");
    let pairs = tree.pairs();
    assert!(
        pairs.contains("changed src/lib.rs:1-4 fn level -> src/lib.rs:1-4 fn generic_level by 1,2"),
        "{pairs}"
    );
    assert!(pairs.contains("added - -> src/lib.rs:5-7 fn level by 3"), "{pairs}");
    Case {
        old: LEVEL_OLD,
        new: "fn generic_level(x: u8) -> u8 {\n    let a = x + 1;\n    a * 2\n}\nfn level(x: u8) -> u8 {\n    generic_level(x)\n}\nfn user() -> u8 {\n    level(3)\n}\n",
        intent: "in fn level { rename level => generic_level }\nadd fn level",
    }
    .equal();
}

#[test]
fn an_add_of_an_old_name_with_no_new_name_for_the_old_item_is_false() {
    let (text, accepted) = Tree {
        old: &[("src/lib.rs", LEVEL_OLD)],
        new: &[("src/lib.rs", LEVEL_NEW)],
        intent: "replace { x + 1 } => { x.into() + 1 }\nadd fn level",
    }
    .check();
    assert!(!accepted);
    assert!(
        text.contains("add: FALSE: the old tree has fn `level` already, and no other statement gives it a new name"),
        "{text}"
    );
}

#[test]
fn a_remove_and_an_add_of_one_name_stay_false() {
    let (text, accepted) = Tree {
        old: &[("src/lib.rs", LEVEL_OLD)],
        new: &[("src/lib.rs", LEVEL_NEW)],
        intent: "remove fn level\nadd fn level\nadd fn generic_level",
    }
    .check();
    assert!(!accepted);
    assert!(
        text.contains("statement 2 (intent line 2) add: FALSE: the old tree has fn `level` already"),
        "{text}"
    );
}

#[test]
fn a_move_that_keeps_the_old_name_frees_no_name() {
    let (text, accepted) = Tree {
        old: &[("src/lib.rs", "mod a {\n    fn level() {}\n}\nmod b {}\n")],
        new: &[("src/lib.rs", "mod a {\n    fn level() {}\n}\nmod b {\n    fn level() {}\n}\n")],
        intent: "in mod a { add fn level }",
    }
    .check();
    assert!(!accepted, "{text}");
    Case {
        old: LEVEL_OLD,
        new: LEVEL_NEW,
        intent: "replace { fn level(x: u8) } => { fn level<T: Into<u8>>(x: T) }\nreplace { x + 1 } => { x.into() + 1 }\nadd fn level",
    }
    .not_equal("DIFFERS");
}

#[test]
fn neighbors_compare_by_tokens_not_by_spaces() {
    Case {
        old: "fn f() { g(\"a_x\"); g(\"b\"); }\n",
        new: "fn f() {\n    g(\"x\");\n    h();\n    g(\"b\");\n}\n",
        intent: "replace { \"a_x\" } => { \"x\" }\nadd { h(); } after { g(\"a_x\"); }",
    }
    .equal();
    Case {
        old: "fn f() { g(\"a_x\"); g(\"b\"); }\n",
        new: "fn f() {\n    g(\"x\");\n    h();\n    g(\"b\");\n}\n",
        intent: "replace { \"a_x\" } => { \"x\" }\nadd { h(); } after { g(\"b\"); }",
    }
    .not_equal("the result has it between `g(\"b\");` and the edge of the list");
}

const RUN_OLD: &str =
    "fn run(v: &[u8]) -> u8 {\n    let n = v.len();\n    let mut s = 0;\n    for x in v {\n        s += x;\n    }\n    s + n as u8\n}\n";
const RUN_NEW: &str = "fn run(v: &[u8]) -> u8 {\n    let n = v.len();\n    sum(v) + n as u8\n}\n\n/// The sum.\nfn sum(v: &[u8]) -> u8 {\n    let mut s = 0;\n    for x in v {\n        s += *x;\n    }\n    s\n}\n";
const EXTRACT: &str = "move { let mut s = 0; for x in v { … } } => { } to fn sum {\n    replace { s += x; } => { s += *x; }\n    add { s } after { for x in v { … } }\n}\nreplace { s + n as u8 } => { sum(v) + n as u8 }";

#[test]
fn an_extract_moves_a_run_of_statements_into_a_new_function_and_pairs_each_statement() {
    let tree = Tree {
        old: &[("src/lib.rs", RUN_OLD)],
        new: &[("src/lib.rs", RUN_NEW)],
        intent: EXTRACT,
    };
    let (text, accepted) = tree.check();
    assert!(accepted, "{text}");
    let pairs = tree.pairs();
    assert!(pairs.contains("added - -> src/lib.rs:6-13 fn sum by 1"), "{pairs}");
    assert!(
        pairs.contains("moved src/lib.rs:3 fn run > stmt `let mut s = 0;` -> src/lib.rs:8 fn sum > stmt `let mut s = 0;` by 1"),
        "{pairs}"
    );
    assert!(
        pairs.contains("moved and changed src/lib.rs:5 fn run > stmt `for x in v { s …` > stmt `s += x;` -> src/lib.rs:10 fn sum > stmt `for x in v { s …` > stmt `s += *x;` by 1,2"),
        "{pairs}"
    );
    assert!(pairs.contains("added - -> src/lib.rs:12 fn sum > expr `s` by 3"), "{pairs}");
}

#[test]
fn an_extract_with_a_missing_inner_edit_or_a_wrong_call_differs() {
    let missing = "move { let mut s = 0; for x in v { … } } => { } to fn sum {\n    add { s } after { for x in v { … } }\n}\nreplace { s + n as u8 } => { sum(v) + n as u8 }";
    Case {
        old: RUN_OLD,
        new: RUN_NEW,
        intent: missing,
    }
    .not_equal("DIFFERS");
    let call = "move { let mut s = 0; for x in v { … } } => { sum(v); } to fn sum {\n    replace { s += x; } => { s += *x; }\n    add { s } after { for x in v { … } }\n}\nreplace { s + n as u8 } => { sum(v) + n as u8 }";
    Case {
        old: RUN_OLD,
        new: RUN_NEW,
        intent: call,
    }
    .not_equal("DIFFERS");
}

#[test]
fn an_extract_into_an_item_that_is_not_new_is_false() {
    Case {
        old: RUN_OLD,
        new: RUN_NEW,
        intent: "move { let mut s = 0; for x in v { … } } => { } to fn total",
    }
    .not_equal("move: FALSE: the new tree has 0 items `fn total` in the scope");
    Case {
        old: RUN_OLD,
        new: RUN_NEW,
        intent: "move { let mut s = 0; for x in v { … } } => { } to fn run",
    }
    .not_equal("move: FALSE: the old tree has fn `run` at line 1 already");
    Case {
        old: RUN_OLD,
        new: RUN_NEW,
        intent: "move { let mut s = 1; for x in v { … } } => { } to fn sum",
    }
    .not_equal("move: FALSE: the pattern fits no site");
}

#[test]
fn an_inline_puts_the_body_of_a_removed_function_at_its_one_call() {
    const OLD: &str = "fn run(v: &[u8]) -> u8 {\n    let n = v.len();\n    let t = { sum(v) };\n    t + n as u8\n}\n\n/// The sum.\nfn sum(v: &[u8]) -> u8 {\n    let mut s = 0;\n    for x in v {\n        s += *x;\n    }\n    s\n}\n";
    const NEW: &str = "fn run(v: &[u8]) -> u8 {\n    let n = v.len();\n    let t = {\n        let mut s = 0;\n        for x in v {\n            s += x;\n        }\n        s\n    };\n    t + n as u8\n}\n";
    let tree = Tree {
        old: &[("src/lib.rs", OLD)],
        new: &[("src/lib.rs", NEW)],
        intent: "inline fn sum into { sum(v) } {\n    replace { s += *x; } => { s += x; }\n}",
    };
    let (text, accepted) = tree.check();
    assert!(accepted, "{text}");
    let pairs = tree.pairs();
    assert!(pairs.contains("removed src/lib.rs:7-14 fn sum -> - by 1"), "{pairs}");
    assert!(
        pairs.contains(
            "moved src/lib.rs:9 fn sum > stmt `let mut s = 0;` -> src/lib.rs:4 fn run > stmt `let t = { let mut …` > stmt `let mut s = 0;` by 1"
        ),
        "{pairs}"
    );
    Case {
        old: OLD,
        new: NEW,
        intent: "inline fn sum into { sum(v) }",
    }
    .not_equal("DIFFERS");
    Case {
        old: OLD,
        new: NEW,
        intent: "inline fn sum into { v }",
    }
    .not_equal("inline: FALSE: the pattern of line 1 fits");
    Case {
        old: OLD,
        new: NEW,
        intent: "inline fn total into { sum(v) }",
    }
    .not_equal("inline: FALSE: the old tree has no fn `total` in the scope");
}
