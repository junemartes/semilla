//! The tests of the place of an added node, the sites of a pattern of each kind, the head
//! tokens that a pattern leaves out, and the hole form of a coarse statement.

use crate::tests::Case;

const PLACE_OLD: &str = "fn f(src: &S) -> Vec<usize> {\n    let plain = src.a();\n    docs.chain(plain)\n        .flat_map(|(lo, hi)| {\n            src.tokens.text[lo..hi]\n                .map(move |at| lo + at)\n                .collect::<Vec<_>>()\n        })\n        .collect()\n}\n";
const PLACE_NEW: &str = "fn f(src: &S) -> Vec<usize> {\n    let plain = src.a();\n    let text = &src.tokens.text;\n    docs.chain(plain)\n        .flat_map(|(lo, hi)| {\n            let gap = g(text, lo);\n            text[lo..hi]\n                .map(move |at| (lo + at, gap.clone()))\n                .collect::<Vec<_>>()\n        })\n        .collect()\n}\n";

/// A neighbor whose code differs (here because a different `add` is false) is one element
/// in the result and in the new tree: it is no fact of the place. The `add` with no place is
/// the false one; the true `add` keeps its node.
#[test]
fn an_add_with_no_place_does_not_make_a_true_add_of_the_same_body_false() {
    let case = |intent| Case {
        old: PLACE_OLD,
        new: PLACE_NEW,
        intent,
    };
    let edits = "replace { src.tokens.text[lo..hi] } => { text[lo..hi] }\nreplace { lo + at } => { (lo + at, gap.clone()) }";
    let (text, _) = case(Box::leak(
        format!("add {{ let text = &src.tokens.text; }}\nadd {{ let gap = g(text, lo); }}\n{edits}").into_boxed_str(),
    ))
    .check();
    assert!(text.contains("statement 1 (intent line 1) add: true"), "{text}");
    assert!(
        text.contains("statement 2 (intent line 2) add: FALSE: the place of the added node is not found"),
        "{text}"
    );
    // Controls: with an anchor the file is accepted; a node at a wrong place is still false.
    case(Box::leak(
        format!("add {{ let text = &src.tokens.text; }}\nadd {{ let gap = g(text, lo); }} before {{ src.tokens.text[lo..hi] … }}\n{edits}")
            .into_boxed_str(),
    ))
    .equal();
    case(Box::leak(format!("add {{ let text = &src.tokens.text; }} before {{ let plain = src.a(); }}\nadd {{ let gap = g(text, lo); }} before {{ src.tokens.text[lo..hi] … }}\n{edits}").into_boxed_str()))
        .not_equal("FALSE");
}

const SLOT_OLD: &str = "struct S;\nstruct A;\n\nimpl S {\n    fn f(&self, a: &A) -> u32 {\n        let mut session = a.load();\n        session.x = 1;\n        let title = self.name();\n        let found = a.find(&title);\n        let total = found.len() + 1;\n        a.put(total)\n    }\n}\n";
const SLOT_NEW: &str = "struct S;\nstruct A;\n\nimpl A {\n    fn put_all(&self, name: String) -> u32 {\n        let title = name;\n        let session = self.load();\n        let found = self.find(&title);\n        let total = found.len() + 1;\n        self.put(total)\n    }\n}\n\nimpl S {\n    fn f(&self, a: &A) -> u32 {\n        let mut session = a.load();\n        session.x = 1;\n        a.put_all(self.name())\n    }\n}\n";

/// An added node inside code that a move puts into code of a different statement has its
/// place checked in the result: with no place in the new tree it is false, with its cause.
#[test]
fn an_add_inside_the_body_that_an_extract_fills_is_checked_at_its_place() {
    let case = |inner| {
        Case {
        old: SLOT_OLD,
        new: SLOT_NEW,
        intent: Box::leak(
            format!("add impl {{ A }}\nmove {{ let title = … a.put(total) }} => {{ a.put_all(self.name()) }} to fn put_all in impl {{ A }} {{\n    replace {{ self.name() }} => {{ name }}\n    rewrite {{ a. }} => {{ self. }}\n    {inner}\n}}")
                .into_boxed_str(),
        ),
    }
    };
    case("add { let session = self.load(); }").not_equal("add: FALSE: the node of new line 7 is at a wrong place");
    // Control: with an anchor, the node is at its place.
    case("add { let session = self.load(); } after { let title = self.name(); }").equal();
}

const SITES_OLD: &str = "fn a(v: &[u32]) -> bool {\n    v.iter().filter(|x| **x > 1).all(|x| *x < 9)\n}\n\nfn b(v: &[u32]) -> u32 {\n    let ok = v.iter().filter(|x| **x > 2).all(|x| *x < 7);\n    if ok { 1 } else { 2 }\n}\n";
const SITES_NEW: &str = "fn a(v: &[u32]) -> bool {\n    v.iter().filter(|x| **x > 1).all(|x| *x < 9)\n}\n\nfn b(v: &[u32]) -> u32 {\n    if h(v) { 1 } else { 2 }\n}\n\nfn h(v: &[u32]) -> bool {\n    v.iter().filter(|x| **x > 2).all(|x| *x < 7)\n}\n";

/// A fit as a list element and a fit as a node of the same syntax kind are two sites.
#[test]
fn an_extract_whose_pattern_fits_an_element_and_a_node_fits_two_sites() {
    let case = |intent| Case {
        old: SITES_OLD,
        new: SITES_NEW,
        intent,
    };
    case("in fn b { inline let ok }\nmove { v.iter().filter(…).all(…) } => { h(v) } to fn h after { fn b … }").not_equal("fits 2 sites");
    // Controls: a scope chooses the site; a use-list element and a path are two kinds of node.
    case("in fn b { inline let ok }\nin fn b { move { v.iter().filter(…).all(…) } => { h(v) } to fn h after { fn b … } }").equal();
    Case {
        old: "use m::{E, F};\n\nfn g(e: E) -> F {\n    e.f()\n}\n",
        // A group that loses all leaves but one loses its braces (`usegroup.rs`).
        new: "use m::F;\n\nfn g(e: m::E) -> F {\n    e.f()\n}\n",
        intent: "remove { E }\nreplace { e: E } => { e: m::E }",
    }
    .equal();
}

/// A pattern starts at the first token of a node after its attributes and docs: the message
/// names a visibility that the pattern leaves out.
#[test]
fn an_anchor_that_leaves_out_a_visibility_names_it() {
    let case = |intent| Case {
        old: "struct S;\n\nimpl S {\n    /// Doc.\n    pub(crate) fn snap(&self) -> u32 {\n        1\n    }\n}\n",
        new: "struct S;\n\nimpl S {\n    /// Doc.\n    pub(crate) fn snap(&self) -> u32 {\n        1\n    }\n\n    fn grow(&self) -> u32 {\n        2\n    }\n}\n",
        intent,
    };
    case("add fn grow after { fn snap … }").not_equal("the node starts with `pub(crate)`");
    case("add fn grow after { pub(crate) fn snap … }").equal();
}

/// An equal element in code that an extract carries to a new item: the finer form is the
/// statement with a hole for it, and the hint does not ask for an `add` of the new item.
#[test]
fn a_coarse_statement_in_an_extract_shows_a_hole_for_the_equal_element() {
    let case = |intent| Case {
        old: "fn a(v: &[u32]) -> u32 {\n    let k = 3;\n    v.iter().map(|pairs| pairs + k).sum()\n}\n",
        new: "fn a(v: &[u32]) -> u32 {\n    let k = 3;\n    view(v, k)\n}\n\nfn view(v: &[u32], k: u32) -> u32 {\n    v.iter().map(|pairs| pairs * k).sum()\n}\n",
        intent,
    };
    let (text, _) = case("move { v.iter().map(…).sum() } => { view(v, k) } to fn view after { fn a … } {\n    replace { |pairs| pairs + k } => { |pairs| pairs * k }\n}").check();
    assert!(text.contains("replace { |$keep1| pairs + k } => { |$keep1| pairs * k }"), "{text}");
    assert!(!text.contains("add fn view"), "{text}");
    // Control: the form that the hint shows is accepted.
    case("move { v.iter().map(…).sum() } => { view(v, k) } to fn view after { fn a … } {\n    replace { |$keep1| pairs + k } => { |$keep1| pairs * k }\n}").equal();
}
