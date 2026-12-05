//! The tests of the chain of parent items: a node whose image has a different chain of parent
//! items moves, also with equal tokens; a node that keeps its chain is kept.

use crate::tests_map::Tree;
use crate::tests_mapping::Trees;

/// One file in each tree, with an intent file: the pairs text.
fn pairs(old: &'static str, new: &'static str, intent: &'static str) -> String {
    let tree = Tree {
        old: Box::leak(vec![("src/lib.rs", old)].into_boxed_slice()),
        new: Box::leak(vec![("src/lib.rs", new)].into_boxed_slice()),
        intent,
    };
    tree.equal();
    tree.pairs()
}

const FLAT: &str = "pub struct Tool {\n    pub n: u32,\n}\n\nimpl Tool {\n    pub fn a(&self) -> u32 {\n        self.n\n    }\n\n    pub fn b(&self) -> u32 {\n        self.n + 1\n    }\n}\n";
const NESTED: &str = "pub struct Tool {\n    pub n: u32,\n}\n\nmod ops {\n    impl super::Tool {\n        pub fn a(&self) -> u32 {\n            self.n\n        }\n\n        pub fn b(&self) -> u32 {\n            self.n + 1\n        }\n    }\n}\n";
const WRAP: &str = "wrap { impl Tool … } => { mod ops { … } }\nin impl { Tool } { replace { Tool } => { super::Tool } }";

#[test]
fn a_method_that_a_wrap_takes_into_a_new_module_moves_by_the_wrap() {
    let text = pairs(FLAT, NESTED, WRAP);
    assert!(
        text.contains("moved src/lib.rs:6-8 impl Tool > fn a -> src/lib.rs:7-9 mod ops > impl super::Tool > fn a by 1\n"),
        "{text}"
    );
    assert!(
        text.contains("moved src/lib.rs:10-12 impl Tool > fn b -> src/lib.rs:11-13 mod ops > impl super::Tool > fn b by 1\n"),
        "{text}"
    );
    assert!(!text.contains("kept x2"), "{text}");
    // The view counts their lines as moved, in a note inside the moved impl.
    let trees = Trees::of(FLAT, NESTED);
    let verdict = trees.mapping(WRAP).check();
    let view = verdict.review().unwrap_or_default();
    assert!(view.contains("… kept inside: 2 moved with it (fn a, fn b), 6 lines …"), "{view}");
    assert!(view.contains("(new 2, moved 6)") && view.contains("(changed -1 +1)"), "{view}");
    let lines = verdict.view_lines().map_or_else(String::new, |lines| lines.text());
    assert!(lines.contains("view lines: complete"), "{lines}");
}

#[test]
fn a_method_whose_impl_moves_into_a_module_that_stays_moves_by_the_move() {
    let old = "pub struct Tool;\n\nmod ops {\n    pub fn z() {}\n}\n\nimpl Tool {\n    pub fn a(&self) -> u32 {\n        1\n    }\n\n    pub fn b(&self) -> u32 {\n        2\n    }\n}\n";
    let new = "pub struct Tool;\n\nmod ops {\n    pub fn z() {}\n\n    impl super::Tool {\n        pub fn a(&self) -> u32 {\n            1\n        }\n\n        pub fn b(&self) -> u32 {\n            3\n        }\n    }\n}\n";
    let text = pairs(
        old,
        new,
        "move { impl Tool … } to mod ops { replace { Tool } => { super::Tool } replace { 2 } => { 3 } }",
    );
    assert!(
        text.contains("kept src/lib.rs:4 mod ops > fn z -> src/lib.rs:4 mod ops > fn z\n"),
        "{text}"
    );
    assert!(
        text.contains("moved src/lib.rs:8-10 impl Tool > fn a -> src/lib.rs:7-9 mod ops > impl super::Tool > fn a by 1\n"),
        "{text}"
    );
    // With one inner edit: the method is moved and changed, and its parameter moves with it.
    assert!(
        text.contains("moved and changed src/lib.rs:12-14 impl Tool > fn b -> src/lib.rs:11-13 mod ops > impl super::Tool > fn b by 1,3\n"),
        "{text}"
    );
    assert!(
        text.contains(
            "moved src/lib.rs:12 impl Tool > fn b > param `&self` -> src/lib.rs:11 mod ops > impl super::Tool > fn b > param `&self` by 1\n"
        ),
        "{text}"
    );
}

#[test]
fn a_function_out_of_a_removed_module_moves_by_the_rewrite() {
    let old = "mod m {\n    pub fn a() -> u8 {\n        1\n    }\n\n    pub fn b() -> u8 {\n        2\n    }\n}\n";
    let new = "pub fn a() -> u8 {\n    1\n}\n\npub fn b() -> u8 {\n    3\n}\n";
    let text = pairs(old, new, "rewrite { mod m { $..b } } => { $..b }\nreplace { 2 } => { 3 }");
    assert!(text.contains("moved src/lib.rs:2-4 mod m > fn a -> src/lib.rs:1-3 fn a by 1\n"), "{text}");
    assert!(
        text.contains("moved and changed src/lib.rs:6-8 mod m > fn b -> src/lib.rs:5-7 fn b by 1,2\n"),
        "{text}"
    );
}

#[test]
fn code_that_a_wrap_takes_into_a_new_block_of_one_function_keeps_its_inner_nodes() {
    let old = "fn f(out: &mut Vec<u8>, dir: u8) {\n    for x in 0..dir {\n        out.push(x);\n        out.push(1);\n    }\n}\n";
    let new = "fn f(out: &mut Vec<u8>, dir: u8) {\n    if dir > 1 {\n        for x in 0..dir {\n            out.push(x);\n            out.push(2);\n        }\n    }\n}\n";
    let text = pairs(
        old,
        new,
        "wrap { for x in 0..dir { … } } => { if dir > 1 { … } }\nreplace { out.push(1); } => { out.push(2); }",
    );
    // The loop is at a different depth: moved by the wrap. Its statements keep the chain of
    // parent items (the function `f`): kept.
    assert!(text.contains("moved and changed src/lib.rs:2-5 fn f > expr `for x in 0.. …`"), "{text}");
    assert!(
        text.contains("    kept src/lib.rs:3 fn f > expr `for x in 0.. …` > stmt `out.push(x) …`"),
        "{text}"
    );
    assert!(
        text.contains("changed src/lib.rs:4 fn f > expr `for x in 0.. …` > stmt `out.push(1) …`"),
        "{text}"
    );
    assert!(!text.contains("moved and changed src/lib.rs:4"), "{text}");
}

/// The last line of the property of the view lines of an accepted file.
pub(crate) fn view_lines(old: &str, new: &str, text: &str) -> String {
    let trees = Trees::of(old, new);
    let verdict = trees.mapping(text).check();
    assert!(verdict.accepted(), "{}", verdict.report());
    verdict.view_lines().map_or_else(String::new, |lines| lines.text())
}

#[test]
fn a_line_of_a_removed_node_is_never_one_line_with_a_line_of_an_added_node() {
    let old = "mod m {}\n\nfn f(x: Option<u8>) -> u8 {\n    let a = 1;\n    let b = match x {\n        Some(e) => e,\n        None => 0,\n    };\n    a + b\n}\n";
    let new = "mod m {\n    fn f(x: Option<u8>) -> u8 {\n        let a = 1;\n        let Some(b) = x else {\n            return 0;\n        };\n        a + b\n    }\n}\n";
    let text = "move fn f to mod m\nin fn f { remove { let b = match x { … }; } add { let Some(b) = x else { … }; } }";
    let lines = view_lines(old, new, text);
    assert!(lines.contains("view lines: complete (4 old, 3 new)"), "{lines}");
}

#[test]
fn a_statement_whose_tokens_move_with_its_function_pairs_with_its_new_statement() {
    let old = "struct A;\nstruct B;\n\nimpl A {\n    fn keep(&self) {}\n}\n\nimpl B {\n    fn go(&self, i: u8) -> u8 {\n        erase(self.x, i);\n        let t = self\n            .ix\n            .put(i, 2);\n        t\n    }\n}\n";
    let new = "struct A;\nstruct B;\n\nimpl A {\n    fn keep(&self) {}\n\n    fn go(&self, i: u8) -> u8 {\n        erase(&mut self.x, i);\n        self.ix\n            .put(i, 2)\n    }\n}\n\nimpl B {\n}\n";
    let text = "move fn go to impl { A } { replace { let t = $x; t } => { $x } }\nrewrite { erase(self.x, $..r) } => { erase(&mut self.x, $..r) }";
    let text = pairs(old, new, Box::leak(text.to_string().into_boxed_str()));
    assert!(text.contains("moved and changed src/lib.rs:10 impl B > fn go > stmt `erase(self.x, …` -> src/lib.rs:8 impl A > fn go > stmt `erase(&mut self. …` by 1,3\n"), "{text}");
    assert!(!text.contains("removed src/lib.rs:10"), "{text}");
    let lines = view_lines(
        old,
        new,
        "move fn go to impl { A } { replace { let t = $x; t } => { $x } }\nrewrite { erase(self.x, $..r) } => { erase(&mut self.x, $..r) }",
    );
    assert!(lines.contains("view lines: complete"), "{lines}");
}

const ANCHOR_OLD: &str = "fn f(dir: u8) -> Vec<u8> {\n    let mut out = Vec::new();\n    out.push(dir);\n    out\n}\n";

#[test]
fn an_anchor_that_a_wrap_takes_names_the_place_outside_the_new_block() {
    let before = "fn f(dir: u8) -> Vec<u8> {\n    let mut out = Vec::new();\n    let d = dir + 1;\n    if d > 1 {\n        out.push(dir);\n    }\n    out\n}\n";
    let case = |new, intent| crate::tests::Case {
        old: ANCHOR_OLD,
        new,
        intent,
    };
    case(
        before,
        "add { let d = dir + 1; } before { out.push(dir); }\nwrap { out.push(dir); } => { if d > 1 { … } }",
    )
    .equal();
    case(
        before,
        "add { let d = dir + 1; } after { let mut out = Vec::new(); }\nwrap { out.push(dir); } => { if d > 1 { … } }",
    )
    .equal();
    let after = "fn f(dir: u8) -> Vec<u8> {\n    let mut out = Vec::new();\n    if dir > 1 {\n        out.push(dir);\n    }\n    let d = dir + 1;\n    out\n}\n";
    case(
        after,
        "add { let d = dir + 1; } after { out.push(dir); }\nwrap { out.push(dir); } => { if dir > 1 { … } }",
    )
    .equal();
    // Negative: the new tree has the node inside the new block; the anchor names the place
    // outside it. The NEW text of the wrap says it.
    let inside = "fn f(dir: u8) -> Vec<u8> {\n    let mut out = Vec::new();\n    if dir > 1 {\n        out.push(dir);\n        let d = dir + 1;\n    }\n    out\n}\n";
    case(
        inside,
        "add { let d = dir + 1; } after { out.push(dir); }\nwrap { out.push(dir); } => { if dir > 1 { … } }",
    )
    .not_equal("at a wrong place");
    case(inside, "wrap { out.push(dir); } => { if dir > 1 { … let d = dir + 1; } }").equal();
}
