//! The tests of the exact rule: hidden tokens, pasted tokens, sites outside the diff, and the
//! two variants for a whole item.

use crate::exact::{Exact, ExactStmt};
use crate::exactclass::ExactClass;
use crate::tests_view37::Lib;
use crate::viewfold::ViewFold;

const OLD: &str = "fn f() {\n    let b = g(a, 2);\n    h(b);\n}\n\nfn k() {\n    let b = g(a, 2);\n}\n";
const NEW: &str = "fn f() {\n    let b = g(a, 3);\n    h(b);\n    z();\n}\n\nfn k() {\n    let b = g(a, 2);\n}\n";

impl Lib {
    /// The exact measure of a file whose result equals the new tree. An accepted file has its
    /// view properties; a statement with a hidden change inside a hole makes the file `MIXED`.
    fn exact(&self, text: &str) -> Exact {
        match self.measured(text) {
            (true, _) => self.verdict(text, ViewFold::Removed).0.exact(),
            (false, exact) => exact,
        }
        .unwrap_or_else(|| panic!("no measure"))
    }
}

/// The measure of one statement of an accepted file, by its number.
fn stmt(exact: &Exact, id: usize) -> &ExactStmt {
    exact
        .stmts
        .iter()
        .find(|stmt| stmt.id == id)
        .unwrap_or_else(|| panic!("no statement {id}"))
}

/// A `…` of the new side that the check fills from the new tree hides the new token; the
/// same statement with the token written out hides none.
#[test]
fn a_hole_of_the_new_side_hides_a_new_token() {
    let lib = Lib::of(OLD, NEW);
    let hidden = lib.exact("in fn f { replace { let b = g(a, 2); } => { let b = …; } }\nin fn f { add { z(); } }\n");
    assert_eq!(stmt(&hidden, 1).hidden_new, vec![("src/lib.rs".to_string(), 2)]);
    let written = lib.exact("in fn f { replace { 2 } => { 3 } }\nin fn f { add { z(); } }\n");
    assert_eq!(stmt(&written, 1).hidden_new.len(), 0);
    assert_eq!(stmt(&written, 1).pasted, 0);
}

/// A token that the text writes again and that stays is pasted.
#[test]
fn a_token_written_again_is_pasted() {
    let lib = Lib::of(OLD, NEW);
    let exact = lib.exact("in fn f { replace { let b = g(a, 2); } => { let b = g(a, 3); } }\nin fn f { add { z(); } }\n");
    assert_eq!(stmt(&exact, 1).pasted, 9);
    assert!(!stmt(&exact, 1).exact(false));
    assert!(stmt(&exact, 2).exact(false));
}

/// An old pattern that also fits code that does not change has a site outside the diff. The
/// fits do not take the scope of the statement: `2` of `fn k` counts for a statement in `fn f`.
#[test]
fn a_pattern_that_fits_kept_code_has_a_site_outside_the_diff() {
    let lib = Lib::of(OLD, NEW);
    let wide = lib.exact("in fn f { replace { let b = g(a, 2); } => { let b = g(a, 3); } }\nin fn f { add { z(); } }\n");
    assert_eq!(stmt(&wide, 1).outside, (1, 0));
    let narrow = lib.exact("in fn f { replace { 2 } => { 3 } }\nin fn f { add { z(); } }\n");
    assert_eq!(stmt(&narrow, 1).outside, (1, 0));
    let other = Lib::trees(
        &[("src/lib.rs", OLD), ("src/b.rs", "fn m() { q(2); }\n")],
        &[("src/lib.rs", NEW), ("src/b.rs", "fn m() { q(2); }\n")],
    );
    let exact = other.exact("in fn f { replace { 2 } => { 3 } }\nin fn f { add { z(); } }\n");
    assert_eq!(stmt(&exact, 1).outside, (1, 1));
}

/// A new item by its name hides no token in variant N, and each of its tokens in variant L.
#[test]
fn a_whole_new_item_is_exact_only_in_variant_n() {
    let lib = Lib::of("fn a() {}\n", "fn a() {}\n\nfn b() {\n    c();\n}\n");
    let exact = lib.exact("add fn b\n");
    let one = stmt(&exact, 1);
    assert!(one.whole && one.exact(false) && !one.exact(true));
    assert_eq!(one.hidden(false), (0, 0));
    assert_eq!(one.hidden(true).0, 9);
}

/// A hole of the old side that a `remove` drops hides the removed tokens.
#[test]
fn a_hole_of_a_removed_run_hides_the_removed_tokens() {
    let lib = Lib::of("fn a() {\n    let s = t(1);\n    u();\n}\n", "fn a() {\n    u();\n}\n");
    let hidden = lib.exact("remove { let s = …; }\n");
    assert_eq!(stmt(&hidden, 1).hidden_removed.len(), 4);
    let written = lib.exact("remove { let s = t(1); }\n");
    assert!(stmt(&written, 1).exact(false));
}

/// A `rename` writes its old name and its new name: it hides no token.
#[test]
fn a_rename_hides_no_token() {
    let lib = Lib::of("fn a() {}\nfn b() { a(); }\n", "fn c() {}\nfn b() { c(); }\n");
    let exact = lib.exact("rename fn a => c\n");
    assert_eq!(stmt(&exact, 1).hidden(true), (0, 0));
}

/// One minimal pair for each class of the hidden tokens of a statement.
struct ClassCase {
    old: &'static str,
    new: &'static str,
    intent: &'static str,
    class: ExactClass,
    /// The hidden tokens by class (whole-new, whole-removed, mixed) and the words that stay.
    counts: ((usize, usize, usize), usize),
}

impl ClassCase {
    fn holds(&self) {
        let exact = Lib::of(self.old, self.new).exact(self.intent);
        let one = stmt(&exact, 1);
        assert_eq!((one.class, (one.by_class(), one.kept)), (self.class, self.counts), "{}", self.intent);
    }
}

const BODY: &str = "fn a() {\n    let s = t(1);\n    u();\n}\n";
const EMPTY: &str = "fn a() {\n    u();\n}\n";

/// A hole over code that stays and a change in it is `mixed`; a hole over whole new or whole
/// removed code is `whole-new`, `whole-removed`, or `whole-replaced`; the marks `(` `)` that
/// two different nodes share do not stay; code that a `wrap` carries stays, and it hides no
/// token.
#[test]
fn each_class_of_the_hidden_tokens_has_a_minimal_pair() {
    let cases = [
        ClassCase {
            old: OLD,
            new: NEW,
            intent: "in fn f { replace { 2 } => { 3 } }\nin fn f { add { z(); } }\n",
            class: ExactClass::Exact,
            counts: ((0, 0, 0), 0),
        },
        ClassCase {
            old: OLD,
            new: NEW,
            intent: "in fn f { replace { let b = g(a, 2); } => { let b = …; } }\nin fn f { add { z(); } }\n",
            class: ExactClass::Mixed,
            counts: ((0, 0, 1), 2),
        },
        ClassCase {
            old: EMPTY,
            new: BODY,
            intent: "add { let s = …; } before { u(); }\n",
            class: ExactClass::WholeNew,
            counts: ((4, 0, 0), 0),
        },
        ClassCase {
            old: BODY,
            new: EMPTY,
            intent: "remove { let s = …; }\n",
            class: ExactClass::WholeRemoved,
            counts: ((0, 4, 0), 0),
        },
        ClassCase {
            old: BODY,
            new: "fn a() {\n    let s = w(2);\n    u();\n}\n",
            intent: "replace { let s = …; } => { let s = …; }\n",
            class: ExactClass::WholeReplaced,
            counts: ((2, 2, 0), 0),
        },
        ClassCase {
            old: BODY,
            new: "fn a() {\n    let s = (t(1), 2);\n    u();\n}\n",
            intent: "wrap { t(1) } => { (…, 2) }\n",
            class: ExactClass::Exact,
            counts: ((0, 0, 0), 2),
        },
        ClassCase {
            old: "/// One.\nfn a() {}\n",
            new: "/// One more.\nfn a() {}\n",
            intent: "doc fn a\n",
            class: ExactClass::Doc,
            counts: ((0, 0, 0), 0),
        },
    ];
    cases.iter().for_each(ClassCase::holds);
}
