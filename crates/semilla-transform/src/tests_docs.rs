//! The tests of the doc form, of the finer forms that the check shows, and of the site of an
//! `add` in the new tree.

use crate::tests::Case;
use crate::tests_map::Tree;

const DOC_OLD: &str = "/// One.\n/// Two.\nfn f() {}\n\n/// Other.\nfn g() {}\n";

#[test]
fn doc_pairs_the_doc_lines_of_an_item_by_equal_text() {
    const NEW: &str = "/// One.\n/// New.\n/// Two.\n/// More.\nfn f() {}\n\n/// Other.\nfn g() {}\n";
    let tree = Tree {
        old: &[("src/lib.rs", DOC_OLD)],
        new: &[("src/lib.rs", NEW)],
        intent: "doc fn f",
    };
    let (text, accepted) = tree.check();
    assert!(accepted, "{text}");
    let pairs = tree.pairs();
    assert!(
        pairs.contains("kept src/lib.rs:1 fn f > doc `/// One.` -> src/lib.rs:1 fn f > doc `/// One.`"),
        "{pairs}"
    );
    assert!(pairs.contains("added - -> src/lib.rs:2 fn f > doc `/// New.` by 1"), "{pairs}");
    assert!(pairs.contains("added - -> src/lib.rs:4 fn f > doc `/// More.` by 1"), "{pairs}");
    Case {
        old: DOC_OLD,
        new: "/// Two.\nfn f() {}\n\n/// Other.\nfn g() {}\n",
        intent: "doc fn f",
    }
    .equal();
}

#[test]
fn doc_is_false_with_no_doc_change_or_no_item_and_changes_no_code() {
    Case {
        old: DOC_OLD,
        new: DOC_OLD,
        intent: "doc fn f",
    }
    .not_equal("doc: FALSE: the doc lines of fn `f` do not change");
    Case {
        old: DOC_OLD,
        new: "/// One.\nfn f() {}\n\n/// Other.\nfn g() {}\n",
        intent: "doc fn h",
    }
    .not_equal("doc: FALSE: the old tree has no fn `h` in the scope");
    Case {
        old: DOC_OLD,
        new: "/// One.\nfn f() { x(); }\n\n/// Other.\nfn g() {}\n",
        intent: "doc fn f",
    }
    .not_equal("DIFFERS");
    Case {
        old: DOC_OLD,
        new: "/// One.\n/// Two.\nfn f() {}\n\n/// Other, new.\nfn g() {}\n",
        intent: "doc fn f",
    }
    .not_equal("doc: FALSE: the doc lines of fn `f` do not change");
}

#[test]
fn a_coarse_doc_change_and_a_swap_show_a_finer_form_that_the_check_accepts() {
    let (text, _) = Case {
        old: "pub fn level(g: u8) -> u8 {\n    g\n}\n",
        new: "/// The level.\npub fn level(g: u8) -> u8 {\n    g\n}\n",
        intent: "replace { pub fn level … } => { /// The level.\npub fn level … }",
    }
    .check();
    assert!(
        text.contains("a finer form (the check accepts it in place of this statement):\n        doc fn level"),
        "{text}"
    );
    let (text, _) = Case {
        old: "pub struct Pair(pub u32, pub u16);\n",
        new: "pub struct Pair(pub u16, pub u32);\n",
        intent: "replace { pub struct Pair(pub u32, pub u16); } => { pub struct Pair(pub u16, pub u32); }",
    }
    .check();
    assert!(text.contains("move { pub u32 } to after { pub u16 }"), "{text}");
    let (text, _) = Case {
        old: "pub fn level<T>(g: u8, _t: T) -> u8 {\n    g\n}\n",
        new: "pub fn level(g: u8) -> u8 {\n    g\n}\n",
        intent: "replace { pub fn level<T>(g: u8, _t: T) } => { pub fn level(g: u8) }",
    }
    .check();
    assert!(
        text.contains("replace { pub fn level<T>($keep1, _t: T) } => { pub fn level($keep1) }"),
        "{text}"
    );
}

#[test]
fn a_site_of_an_add_inside_a_new_item_is_no_site() {
    Case {
        old: "use a::B;\n",
        new: "use c::D;\nuse a::B;\nfn f() {\n    use c::D;\n}\n",
        intent: "add { use c::D; } before { use a::B; }\nadd fn f",
    }
    .equal();
    Case {
        old: "use a::B;\n",
        new: "use c::D;\nuse a::B;\nfn f() {\n    use c::D;\n}\n",
        intent: "add { use c::D; } after { use a::B; }\nadd fn f",
    }
    .not_equal("is at a wrong place");
}

#[test]
fn an_anchor_chooses_the_site_of_an_add_in_its_item() {
    let old = "fn a() {\n    x();\n}\nfn b() {\n    y();\n}\n";
    let new = "fn a() {\n    x2();\n    z();\n}\nfn b() {\n    z();\n    y2();\n}\n";
    Case {
        old,
        new,
        intent: "replace { x(); } => { x2(); }\nreplace { y(); } => { y2(); }\nadd { z(); } after { x(); }\nadd { z(); } before { y(); }",
    }
    .equal();
    Case {
        old,
        new,
        intent: "replace { x(); } => { x2(); }\nreplace { y(); } => { y2(); }\nadd { z(); } after { x(); }\nadd { z(); } after { x(); }",
    }
    .not_equal("FALSE");
    Case {
        old: "fn a() {\n    x();\n}\n",
        new: "fn a() {\n    z();\n    x();\n    z();\n}\n",
        intent: "add { z(); } after { x(); }",
    }
    .not_equal("add: true at \"src/lib.rs\" line 4");
    // The anchor names the new node next to it; the other one needs its own statement.
    Case {
        old: "fn a() {\n    x();\n}\n",
        new: "fn a() {\n    z();\n    x();\n    z();\n}\n",
        intent: "add { z(); } after { x(); }\nadd { z(); } before { x(); }",
    }
    .equal();
}

#[test]
fn a_run_hole_keeps_a_trailing_comma_that_counts() {
    let old = "mod m {\n    #[allow(a, b,)]\n    const C: () = ();\n}\n";
    Case {
        old,
        new: "mod m {\n    #[allow(a, b,)]\n    const D: () = ();\n}\n",
        intent: "replace { #[allow($..a)] const C: () = (); } => { #[allow($..a)] const D: () = (); }",
    }
    .equal();
    Case {
        old,
        new: "mod m {\n    #[allow(a, b)]\n    const D: () = ();\n}\n",
        intent: "replace { #[allow($..a)] const C: () = (); } => { #[allow($..a)] const D: () = (); }",
    }
    .not_equal("DIFFERS");
}
