//! The tests of the files and the folders that move, the targets in a new file, and the
//! scope chain of an `in` entry.

use crate::tests::Case;
use crate::tests_map::Tree;

const LIB: (&str, &str) = ("src/lib.rs", "pub fn a() {}\n");

#[test]
fn a_file_that_is_not_rust_gets_a_new_path() {
    let moved = |intent| Tree {
        old: &[LIB, ("a/G.md", "# G\n")],
        new: &[LIB, ("b/G.md", "# G\n")],
        intent,
    };
    moved("file \"a/G.md\" => \"b/G.md\"").equal();
    moved("file \"a/G.md\" => \"b/G.md\" { }").equal();
    // Controls: statements in a file that is not Rust, and a path that the new tree does not have.
    moved("file \"a/G.md\" => \"b/G.md\" { text \"G\" => \"H\" }").not_equal("is not source code, so it takes no statements");
    moved("file \"a/G.md\" => \"c/G.md\"").not_equal("the new tree must have \"c/G.md\"");
    let changed = |intent| Tree {
        old: &[LIB, ("a/G.md", "# G\n")],
        new: &[LIB, ("b/G.md", "# G two\n")],
        intent,
    };
    changed("file \"a/G.md\" => \"b/G.md\" changed").equal();
    changed("file \"a/G.md\" => \"b/G.md\"").not_equal("its bytes differ");
}

const FOLDER_OLD: &[(&str, &str)] = &[
    ("a/src/lib.rs", "mod m;\npub fn f() {}\n"),
    ("a/src/m.rs", "pub fn g() -> u8 {\n    1\n}\n"),
    ("a/README.md", "# A\n"),
];
const FOLDER_NEW: &[(&str, &str)] = &[
    ("b/src/lib.rs", "mod m;\npub fn f() {}\n"),
    ("b/src/m.rs", "pub fn g() -> u8 {\n    2\n}\n"),
    ("b/README.md", "# A\n"),
];

#[test]
fn a_folder_moves_and_a_file_in_it_keeps_its_statements() {
    let case = |intent| Tree {
        old: FOLDER_OLD,
        new: FOLDER_NEW,
        intent,
    };
    case("folder \"a\" => \"b\"\nfile \"a/src/m.rs\" { replace { 1 } => { 2 } }").equal();
    case("folder \"a\" => \"b\"\nfile \"b/src/m.rs\" { replace { 1 } => { 2 } }").equal();
    let pairs = case("folder \"a\" => \"b\"\nfile \"a/src/m.rs\" { replace { 1 } => { 2 } }").pairs();
    assert!(
        pairs.contains("moved with its file x2 a/src/lib.rs:1-2 mod m … fn f -> b/src/lib.rs:1-2 mod m … fn f by 1"),
        "{pairs}"
    );
    assert!(
        pairs.contains("changed (in parts) a/src/m.rs:1-3 fn g -> b/src/m.rs:1-3 fn g by 2"),
        "{pairs}"
    );
    assert!(pairs.contains("2 units move only with their file"), "{pairs}");
    // Controls: the changed file with no statement, and a folder with no file.
    case("folder \"a\" => \"b\"").not_equal("DIFFERS");
    case("folder \"c\" => \"b\"\nfolder \"a\" => \"b\"\nfile \"a/src/m.rs\" { replace { 1 } => { 2 } }")
        .not_equal("the old tree has no file under \"c\"");
}

#[test]
fn a_folder_move_is_true_only_when_each_file_has_its_partner() {
    let case = |intent| Tree {
        old: &[("a/src/lib.rs", "pub fn f() {}\n"), ("a/NOTES.md", "x\n")],
        new: &[("b/src/lib.rs", "pub fn f() {}\n")],
        intent,
    };
    case("folder \"a\" => \"b\"").not_equal("1 of 2 files under \"a\" have no partner in the new tree: \"a/NOTES.md\"");
    case("folder \"a\" => \"b\"\nremove file \"a/NOTES.md\"").equal();
}

const NEW_FILE_OLD: (&str, &str) = ("src/lib.rs", "mod n;\nfn f() {\n    let a = 1;\n    let b = 2;\n}\n");

#[test]
fn a_target_in_a_new_file_needs_no_add_file() {
    let case = |new, intent| Tree {
        old: &[NEW_FILE_OLD],
        new,
        intent,
    };
    let moved: &[(&str, &str)] = &[
        ("src/lib.rs", "mod n;\nfn f() {\n    let a = 1;\n}\n"),
        ("src/n.rs", "//! The part n.\n\npub fn p() {\n    let b = 2;\n}\n"),
    ];
    case(
        moved,
        "in file \"src/n.rs\" { add fn p }\nmove { let b = 2; } to fn p in file \"src/n.rs\"\ndoc file \"src/n.rs\"",
    )
    .equal();
    case(
        moved,
        "add file \"src/n.rs\" { add fn p }\nmove { let b = 2; } to fn p in file \"src/n.rs\"\ndoc file \"src/n.rs\"",
    )
    .equal();
    // Control: the doc lines of the new file need a statement.
    case(
        moved,
        "in file \"src/n.rs\" { add fn p }\nmove { let b = 2; } to fn p in file \"src/n.rs\"",
    )
    .not_equal("DIFFERS");
    let extracted: &[(&str, &str)] = &[
        ("src/lib.rs", "mod n;\nfn f() {\n    let a = 1;\n    n::p();\n}\n"),
        ("src/n.rs", "pub fn p() {\n    let b = 2;\n}\n"),
    ];
    case(extracted, "move { let b = 2; } => { n::p(); } to fn p in file \"src/n.rs\"").equal();
    case(extracted, "move { let b = 2; } => { n::p(); } to fn q in file \"src/n.rs\"").not_equal("FALSE");
}

#[test]
fn an_in_entry_takes_a_chain_of_scopes() {
    let case = |intent| Case {
        old: "struct S;\nstruct T;\n\nimpl S {\n    fn f() -> u8 {\n        1\n    }\n}\n\nimpl T {\n    fn f() -> u8 {\n        1\n    }\n}\n",
        new: "struct S;\nstruct T;\n\nimpl S {\n    fn f() -> u8 {\n        2\n    }\n}\n\nimpl T {\n    fn f() -> u8 {\n        1\n    }\n}\n",
        intent,
    };
    case("in fn f in impl { S } { replace { 1 } => { 2 } }").equal();
    case("in fn f in impl { S } in file \"src/lib.rs\" { replace { 1 } => { 2 } }").equal();
    // Controls: the chain names the other impl, and a scope with no chain fits two items.
    case("in fn f in impl { T } { replace { 1 } => { 2 } }").not_equal("DIFFERS");
    case("in fn f { replace { 1 } => { 2 } }").not_equal("FALSE");
}

/// The files that a check reads, by their paths.
struct Read {
    files: &'static [(&'static str, &'static str)],
    intent: &'static str,
}

impl Read {
    fn paths(&self) -> Vec<String> {
        let mut files = crate::files::Files::default();
        files
            .texts
            .extend(self.files.iter().map(|(path, text)| ((*path).to_string(), (*text).to_string().into())));
        let (old, _) = crate::narrow::Narrow {
            old: &files,
            new: &files,
            text: self.intent,
        }
        .files();
        old.texts.into_keys().collect()
    }
}

/// A key holds the runs of adjacent tokens of its pattern: a file with each name of the
/// pattern at other places is not read; spaces, comments, and a `,` between the tokens do not
/// count. The target of a move is no key.
#[test]
fn a_file_is_read_only_when_it_holds_the_runs_of_a_pattern() {
    let files: &[(&str, &str)] = &[
        ("src/a.rs", "fn a(s: &S) {\n    s.printed(1);\n}\n"),
        ("src/b.rs", "fn printed() {}\nfn b(s: &S) {\n    s.other(1);\n}\n"),
        ("src/c.rs", "fn c(s: &S) {\n    s /* why */ . printed(\n        1,\n    );\n}\n"),
        ("src/d.rs", "fn p() {}\n"),
    ];
    let read = Read {
        files,
        intent: "rewrite { s.printed($a) } => { s.printed($a)? }",
    };
    assert_eq!(read.paths(), ["src/a.rs", "src/c.rs"]);
    let moved = Read {
        files,
        intent: "move { s.other(1); } to fn p in file \"src/d.rs\"",
    };
    assert_eq!(moved.paths(), ["src/b.rs", "src/d.rs"]);
    // Controls: a hole between two runs, and a `…` run.
    let holes = Read {
        files,
        intent: "rewrite { $s.printed($..a) } => { 1 }",
    };
    assert_eq!(holes.paths(), ["src/a.rs", "src/c.rs"]);
    let item = Read {
        files,
        intent: "remove fn printed",
    };
    assert_eq!(item.paths(), ["src/b.rs"]);
}

/// Each form in backticks that an answer shows, and that starts with the word of a statement,
/// parses with no error. A template with a word in capitals (`in KIND NAME`) is no form.
fn forms_parse(text: &str) {
    let words = [
        "add ", "remove ", "replace ", "rewrite ", "move ", "doc ", "folder ", "wrap ", "copy ", "inline ",
    ];
    let template = |form: &str| {
        form.split(|c: char| !c.is_alphanumeric())
            .any(|word| word.len() > 2 && word.chars().all(|c| c.is_ascii_uppercase()))
    };
    let forms = text
        .split('`')
        .skip(1)
        .step_by(2)
        .filter(|form| words.iter().any(|word| form.starts_with(word)) && !template(form));
    for form in forms {
        let entries = crate::intent::Parser::parse(form, semilla_syntax::lang::Lang::Rust);
        let error = entries.iter().find(|entry| matches!(entry, crate::intent::Entry::Error { .. }));
        assert!(error.is_none(), "the form `{form}` of this answer does not parse: {error:?}\n{text}");
    }
}

#[test]
fn each_form_that_an_answer_shows_parses() {
    let moved = |intent| Case {
        old: "pub struct S;\npub struct P;\n\nimpl S {\n    fn g() {}\n}\n",
        new: "pub struct S;\npub struct P;\n\nimpl S {}\n\nimpl P {\n    fn g() {}\n}\n",
        intent,
    };
    let (text, _) = moved("in impl { S } { move fn g to impl { P } }").check();
    assert!(text.contains("write `add impl { P }`"), "{text}");
    forms_parse(&text);
    moved("in impl { S } { move fn g to impl { P } }\nadd impl { P }").equal();
    // The chain of a target in the order of the statement, and an `add` inside an added item.
    let chain = |intent| Case {
        old: "pub struct S;\n\nimpl S {\n    fn g() {}\n}\n\nmod m {\n    pub struct S;\n}\n",
        new: "pub struct S;\n\nimpl S {}\n\nmod m {\n    pub struct S;\n\n    impl S {\n        fn g() {}\n    }\n}\n",
        intent,
    };
    let (text, _) = chain("in impl { S } { move fn g to fn h in impl { S } in mod m }\nin mod m { add impl { S } }").check();
    assert!(text.contains("the new tree has 0 items `fn h in impl { S } in mod m`"), "{text}");
    forms_parse(&text);
    let (text, _) = chain("in impl { S } { remove fn g }\nin mod m { add impl { S }\nadd { fn g() {} } after { pub struct S; } }").check();
    assert!(text.contains("lies inside the node of new line 8 that statement 2 adds whole"), "{text}");
    forms_parse(&text);
}

#[test]
fn a_literal_change_to_a_manifest_must_explain_the_entire_file() {
    let check = |old, new, intent| crate::tests_map::Tree { old, new, intent };
    let old = &[("Cargo.toml", "[package]\nversion = \"1\"\n")];
    let new = &[("Cargo.toml", "[package]\nversion = \"2\"\n")];
    let intent = r#"file "Cargo.toml" changed "version = \"1\"" => "version = \"2\"""#;
    check(old, new, intent).equal();
    check(old, &[("Cargo.toml", "[package]\nversion = \"2\"\nother = true\n")], intent).not_equal("does not explain");
    check(&[("Cargo.toml", "version = \"1\"\nversion = \"1\"\n")], new, intent).not_equal("must occur once");
    check(&[("a.txt", "aaa")], &[("a.txt", "Xa")], r#"file "a.txt" changed "aa" => "X""#).not_equal("must occur once");
}

#[test]
fn a_toml_key_selects_one_value_and_preserves_every_other_byte() {
    let old = &[("Cargo.toml", "[package]\nedition = \"2018\" # keep\n[other]\nedition = \"2018\"\n")];
    let new = &[("Cargo.toml", "[package]\nedition = \"2021\" # keep\n[other]\nedition = \"2018\"\n")];
    let intent = r#"file "Cargo.toml" changed key "package.edition""#;
    Tree { old, new, intent }.equal();
    Tree {
        old,
        new,
        intent: r#"file "Cargo.toml" changed key "other.edition""#,
    }
    .not_equal("does not explain");
    Tree {
        old,
        new,
        intent: r#"file "Cargo.toml" changed key "missing.edition""#,
    }
    .not_equal("must contain a value");
    Tree {
        old,
        new: &[("Cargo.toml", "[package]\nedition = \"2021\" # revised\n[other]\nedition = \"2018\"\n")],
        intent,
    }
    .not_equal("does not explain");
    Tree {
        old: &[("Cargo.toml", "[dependencies]\nfoo = { features = ['x'], version = '1' }\n")],
        new: &[("Cargo.toml", "[dependencies]\nfoo = { features = ['x', 'y'], version = '1' }\n")],
        intent: r#"file "Cargo.toml" changed key "dependencies.foo.features""#,
    }
    .equal();
}

#[test]
fn checked_bulk_edits_require_every_selected_old_file() {
    let intent = r#"files under "cases" ending ".case" changed "one" => "two""#;
    let old = &[("cases/a.case", "one"), ("cases/sub/b.case", "one"), ("cases-other/c.case", "one")];
    let new = &[("cases/a.case", "two"), ("cases/sub/b.case", "two"), ("cases-other/c.case", "one")];
    Tree { old, new, intent }.equal();
    Tree {
        old,
        new: &[("cases/a.case", "two"), ("cases/sub/b.case", "one"), ("cases-other/c.case", "one")],
        intent,
    }
    .not_equal("does not explain");
}

#[test]
fn adding_and_removing_a_key_preserves_the_rest_of_the_manifest() {
    let small = &[("Cargo.toml", "[package]\nname = 'demo'\n")];
    let large = &[("Cargo.toml", "[package]\nname = 'demo'\nedition = '2024'\n")];
    let add = r#"file "Cargo.toml" added key "package.edition""#;
    Tree {
        old: small,
        new: large,
        intent: add,
    }
    .equal();
    Tree {
        old: large,
        new: small,
        intent: r#"file "Cargo.toml" removed key "package.edition""#,
    }
    .equal();
    Tree {
        old: small,
        new: &[("Cargo.toml", "[package]\nname = 'changed'\nedition = '2024'\n")],
        intent: add,
    }
    .not_equal("does not explain");
}

#[test]
fn dotted_and_inline_toml_keys_preserve_sibling_spelling() {
    let intent = r#"file "a.toml" added key "dep.features""#;
    for (before, after) in [
        (&[("a.toml", "dep = { x = 1 }\n")], &[("a.toml", "dep = { x = 1, features = [] }\n")]),
        (&[("a.toml", "dep = { x = 1 }\n")], &[("a.toml", "dep = { features = [], x = 1 }\n")]),
        (&[("a.toml", "dep.x = 1\r\n")], &[("a.toml", "dep.x = 1\r\ndep.features = []\r\n")]),
    ] {
        Tree {
            old: before,
            new: after,
            intent,
        }
        .equal();
    }
}

#[test]
fn literal_edits_apply_in_either_step_order() {
    let old = &[("config.txt", "head\nold\nseparator\ngone\n")];
    let new = &[("config.txt", "banner\nhead\nnew\nseparator\n")];
    let check = |intent| Tree { old, new, intent };
    check(
        r#"file "config.txt" changed { insert "banner\n" at start replace "old" => "new" }
file "config.txt" changed { delete "gone\n" at end }"#,
    )
    .equal();
    check(
        r#"file "config.txt" changed { delete "gone\n" at end }
file "config.txt" changed { insert "banner\n" at start replace "old" => "new" }"#,
    )
    .equal();
    check(r#"file "config.txt" changed { insert "banner\n" at start replace "old" => "new" }"#).not_equal("unexplained changes");
    check(r#"file "config.txt" changed { insert "banner\n" at start replace "old" => "new" delete "gone\n" delete "gone\n" }"#).not_equal("overlap");
    check(
        r#"file "config.txt" changed { insert "banner\n" at start replace "old" => "new" delete "gone\n" }
file "config.txt" changed"#,
    )
    .not_equal("both write");
}

#[test]
fn literal_edits_preserve_line_endings_and_allow_empty_files() {
    let check = |old, new, intent| Tree { old, new, intent }.equal();
    check(&[("a", "x\r\n")], &[("a", "x\n")], r#"file "a" changed { delete "\r" before "\n" }"#);
    check(&[("a", "x")], &[("a", "x\n")], r#"file "a" changed { insert "\n" after "x" }"#);
    check(&[("a", "")], &[("a", "x")], r#"file "a" changed { insert "x" at start }"#);
    check(&[("a", "x")], &[("a", "")], r#"file "a" changed { delete "x" }"#);
}

#[test]
fn an_anchor_selects_one_old_occurrence_and_the_new_bytes_must_match() {
    let check = |intent| Tree {
        old: &[("a", "a=old b=old")],
        new: &[("a", "a=old b=new")],
        intent,
    };
    check(r#"file "a" changed { replace "old" => "new" after "b=" }"#).equal();
    check(r#"file "a" changed { replace "old" => "new" at end }"#).equal();
    check(r#"file "a" changed { replace "old" => "new" after "=" }"#).not_equal("occur once");
    check(r#"file "a" changed { replace "old" => "bad" after "b=" }"#).not_equal("does not explain");
    check(r#"file "a" changed { insert "new" }"#).not_equal("insert needs");
}
