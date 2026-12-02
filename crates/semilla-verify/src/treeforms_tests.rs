//! Unit tests of design 132: the head form and the forms of a run of statements, checked on two
//! loaded trees.

use super::*;

/// Writes one tree of the crate `shop` with one file `src/lib.rs`.
fn tree(lib: &str) -> (tempfile::TempDir, Workspace) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("Cargo.toml"),
        "[package]\nname = \"shop\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .unwrap();
    std::fs::create_dir_all(dir.path().join("src")).unwrap();
    std::fs::write(dir.path().join("src/lib.rs"), lib).unwrap();
    let ws = Workspace::load_for_tests(dir.path()).unwrap();
    (dir, ws)
}

const OLD: &str =
    "/// The total.\n#[inline]\npub fn total(x: u32) -> u32 {\n    let y = x + 1;\n    y\n}\n\nuse std::fmt;\n\npub const LIMIT: u32 = 10;\n";
const NEW: &str = "/// The total.\n#[inline]\npub fn total(x: u64,) -> u64 {\n    let y = x + 1;\n    println!(\"{y}\");\n    let z = y;\n    z\n}\n\nuse std::{fmt, io};\n\npub const LIMIT: u32 = 20;\n";

/// The result of one form on the trees of `OLD` and `NEW`.
fn check(kind: Kind, place: &str, code: &[&str]) -> Result<Stated, String> {
    let ((_old_dir, old), (_new_dir, new)) = (tree(OLD), tree(NEW));
    let code: Vec<String> = code.iter().map(|text| (*text).to_string()).collect();
    TreeForm {
        kind,
        trees: [&old, &new],
        place,
        code: &code,
    }
    .check()
    .map_err(|miss| match miss {
        Miss::False(cause) => cause,
        Miss::Waits(cause) => format!("waits: {cause}"),
    })
}

#[test]
fn a_head_form_holds_on_the_tokens_of_the_two_heads_and_states_the_lines_of_the_heads() {
    let found = check(
        Kind::Head,
        "shop::total",
        &["#[inline] pub fn total(x: u32) -> u32", "#[inline]\n pub fn total(x: u64) -> u64"],
    )
    .unwrap();
    assert_eq!(Position::list(&found.lines), "src/lib.rs:2-3, src/lib.rs:-2-3", "{found:?}");
    assert!(
        found
            .check
            .contains("`#[inline] pub fn total(x: u32) -> u32` → `#[inline] pub fn total(x: u64,) -> u64`"),
        "{found:?}"
    );
    // A hole takes the same tokens on the two sides.
    check(Kind::Head, "shop::total", &["… -> u32", "… -> u64"]).unwrap_err();
    check(
        Kind::Head,
        "shop::total",
        &["#[inline] pub fn total(x: u32) …", "#[inline] pub fn total(x: u64) …"],
    )
    .unwrap_err();
    check(Kind::Head, "shop::total", &["#[inline] … u32) -> u32", "#[inline] … u64) -> u64"]).unwrap();
    // A wrong head, an equal pair, and a place with no item are false with the cause.
    let wrong = check(Kind::Head, "shop::total", &["pub fn total(x: u32) -> u32", "pub fn total(x: u64) -> u64"]).unwrap_err();
    assert!(
        wrong.contains("the head of `shop::total` in the old tree is `#[inline] pub fn total(x: u32) -> u32`"),
        "{wrong}"
    );
    check(Kind::Head, "shop::total", &["fn a()", "fn a()"]).unwrap_err();
    check(Kind::Head, "shop::none", &["fn a()", "fn b()"]).unwrap_err();
}

#[test]
fn a_head_form_states_a_constant_value_and_a_use_line_of_a_file() {
    let value = check(Kind::Head, "shop::LIMIT", &["pub const LIMIT: u32 = 10;", "pub const LIMIT: u32 = 20;"]).unwrap();
    assert_eq!(Position::list(&value.lines), "src/lib.rs:12, src/lib.rs:-10", "{value:?}");
    let line = check(Kind::Head, "src/lib.rs", &["use std::fmt;", "use std::{fmt, io};"]).unwrap();
    assert_eq!(Position::list(&line.lines), "src/lib.rs:10, src/lib.rs:-8", "{line:?}");
    check(Kind::Head, "src/lib.rs", &["use std::io;", "use std::{fmt, io};"]).unwrap_err();
}

#[test]
fn a_run_of_statements_holds_where_a_body_has_it_more_times_on_its_side() {
    let new = check(Kind::Inserted, "shop::total", &["println!(\"{y}\"); let z = y;"]).unwrap();
    assert_eq!(Position::list(&new.lines), "src/lib.rs:5-6", "{new:?}");
    // A tail expression is a part of a run; a module and a file are places too.
    check(Kind::Inserted, "shop", &["let z = y; z"]).unwrap();
    check(Kind::Inserted, "src/lib.rs", &["println!(\"{y}\");"]).unwrap();
    let gone = check(Kind::Deleted, "shop::total", &["y"]).unwrap();
    assert_eq!(Position::list(&gone.lines), "src/lib.rs:-5", "{gone:?}");
    // A statement of the two bodies, a statement of the other side, and no statement are false.
    let same = check(Kind::Inserted, "shop::total", &["let y = x + 1;"]).unwrap_err();
    assert!(same.contains("as many times in the other tree"), "{same}");
    let kept = check(Kind::Deleted, "shop::total", &["let y = x + 1;"]).unwrap_err();
    assert!(kept.contains("as many times in the other tree"), "{kept}");
    let other = check(Kind::Deleted, "shop::total", &["let z = y;"]).unwrap_err();
    assert!(other.contains("no body of `shop::total` in the old tree"), "{other}");
    check(Kind::Inserted, "shop::total", &[""]).unwrap_err();
}

#[test]
fn a_body_form_holds_when_each_hole_takes_the_same_tokens_on_the_two_sides() {
    let found = check(
        Kind::Body,
        "shop::total",
        &["{ let y = x + 1; … }", "{ let y = x + 1; println!(\"{y}\"); let z = y; z }"],
    )
    .unwrap_err();
    assert!(found.contains("does not fit"), "{found}");
    let found = check(Kind::Body, "shop::total", &["{ … y }", "{ … println!(\"{y}\"); let z = y; z }"]).unwrap();
    assert_eq!(Position::list(&found.lines), "src/lib.rs:3-8, src/lib.rs:-3-6", "{found:?}");
    // The two sides of a hole differ: false. Equal codes name no edit: false.
    check(Kind::Body, "shop::total", &["{ … }", "{ … }"]).unwrap_err();
    check(Kind::Body, "shop::total", &["{ let y = x + 2; … }", "{ let y = x + 1; … }"]).unwrap_err();
    check(Kind::Body, "shop::none", &["{ a }", "{ b }"]).unwrap_err();
}

#[test]
fn a_doc_test_form_holds_on_the_record_and_waits_with_no_record_of_a_tree() {
    let plain = "/// The fee.\npub fn fee() {}\n";
    let block = "/// The fee.\n///\n/// ```\n/// shop::fee();\n/// ```\npub fn fee() {}\n";
    let ((_old_dir, old), (_new_dir, new)) = (tree(plain), tree(block));
    let form = |what: What| {
        TreeForm {
            kind: Kind::DocTest(what),
            trees: [&old, &new],
            place: "shop::fee",
            code: &[],
        }
        .check()
    };
    let added = form(What::Added).unwrap();
    assert_eq!(Position::list(&added.lines), "src/lib.rs:1-5, src/lib.rs:-1", "{added:?}");
    assert!(matches!(form(What::Changed), Err(Miss::False(cause)) if cause.contains("are added, not changed")));
    // Equal records: no doc test changes, so each doc test form is false.
    let (_same_dir, same) = tree(block);
    let equal = TreeForm {
        kind: Kind::DocTest(What::Added),
        trees: [&new, &same],
        place: "shop::fee",
        code: &[],
    }
    .check();
    assert!(matches!(equal, Err(Miss::False(cause)) if cause.contains("has the same doc tests")));
    // With no record of a tree, the form waits with the cause: it is never false.
    new.doc_tests.set(Some(std::sync::Arc::new(semilla_core::doctests::DocTestState::Waits)));
    for what in [What::Added, What::Changed, What::Removed] {
        assert!(
            matches!(form(what), Err(Miss::Waits(cause)) if cause.contains("wait for the doc test record of rustdoc")),
            "{what:?}"
        );
    }
}
