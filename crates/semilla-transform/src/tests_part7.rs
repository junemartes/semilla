//! The tests of part 7: a move into new code, the scopes of a renamed item, and doc forms.

use crate::coarse::Checker;
use crate::files::Files;
use crate::tests::Case;

/// The pairs text of a case, and true when the result equals the new tree.
fn pairs(case: &Case) -> (String, bool) {
    let files = |text: &str| {
        let mut files = Files::default();
        files.texts.insert("src/lib.rs".to_string(), text.to_string());
        files
    };
    let checked = Checker {
        old: &files(case.old),
        new: &files(case.new),
        text: case.intent,
    }
    .run();
    let text = checked.pairs.as_ref().map_or_else(|| checked.text.clone(), crate::pairs::Pairs::text);
    (text, checked.accepted)
}

const INTO_NEW_OLD: &str = "fn f() {\n    let a = 1;\n    let b = 2;\n}\n\nfn new() {}\n";
const INTO_NEW_NEW: &str = "fn f() {\n    let a = 1;\n    let b = c.b;\n}\n\nfn new() {\n    let m = if x {\n        0\n    } else {\n        let a = 1;\n        let b = 2;\n        b\n    };\n}\n";

/// A move into code that a different statement adds takes its place from the new tree: the
/// `add` leaves the range of the moved code open, and the move fills it. An `add` into an
/// empty body takes the one gap of the body.
#[test]
fn a_move_goes_into_code_that_an_add_adds() {
    let case = |intent| Case {
        old: INTO_NEW_OLD,
        new: INTO_NEW_NEW,
        intent,
    };
    let full = "in fn new { add { let m = … ; } }\nmove { let b = 2; } to fn new\nin fn f { add { let b = c.b; } }";
    case(full).equal();
    let (text, equal) = pairs(&case(full));
    assert!(equal, "{text}");
    assert!(
        text.contains("moved src/lib.rs:3 fn f > stmt `let b = 2;` -> src/lib.rs:11 fn new > stmt `let m = if x { …` > stmt `let b = 2;`"),
        "{text}"
    );
    // Control: with no statement that adds the code around it, the move has no place.
    case("move { let b = 2; } to fn new\nin fn f { add { let b = c.b; } }").not_equal("move: FALSE: the place of the added node is not found");
    // Control: an `add` that does not hold the moved code leaves it with no place.
    let other = Case {
        old: INTO_NEW_OLD,
        new: "fn f() {\n    let a = 1;\n}\n\nfn new() {\n    let m = 0;\n    let a = 1;\n    let b = 2;\n}\n",
        intent: "in fn new { add { let m = 0; } add { let a = 1; } }\nmove { let b = 2; } to fn new",
    };
    other.equal();
}

/// The same rule for old statements that go into a new closure, old expressions that go into
/// a new array, and a condition that comes back in the NEW of a `wrap`.
#[test]
fn a_move_fills_a_closure_an_array_and_the_new_of_a_wrap() {
    Case {
        old: "fn f() {\n    a();\n    b();\n    c();\n}\n",
        new: "fn f() {\n    let g = || {\n        a();\n        b();\n    };\n    c();\n}\n",
        intent: "in fn f { add { let g = … ; } }\nmove { a(); b(); } to fn f",
    }
    .equal();
    let array = |intent| Case {
        old: "fn f() {\n    let p = a + 1;\n    let q = b * 2;\n    h();\n}\n",
        new: "fn f() {\n    h();\n    k([a + 1, b * 2]);\n}\n",
        intent,
    };
    array("in fn f { add { k(…); } remove { let p = …; } remove { let q = …; } }\nmove { a + 1 } to fn f\nmove { b * 2 } to fn f").equal();
    // Control: with no move, the removed expressions are gone and the add writes them new.
    array("in fn f { add { k(…); } remove { let p = …; } remove { let q = …; } }").equal();
    // Control: a move of one expression only: the add writes the other one.
    array("in fn f { add { k(…); } remove { let p = …; } remove { let q = …; } }\nmove { a + 1 } to fn f").equal();
    let wrap = |intent| Case {
        old: "fn f() {\n    let c = x > 1;\n    a();\n}\n",
        new: "fn f() {\n    if x > 1 {\n        a();\n    }\n}\n",
        intent,
    };
    wrap("wrap { a(); } => { if x > 1 { … } }\nin fn f { remove { let c = …; } }\nmove { x > 1 } to fn f").equal();
    // Control: a move whose code no statement writes stays FALSE.
    wrap("wrap { a(); } => { if x > 1 { … } }\nin fn f { remove { let c = …; } }\nmove { x > 1 } to fn g").not_equal("move: FALSE");
}

/// The NEW of a `wrap` takes its text from the new tree, but the comments above the wrapped
/// code and at the end of its last line stay with the old code: they are not written twice.
#[test]
fn a_wrap_keeps_the_comments_of_the_wrapped_code_once() {
    Case {
        old: "fn f() {\n    // note\n    a();\n}\n",
        new: "fn f() {\n    if c {\n        // note\n        a();\n    }\n}\n",
        intent: "wrap { a(); } => { if c { … } }",
    }
    .equal();
    Case {
        old: "fn f() {\n    b();\n    a(); // end\n}\n",
        new: "fn f() {\n    if c {\n        b();\n        a(); // end\n    }\n}\n",
        intent: "wrap { b(); a(); } => { if c { … } }",
    }
    .equal();
}

const RENAMED_OLD: &str = "/// Make one.\nfn new() -> u8 {\n    1\n}\n\nfn g() -> u8 {\n    new()\n}\n";
const RENAMED_NEW: &str = "/// Make one with a seed.\nfn with_seed() -> u8 {\n    3\n}\n\n/// Make two.\nfn new() -> u8 {\n    2\n}\n\nfn g() -> u8 {\n    with_seed()\n}\n";

/// A scope and a `doc` name an item of the old tree by its old name: its new side is the
/// item of the name that a `rename` gives it, not a new item that takes the old name. The
/// word `old` says this; `new` names the added item, whose text no statement changes.
#[test]
fn a_scope_names_a_renamed_item_by_its_old_name() {
    let case = |intent| Case {
        old: RENAMED_OLD,
        new: RENAMED_NEW,
        intent,
    };
    let start = "rename fn new => with_seed\nadd fn new\n";
    let leak = |text: String| -> &'static str { Box::leak(text.into_boxed_str()) };
    case(leak(format!("{start}in fn new {{ replace {{ 1 }} => {{ 3 }} }}\ndoc fn new"))).equal();
    case(leak(format!("{start}in old fn new {{ replace {{ 1 }} => {{ 3 }} }}\ndoc old fn new"))).equal();
    // Control: the new name is no scope; the message names the old name.
    case(leak(format!("{start}in fn with_seed {{ replace {{ 1 }} => {{ 3 }} }}\ndoc fn new")))
        .not_equal("`with_seed` is the new name that a `rename` gives to `fn new`: name the old item by its old name");
    // Control: `new` names the added item.
    case(leak(format!("{start}in fn new {{ replace {{ 1 }} => {{ 3 }} }}\ndoc new fn new")))
        .not_equal("`doc new fn new` names the item that a statement adds");
}

/// `doc fn x` and `doc const X` on items that a `rename` renames take the docs of the new
/// names, and the COARSE hint shows this form.
#[test]
fn a_doc_of_a_renamed_item_takes_the_docs_of_its_new_name() {
    let case = |intent| Case {
        old: "/// A.\nfn x() {}\n\n/// C.\nconst X: u8 = 1;\n\nfn g() {\n    x();\n}\n",
        new: "/// B.\nfn y() {}\n\n/// D.\nconst Y: u8 = 1;\n\nfn g() {\n    y();\n}\n",
        intent,
    };
    case("rename fn x => y\nrename const X => Y\ndoc fn x\ndoc const X").equal();
    // Control: with no `doc const X`, the docs of the const differ.
    case("rename fn x => y\nrename const X => Y\ndoc fn x").not_equal("DIFFERS");
    let coarse = Case {
        old: "/// A.\n/// Same.\nfn x() {}\n\nfn g() {\n    x();\n}\n",
        new: "/// B.\n/// Same.\nfn y() {}\n\nfn g() {\n    y();\n}\n",
        intent: "rename fn x => y\nreplace { /// A.\n/// Same.\n} => { /// B.\n/// Same.\n}",
    };
    let (text, _) = coarse.check();
    assert!(
        text.contains("a finer form (the check accepts it in place of this statement):\n        doc fn x\n"),
        "{text}"
    );
}

/// Inside a move with a rename, an inner `doc`, `text`, and scope find the moved item by
/// its old name and by its new name.
#[test]
fn inner_statements_of_a_move_with_a_rename_find_the_item() {
    let files = |intent: &str| {
        let mut old = Files::default();
        old.texts.insert(
            "src/lib.rs".to_string(),
            "/// A one.\nfn x() {\n    let a = 1;\n}\n\nfn g() {}\n".to_string(),
        );
        let mut new = Files::default();
        new.texts.insert("src/lib.rs".to_string(), "fn g() {}\n".to_string());
        new.texts.insert(
            "src/b.rs".to_string(),
            "/// B one.\nfn y() {\n    let a = 1;\n    let c = 2;\n}\n".to_string(),
        );
        let checked = Checker {
            old: &old,
            new: &new,
            text: intent,
        }
        .run();
        assert!(checked.accepted, "{}", checked.text);
    };
    let head = "move { fn x … } to file \"src/b.rs\" {\n    rename fn x => y\n";
    files(&format!("{head}    doc fn x\n    in fn x {{ add {{ let c = 2; }} }}\n}}"));
    files(&format!(
        "{head}    text \"A one\" => \"B one\"\n    in fn x {{ add {{ let c = 2; }} }}\n}}"
    ));
    files(&format!("{head}    doc fn y\n    in fn y {{ add {{ let c = 2; }} }}\n}}"));
}

/// `doc variant NAME`, `doc field NAME`, and `doc file "P"` (the `//!` lines at the top of a
/// file) pair the doc lines of a variant, a field, and a crate or module root.
#[test]
fn a_doc_of_a_variant_a_field_and_a_file_root() {
    let case = |intent| Case {
        old: "//! Crate A.\n//! Same.\n\npub enum E {\n    /// Va.\n    A,\n    B,\n}\n\npub struct S {\n    /// Fa.\n    pub f: u8,\n}\n",
        new: "//! Crate B.\n//! Same.\n\npub enum E {\n    /// Vb.\n    A,\n    B,\n}\n\npub struct S {\n    /// Fb.\n    pub f: u8,\n}\n",
        intent,
    };
    case("doc variant A\ndoc field f in struct S\ndoc file \"src/lib.rs\"").equal();
    // Controls: a variant with equal docs, a name that is not there, and a missing statement.
    case("doc variant A\ndoc variant B\ndoc field f\ndoc file \"src/lib.rs\"").not_equal("the doc lines of variant `B` do not change");
    case("doc variant C\ndoc field f\ndoc file \"src/lib.rs\"").not_equal("the old tree has 0 variants `C` in the scope");
    case("doc variant A\ndoc field f").not_equal("DIFFERS");
}

/// A `text` with a line break fits a run of comment lines: the break stands for the end of a
/// line and the marker of the next one.
#[test]
fn a_text_over_more_than_one_line() {
    let doc = |intent| Case {
        old: "/// One two\n/// three four.\nfn a() {}\n",
        new: "/// One five\n/// six four.\nfn a() {}\n",
        intent,
    };
    doc("text \"two\nthree\" => \"five\nsix\"").equal();
    // Control: the text of one line does not fit over the break.
    doc("text \"two three\" => \"five six\"").not_equal("no comment, doc comment, or string literal in the scope holds the text");
    Case {
        old: "fn a() {\n    // One two\n    // three four.\n    b();\n}\n",
        new: "fn a() {\n    // One five\n    // six four.\n    b();\n}\n",
        intent: "text \"two\nthree\" => \"five\nsix\"",
    }
    .equal();
}

/// `move comment "PART" to ANCHOR` takes a plain comment to a different item; a doc line
/// moves with `move { /// … }`, and `comment` makes a plain comment a doc.
#[test]
fn a_comment_moves_and_a_comment_becomes_a_doc() {
    let case = |intent| Case {
        old: "// Note of a.\nfn a() {}\n\nfn b() {}\n",
        new: "fn a() {}\n\n// Note of a.\nfn b() {}\n",
        intent,
    };
    case("move comment \"Note of a.\" to before { fn b() {} }").equal();
    // Control: a wrong anchor gives a result that differs.
    case("move comment \"Note of a.\" to after { fn b() {} }").not_equal("a plain comment differs");
    Case {
        old: "/// Doc of a.\nfn a() {}\n\nfn b() {}\n",
        new: "fn a() {}\n\n/// Doc of a.\nfn b() {}\n",
        intent: "move { /// Doc of a.\n} to before { fn b() {} }",
    }
    .equal();
    Case {
        old: "// Plain note.\nfn a() {}\n",
        new: "/// Plain note.\nfn a() {}\n",
        intent: "comment \"Plain note.\" => \"/// Plain note.\"",
    }
    .equal();
}
