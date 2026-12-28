//! The tests of part 5n: a pattern fits only whole tokens of the tree, an end run is not
//! empty, the place of a moved run in a body, the kind of a rename, and where a statement ends.

use crate::tests::Case;

const JOIN_OLD: &str = "fn f(a: bool, m: &M) -> bool {\n    assert!(a && m.data.len() > 0);\n    a && m.data.len() > 0\n}\n\nfn g(m: &M) -> usize {\n    let d = &m.data;\n    d.len()\n}\n";
const JOIN_NEW: &str = "fn f(a: bool, m: &M) -> bool {\n    assert!(a && m.data.len() > 0);\n    a && m.data.len() > 0\n}\n\nfn g(m: &M) -> usize {\n    let d = m;\n    d.len()\n}\n";

/// `&m.data` does not fit the second `&` of `&&`, in code and in a macro input.
#[test]
fn a_pattern_token_fits_only_a_whole_token_of_the_tree() {
    Case {
        old: JOIN_OLD,
        new: JOIN_NEW,
        intent: "rewrite { &m.data } => { m }",
    }
    .equal();
    // Control: spaces do not count, so `& &m.data` fits the whole `&&` in a macro input that
    // does not parse, where `&&` is two tokens of the tree with no space. In a macro input that
    // parses, a site is a node, and `&& m.data` is no node of `a && m.data.len() > 0`.
    let old = JOIN_OLD.replace("assert!(a && m.data.len() > 0)", "m!(a && m.data => x)");
    let old: &'static str = Box::leak(old.into_boxed_str());
    let new: &'static str = Box::leak(old.replace("m!(a && m.data", "m!(a m").into_boxed_str());
    Case {
        old,
        new,
        intent: "rewrite { & &m.data } => { m }",
    }
    .equal();
    let new: &'static str = Box::leak(JOIN_OLD.replace("assert!(a && m.data", "assert!(a m").into_boxed_str());
    Case {
        old: JOIN_OLD,
        new,
        intent: "rewrite { & &m.data } => { m }",
    }
    .not_equal("fits no site");
    // Control: a hole does not end inside `&&` either: `$a:tt` fits only the `&` of line 7.
    Case {
        old: JOIN_OLD,
        new: JOIN_NEW,
        intent: "rewrite { $a:tt m.data } => { m }",
    }
    .refused("HOLE: a hole of the statement holds code that changes: old \"src/lib.rs\" line 7: `&`");
}

/// `>>` that ends two generic lists is two tokens of the tree, in code and in a macro input.
#[test]
fn a_generic_type_fits_before_a_second_close_angle() {
    let old = "fn f() -> Vec<Vec<u8>> {\n    v!(Vec<Vec<u8>>)\n}\n";
    let new = "fn f() -> Vec<Vec<u16>> {\n    v!(Vec<Vec<u16>>)\n}\n";
    Case {
        old,
        new,
        intent: "rewrite { Vec<u8> } => { Vec<u16> }",
    }
    .equal();
    // Control: a shift in code is one token `>>`, so `> 1` does not fit its second `>`.
    Case {
        old: "fn f(a: u8) -> u8 {\n    a >> 1\n}\n",
        new: "fn f(a: u8) -> u8 {\n    a > 2\n}\n",
        intent: "rewrite { > 1 } => { 2 }",
    }
    .not_equal("");
}

const ELSE_OLD: &str = "fn f(x: bool, y: bool) {\n    if x {\n        a();\n    } else {\n        b();\n    }\n    if y {\n        c();\n    }\n}\n";

/// A named run at the end of a pattern binds the `else`, not an empty run.
#[test]
fn a_named_end_run_is_not_empty_outside_a_macro_input() {
    let new = ELSE_OLD.replace("if x", "if !x");
    let new: &'static str = Box::leak(new.into_boxed_str());
    Case {
        old: ELSE_OLD,
        new,
        intent: "replace { if x { $..b } $..c } => { if !x { $..b } $..c }",
    }
    .equal();
    // Control: at the end of a list element (here the end of the block) the end run can be
    // empty.
    let new = ELSE_OLD.replace("if y", "if !y");
    let new: &'static str = Box::leak(new.into_boxed_str());
    Case {
        old: ELSE_OLD,
        new,
        intent: "replace { if y { $..b } $..c } => { if !y { $..b } $..c }",
    }
    .equal();
    // Control: in a macro input the end run can be empty.
    Case {
        old: "fn f() {\n    v!(a b);\n    v!(a);\n}\n",
        new: "fn f() {\n    v!(z b);\n    v!(z);\n}\n",
        intent: "rewrite { a $..r } => { z $..r }",
    }
    .equal();
}

const INTO_OLD: &str = "fn f() {\n    let a = 1;\n    let b = a + 2;\n    g(b);\n}\n\nfn x() -> u8 {\n    let c = 3;\n    c.min(9)\n}\n";
const INTO_NEW: &str = "fn f() {\n    g(0);\n}\n\nfn x() -> u8 {\n    let c = 4;\n    let a = 1;\n    let b = a + 2;\n    c + b\n}\n";

/// A run that moves into a function body goes to the place of its code in the new tree, also
/// when a different statement changes each neighbor in its place.
#[test]
fn a_moved_run_takes_its_place_between_changed_neighbors() {
    let intent = "move { let a = 1; let b = a + 2; } to fn x\nreplace { g(b); } => { g(0); }\nin fn x {\n    replace { let c = 3; } => { let c = 4; }\n    replace { c.min(9) } => { c + b }\n}";
    let case = Case {
        old: INTO_OLD,
        new: INTO_NEW,
        intent,
    };
    let (text, equal) = case.check();
    assert!(equal, "{text}");
    // Control: a neighbor that is removed and a new one that is added are two elements, not
    // one at the same index: the place is not found.
    let new = INTO_NEW.replace("    let c = 4;\n", "    let d = 4;\n");
    let new: &'static str = Box::leak(new.into_boxed_str());
    let intent = "move { let a = 1; let b = a + 2; } to fn x\nreplace { g(b); } => { g(0); }\nin fn x {\n    remove { let c = 3; }\n    add { let d = 4; }\n    replace { c.min(9) } => { c + b }\n}";
    Case { old: INTO_OLD, new, intent }.not_equal("not found");
    // Control: the run at the wrong index is false.
    let new = "fn f() {\n    g(0);\n}\n\nfn x() -> u8 {\n    let a = 1;\n    let b = a + 2;\n    let c = 4;\n    c + b\n}\n";
    let intent = "move { let a = 1; let b = a + 2; } to fn x after { let c = 3; }\nreplace { g(b); } => { g(0); }\nin fn x {\n    replace { let c = 3; } => { let c = 4; }\n    replace { c.min(9) } => { c + b }\n}";
    Case { old: INTO_OLD, new, intent }.not_equal("");
}

const KIND_OLD: &str = "mod x {\n    pub struct Type;\n}\n\nfn x(a: x::Type) -> u8 {\n    a.x()\n}\n\nfn g() -> u8 {\n    x(x::Type)\n}\n";

/// A plain rename of a name that the scope has as a fn and as a module path has a note; a kind renames
/// only the tokens whose place can name it.
#[test]
fn a_rename_with_a_kind_renames_only_that_kind() {
    let fn_new = "mod x {\n    pub struct Type;\n}\n\nfn y(a: x::Type) -> u8 {\n    a.x()\n}\n\nfn g() -> u8 {\n    y(x::Type)\n}\n";
    Case {
        old: KIND_OLD,
        new: fn_new,
        intent: "rename x => y",
    }
    .not_equal("note: the name `x` names a value (\"src/lib.rs\" line 5) and a module or a type (\"src/lib.rs\" line 1)");
    Case {
        old: KIND_OLD,
        new: fn_new,
        intent: "rename fn x => y",
    }
    .equal();
    // Control: `rename mod` renames the module and each path segment before `::`.
    let mod_new = "mod y {\n    pub struct Type;\n}\n\nfn x(a: y::Type) -> u8 {\n    a.x()\n}\n\nfn g() -> u8 {\n    x(y::Type)\n}\n";
    Case {
        old: KIND_OLD,
        new: mod_new,
        intent: "rename mod x => y",
    }
    .equal();
    // Control: a name with one kind needs no kind, and `rename fn` renames a method call
    // when the scope defines the method.
    Case {
        old: "struct S;\n\nimpl S {\n    fn len(&self) -> u8 {\n        1\n    }\n}\n\nfn g(s: &S) -> u8 {\n    s.len()\n}\n",
        new: "struct S;\n\nimpl S {\n    fn size(&self) -> u8 {\n        1\n    }\n}\n\nfn g(s: &S) -> u8 {\n    s.size()\n}\n",
        intent: "rename fn len => size",
    }
    .equal();
    // Control: a kind with no place in the scope is false.
    Case {
        old: KIND_OLD,
        new: fn_new,
        intent: "rename macro x => y",
    }
    .not_equal("that can name a macro");
}

/// Each statement kind, followed on the next line by `in fn f { … }`, by `in file "P" { … }`,
/// or by a second statement: the statement ends at its last part, and the next line starts
/// a new entry.
#[test]
fn a_statement_ends_before_an_entry_on_the_next_line() {
    use crate::intent::{Entry, Parser};
    let kinds = [
        "replace { a(); } => { b(); }",
        "replace fn x",
        "replace fn x in impl { S }",
        "rewrite { a } => { b }",
        "rewrite { a } => { b } except in fn g",
        "remove { use a::b; }",
        "remove fn x",
        "remove fn x in file \"src/a.rs\"",
        "add { c(); }",
        "add fn x",
        "add { c(); } after { b(); }",
        "add comment \"// c\" before { fn g … }",
        "move { a(); } to after { b(); }",
        "move { a(); } to file \"src/b.rs\"",
        "move fn a to trait I",
        "move fn a in trait S to trait I",
        "move { let a = 1; } to fn x",
        "move { let a = 1; } => { g() } to fn g",
        "copy fn new to new_with",
        "inline fn sum into { sum(v) }",
        "inline let a",
        "rename a => b",
        "rename fn a => b",
        "text \"a\" => \"b\"",
        "doc fn x",
        "comment \"a\" => \"// b\"",
        "wrap { a(); } => { if c { … } }",
        "file \"Cargo.toml\" changed",
    ];
    let nexts = [
        ("in fn f { replace { g(1) } => { g(2) } }", 2),
        ("in file \"src/lib.rs\" { replace { g(1) } => { g(2) } }", 2),
        ("remove fn y", 2),
    ];
    let mut wrong = Vec::new();
    for kind in kinds {
        for (next, count) in nexts {
            let text = format!("{kind}\n{next}\n");
            let entries = Parser::parse(&text, semilla_syntax::lang::Lang::Rust);
            let errors = entries.iter().any(|entry| matches!(entry, Entry::Error { .. }));
            let ok = entries.len() == count && !errors && matches!(entries[0], Entry::Stmt(_));
            if !ok {
                wrong.push(format!("{text}=> {entries:?}"));
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "{} of {} cells:\n{}",
        wrong.len(),
        kinds.len() * nexts.len(),
        wrong.join("\n")
    );
}

/// An attribute added before an anchor goes under the plain comment of the anchor when the
/// new tree has that comment above the added attribute: the comment is not copied.
#[test]
fn an_added_attribute_does_not_copy_the_comment_of_its_anchor() {
    let old = "#[must_use]\n// Plain comment.\n#[inline]\nfn f() {}\n";
    Case {
        old,
        new: "#[must_use]\n// Plain comment.\n#[allow(x)]\n#[inline]\nfn f() {}\n",
        intent: "add { #[allow(x)] } before { #[inline] }",
    }
    .equal();
    // Control: the comment stays above the anchor in the new tree: the attribute goes above it.
    Case {
        old,
        new: "#[must_use]\n#[allow(x)]\n// Plain comment.\n#[inline]\nfn f() {}\n",
        intent: "add { #[allow(x)] } before { #[inline] }",
    }
    .equal();
    // Control: a different comment above the added attribute is new text: it is added.
    Case {
        old,
        new: "#[must_use]\n// Why.\n#[allow(x)]\n// Plain comment.\n#[inline]\nfn f() {}\n",
        intent: "add { #[allow(x)] } before { #[inline] }",
    }
    .equal();
    // Control: the new tree has the comment above the added node and above the anchor: the
    // added node takes its copy.
    Case {
        old: "// Head.\nfn a() {}\n",
        new: "// Head.\nfn z() {}\n\n// Head.\nfn a() {}\n",
        intent: "add fn z before { fn a … }",
    }
    .equal();
}

const HEAD_OLD: &str = "trait S {\n    fn a(&self) -> u8;\n    fn b(&self);\n}\n\nimpl S for T {\n    fn a(&self) -> u8 {\n        let x = 1;\n        x + 0\n    }\n    fn b(&self) {}\n}\n";
const HEAD_NEW: &str = "trait I {\n    fn a(&self) -> u16 {\n        let x = 1;\n        x + 0\n    }\n}\n\ntrait S {\n    fn b(&self);\n}\n\nimpl S for T {\n    fn b(&self) {}\n}\n";

/// A body moves into a trait declaration whose head a different statement changes: the one
/// declaration of the name takes the body.
#[test]
fn a_declaration_with_a_changed_head_takes_the_moved_body() {
    let intent = "add trait I\nmove fn a in trait S to trait I { replace { u8 } => { u16 } }\nmove { { let x = 1; x + 0 } } to fn a in trait I\nremove fn a in impl { S for T }";
    Case {
        old: HEAD_OLD,
        new: HEAD_NEW,
        intent,
    }
    .equal();
    // Control: two declarations of the name with other heads: no one of them takes the body.
    let old = HEAD_OLD.replace("trait S {\n", "trait R {\n    fn a(&self) -> i8;\n}\n\ntrait S {\n");
    let old: &'static str = Box::leak(old.into_boxed_str());
    let new = HEAD_NEW.replace("trait S {\n", "trait R {\n    fn a(&self) -> i8;\n}\n\ntrait S {\n");
    let new: &'static str = Box::leak(new.into_boxed_str());
    Case { old, new, intent }.not_equal("");
    // Control: with no move of the declaration, the body has no declaration to fill.
    Case {
        old: HEAD_OLD,
        new: HEAD_NEW,
        intent: "add trait I\nmove { { let x = 1; x + 0 } } to fn a in trait I\nremove fn a in impl { S for T }\nremove { fn a(&self) -> u8; }",
    }
    .not_equal("");
}
