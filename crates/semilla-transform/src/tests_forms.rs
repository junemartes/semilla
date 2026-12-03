//! The tests of the forms of part 3: a move between files, a copy, a name made from a hole,
//! a text edit in a comment, the parts of an item head, `except`, and files that are not Rust.

use crate::tests::Case;
use crate::tests_map::Tree;

const A_OLD: &str = "/// A gauge.\npub struct Gauge<T> {\n    pub level: T,\n}\n\nimpl<T: Copy> Gauge<T> {\n    pub fn get(&self) -> T {\n        self.level\n    }\n\n    pub fn max(&self) -> T {\n        self.level\n    }\n}\n\npub fn keep() {}\n";
const B_NEW: &str =
    "/// A gauge.\npub struct Gauge {\n    pub level: u32,\n}\n\nimpl Gauge {\n    pub fn get(&self) -> u32 {\n        self.level\n    }\n}\n";
const MOVES: &str = "file \"src/a.rs\" {
    move { pub struct Gauge<T> … } to file \"src/b.rs\" at start {
        rewrite { Gauge<T> } => { Gauge }
        replace { pub level: T } => { pub level: u32 }
    }
    move { impl<T: Copy> Gauge<T> … } to file \"src/b.rs\" at end {
        replace { impl<T: Copy> Gauge<T> } => { impl Gauge }
        rewrite { -> T } => { -> u32 }
        remove fn max
    }
}";

#[test]
fn a_move_to_a_different_file_takes_its_inner_statements() {
    let intent = Box::leak(MOVES.replace("at start", "after { pub fn other() {} }").into_boxed_str());
    let new_b = Box::leak(format!("pub fn other() {{}}\n\n{B_NEW}").into_boxed_str());
    let (text, equal) = Tree {
        old: &[("src/a.rs", A_OLD), ("src/b.rs", "pub fn other() {}\n")],
        new: Box::leak(vec![("src/a.rs", "pub fn keep() {}\n"), ("src/b.rs", &*new_b)].into_boxed_slice()),
        intent,
    }
    .check();
    assert!(equal, "{text}");
}

#[test]
fn a_move_into_a_new_file_from_a_removed_file() {
    let intent = Box::leak(format!("remove file \"src/a.rs\"\n{MOVES}").into_boxed_str());
    let (text, equal) = Tree {
        old: &[("src/a.rs", A_OLD), ("src/lib.rs", "mod a;\n")],
        new: &[("src/b.rs", B_NEW), ("src/lib.rs", "mod a;\n")],
        intent,
    }
    .check();
    assert!(equal, "{text}");
}

#[test]
fn the_inner_statements_of_a_false_move_report_and_do_not_apply() {
    let intent = Box::leak(MOVES.replace("at start", "after { fn none() {} }").into_boxed_str());
    let (text, equal) = Tree {
        old: &[("src/a.rs", A_OLD), ("src/b.rs", "")],
        new: &[("src/a.rs", "pub fn keep() {}\n"), ("src/b.rs", B_NEW)],
        intent,
    }
    .check();
    assert!(!equal, "{text}");
    assert!(
        text.contains("statement 2 (intent line 3) rewrite: true at \"src/a.rs\" line 2\n    note: not applied: its outer statement 1 is false"),
        "{text}"
    );
    assert!(text.contains("the result has `/// A gauge.` (result line 1)"), "{text}");
}

const MAP_OLD: &str = "impl Map {\n    /// Makes a map.\n    pub fn new(cap: usize) -> Map {\n        Map::make(cap, 0)\n    }\n}\n";
const MAP_NEW: &str = "impl Map {\n    /// Makes a map.\n    pub fn new(cap: usize) -> Map {\n        Map::make(cap, 0)\n    }\n\n    /// Makes a map with a hasher.\n    pub fn new_with_hasher(cap: usize, hasher: S) -> Map {\n        Map::make(cap, hasher)\n    }\n}\n";

#[test]
fn a_copy_is_the_old_item_with_a_new_name_and_its_inner_edits() {
    Case {
        old: MAP_OLD,
        new: MAP_NEW,
        intent: "copy fn new to new_with_hasher {\n    text \"a map.\" => \"a map with a hasher.\"\n    add { hasher: S }\n    rewrite { Map::make(cap, 0) } => { Map::make(cap, hasher) }\n}",
    }
    .equal();
    Case {
        old: MAP_OLD,
        new: MAP_NEW,
        intent: "copy fn new to new_with_hasher { add { hasher: S } }",
    }
    .not_equal("the new tree has `/// Makes a map with a hasher.`");
}

#[test]
fn an_edit_of_the_old_item_stays_out_of_its_copy() {
    let new = MAP_NEW.replacen("Map::make(cap, 0)", "Map::make(cap, 1)", 1);
    Case {
        old: MAP_OLD,
        new: Box::leak(new.into_boxed_str()),
        intent: "in fn new { replace { 0 } => { 1 } }\ncopy fn new to new_with_hasher {\n    text \"a map.\" => \"a map with a hasher.\"\n    add { hasher: S }\n    replace { 0 } => { hasher }\n}",
    }
    .equal();
}

#[test]
fn a_name_hole_makes_a_new_name() {
    Case {
        old: "fn get(x: u8) -> u8 {\n    x\n}\nfn put(x: u8) -> u8 {\n    x\n}\n",
        new: "fn get_impl(x: u8) -> u8 {\n    x\n}\nfn put_impl(x: u8) -> u8 {\n    x\n}\n",
        intent: "rewrite { fn $f:ident($..p) } => { fn ${f}_impl($..p) }",
    }
    .equal();
}

#[test]
fn a_text_edit_changes_a_part_of_a_comment_or_a_doc() {
    Case {
        old: "// The mask has 20 bits.\n// It is a u32.\nconst MASK: u32 = 0xfffff;\n/// See the 20 bits above.\nfn f() {}\n",
        new: "// The mask has 26 bits.\n// It is a u32.\nconst MASK: u32 = 0x3ffffff;\n// Note.\n/// See the 26 bits above.\nfn f() {}\n",
        intent: "text \"20 bits\" => \"26 bits\"\nreplace { 0xfffff } => { 0x3ffffff }\nadd comment \"// Note.\" before { fn f() {} }",
    }
    .equal();
}

#[test]
fn the_parts_of_an_item_head_are_nodes() {
    Case {
        old: "/// Doc.\n#[inline]\npub fn a(x: u8) -> u8 {\n    x\n}\npub fn c(x: u8) -> u8 {\n    x\n}\n",
        new: "/// Doc.\n#[inline(always)]\npub fn a(x: u8, z: bool) -> u8 {\n    x\n}\n#[must_use]\npub fn c(x: u8, z: bool) -> u8 {\n    x\n}\n",
        intent: "rewrite { #[inline] } => { #[inline(always)] }\nadd { z: bool }\nadd { #[must_use] }",
    }
    .equal();
    Case {
        old: "/// Doc.\n#[inline]\npub fn a() {}\n",
        new: "/// Doc.\npub fn a() {}\n",
        intent: "remove { #[inline] }",
    }
    .equal();
}

#[test]
fn a_rewrite_leaves_out_the_scopes_of_except() {
    Case {
        old: "fn a() { g(1); }\nfn b() { g(1); }\nfn c() { g(1); }\n",
        new: "fn a() { g(2); }\nfn b() { g(2); }\nfn c() { h(1); }\n",
        intent: "rewrite { g(1) } => { g(2) } except in fn c\nin fn c { rewrite { g(1) } => { h(1) } }",
    }
    .equal();
}

#[test]
fn a_file_that_is_not_rust_is_named_by_a_statement() {
    let old: &[(&str, &str)] = &[("Cargo.toml", "name = \"x\"\n"), ("notes.txt", "n\n"), ("src/lib.rs", "fn a() {}\n")];
    let new: &[(&str, &str)] = &[("Cargo.toml", "name = \"y\"\n"), ("added.txt", "a\n"), ("src/lib.rs", "fn a() {}\n")];
    let (text, equal) = Tree { old, new, intent: "" }.check();
    assert!(!equal, "{text}");
    assert!(text.contains("name it with `file \"Cargo.toml\" changed`"), "{text}");
    let intent = "step \"Rename the package.\" { file \"Cargo.toml\" changed }\nremove file \"notes.txt\"\nadd file \"added.txt\"";
    let (text, equal) = Tree { old, new, intent }.check();
    assert!(equal, "{text}");
    let (text, _) = Tree {
        old,
        new,
        intent: "file \"src/lib.rs\" changed",
    }
    .check();
    assert!(text.contains("\"src/lib.rs\" is a Rust file"), "{text}");
}
