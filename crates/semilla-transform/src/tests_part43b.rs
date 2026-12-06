//! The tests of the site rules: each node that fits a pattern is a site, a hole that occurs
//! two times, a macro input inside a macro input, and the rest of a struct pattern.

use crate::tests_part43::Pair;

/// A hole that occurs two times in the pattern binds its first code; the second code has the
/// same text. Each site changes: the outer site takes the changed text of its hole, so
/// `g(g(a, a), g(a, a))` becomes `h(h(a))`.
#[test]
fn a_hole_that_occurs_two_times_holds_a_site_in_each_code() {
    let pair = Pair::of(&Pair::body("g(g(a, a), g(a, a))"), &Pair::body("h(h(a))"));
    let (accepted, report) = pair.check("rewrite { g($x, $x) } => { h($x) }\n");
    assert!(accepted, "{report}");
    assert!(report.contains("rewrite: true at \"src/lib.rs\" lines 2, 2, 2"), "{report}");
    assert!(report.contains("its NEW text does not take"), "{report}");
}

/// The control: a hole that NEW uses two times gets the changed text of its code in each use.
#[test]
fn a_hole_that_new_uses_two_times_gets_the_changed_text_in_each_use() {
    let pair = Pair::of(&Pair::body("f(f(1))"), &Pair::body("g(g(1, 1), g(1, 1))"));
    let (accepted, report) = pair.check("rewrite { f($a) } => { g($a, $a) }\n");
    assert!(accepted, "{report}");
}

/// The control: when NEW drops a hole that holds a site, the code of that site is not in the
/// result, so its edit has no place; the result is the edit of the outer site, and a note
/// names the inner site. The hole `$b` that NEW drops holds code that goes: a hole over a
/// change.
#[test]
fn a_site_in_a_hole_that_new_drops_has_a_note() {
    let pair = Pair::of(&Pair::body("f(1, f(2, 3))"), &Pair::body("1"));
    let (accepted, report) = pair.check("rewrite { f($a, $b) } => { $a }\n");
    assert!(
        accepted != crate::tests::Case::switch("HOLE") && (accepted || report.contains("HOLE: a hole of the statement holds code that changes: old")),
        "{report}"
    );
    assert!(
        report.contains("a site at \"src/lib.rs\" line 2 lies in a part of an outer site of this statement that its NEW text does not take"),
        "{report}"
    );
}

/// Each node that fits the pattern is a site, also when two sites start at one token:
/// `x + y + z` is `(x + y) + z`, and both nodes fit `$a + $b`.
#[test]
fn two_sites_that_start_at_one_token_both_change() {
    let pair = Pair::of(&Pair::body("x + y + z"), &Pair::body("add(add(x, y), z)"));
    let (accepted, report) = pair.check("rewrite { $a + $b } => { add($a, $b) }\n");
    assert!(accepted, "{report}");
    let in_macro = |expr: &str| format!("fn a() {{\n    assert!({expr} > 0);\n}}\n");
    let pair = Pair::of(&in_macro("x + y + z"), &in_macro("add(add(x, y), z)"));
    let (accepted, report) = pair.check("rewrite { $a + $b } => { add($a, $b) }\n");
    assert!(accepted, "{report}");
}

/// The controls: a node whose inner node does not fit is one site, and a statement for one
/// site that fits two nodes from one token fits two sites.
#[test]
fn a_node_with_no_inner_fit_is_one_site() {
    let pair = Pair::of(&Pair::body("x + y * z"), &Pair::body("add(x, y * z)"));
    let (accepted, report) = pair.check("rewrite { $a + $b } => { add($a, $b) }\n");
    assert!(accepted, "{report}");
    assert!(report.contains("rewrite: true at \"src/lib.rs\" line 2\n"), "{report}");
    let pair = Pair::of(&Pair::body("x + y + z"), &Pair::body("add(x + y, z)"));
    let (accepted, report) = pair.check("replace { $a + $b } => { add($a, $b) }\n");
    assert!(!accepted && report.contains("fits 2 sites"), "{report}");
}

/// The input of a macro call inside the input of a macro call is a macro input too: `f($a)`
/// changes `f(&x)` in `assert!(vec![f(&x)].len() == 1)`.
#[test]
fn a_site_in_a_nested_macro_input_changes() {
    let input = |call: &str| format!("fn a() {{\n    assert!(vec![{call}].len() == 1);\n}}\n");
    let pair = Pair::of(&input("f(&x)"), &input("h(&x)"));
    let (accepted, report) = pair.check("rewrite { f($a) } => { h($a) }\n");
    assert!(accepted, "{report}");
}

/// The control: a hole in a nested macro input binds one node, so `f($a)` fits no `f(1, 2)`.
#[test]
fn a_hole_in_a_nested_macro_input_binds_one_node() {
    let input = |call: &str| format!("fn a() {{\n    assert!(vec![f(1, 2), {call}].len() == 2);\n}}\n");
    let pair = Pair::of(&input("f(&x)"), &input("h(&x)"));
    let (accepted, report) = pair.check("rewrite { f($a) } => { h($a) }\n");
    assert!(accepted, "{report}");
    assert!(report.contains("rewrite: true at \"src/lib.rs\" line 2\n"), "{report}");
}

/// The rest `..` of a struct pattern takes no `,` after it: a `replace` of the last field by
/// `..` takes the `,` after the field away, as the base of a struct expression does.
#[test]
fn a_field_that_becomes_the_rest_of_a_struct_pattern_takes_its_comma_away() {
    let old = "fn a(t: T) {\n    let T { a, b, } = t;\n}\n";
    let new = old.replace("a, b, }", "a, .. }");
    let pair = Pair::of(old, &new);
    let intent = "replace { b } => { .. }\n";
    let (accepted, report) = pair.check(intent);
    assert!(accepted, "{report}");
    let result = pair.result(intent);
    assert!(Pair::tight(&result).contains("T{a,..}"), "{result}");
}

/// The control: a field of a struct pattern that stays a field keeps its `,`.
#[test]
fn a_field_of_a_struct_pattern_that_stays_a_field_keeps_its_comma() {
    let old = "fn a(t: T) {\n    let T { a, b, } = t;\n}\n";
    let pair = Pair::of(old, &old.replace("a, b, }", "a, c, }"));
    let intent = "replace { b } => { c }\n";
    let (accepted, report) = pair.check(intent);
    assert!(accepted, "{report}");
    assert!(Pair::tight(&pair.result(intent)).contains("T{a,c,}"), "{}", pair.result(intent));
}

/// A site in an element of a macro input that parses is a node of that parse, as outside a
/// macro input: a path of a pattern fits only a whole path there too, and the message names
/// the longer path.
#[test]
fn a_short_path_fits_no_longer_path_in_a_macro_input() {
    let old = "fn a() {\n    assert!(f::F::split(b));\n}\n";
    let pair = Pair::of(old, &old.replace("split", "divide"));
    let (accepted, report) = pair.check("rewrite { F::split(b) } => { F::divide(b) }\n");
    assert!(
        !accepted && report.contains("longer path at `f::F::split(b)`") && !report.contains("leaves out"),
        "{report}"
    );
    let (accepted, report) = pair.check("rewrite { $p::split(b) } => { $p::divide(b) }\n");
    assert!(accepted, "{report}");
}

/// A statement before the statement that prints its line (`View::see_later`): the comment line
/// above a statement that a later `replace` writes into a statement of a different kind is in
/// the unit of the `replace`, so the line prints under the `replace`, and the `comment` gets a
/// `see` line to it, and prints the line that it changes with its sign.
#[test]
fn a_statement_before_the_statement_that_prints_its_line_says_where_it_prints() {
    let old = "fn a() {\n    // one\n    f(1);\n}\n";
    let new = "fn a() {\n    // two\n    let y = g(2);\n}\n";
    let lib = crate::tests_view37::Lib::of(old, new);
    let intent = "comment \"one\" => \"// two\"\nreplace { f(1); } => { let y = g(2); }\n";
    let view = lib.view(intent, crate::viewfold::ViewFold::Removed);
    assert!(
        view.contains("[1] comment \"one\" => \"// two\"\n    see [2]: src/lib.rs:2, old src/lib.rs:2\n"),
        "{view}"
    );
    assert!(
        view.contains("    see [2]: src/lib.rs:2, old src/lib.rs:2\n    -    2  // one\n    +    2  // two\n[2]"),
        "{view}"
    );
    assert!(
        view.contains("    -    3  f(1);\n         2  // two\n    +    3  let y = g(2);\n"),
        "{view}"
    );
}

/// Semilla does not know the grammar of a macro: a site in a macro input is a site, the answer
/// names the sites in macro inputs apart, and `except in` a local scope leaves one out. Here
/// the quoted tokens of `quote!` stay, and `f(1)` of `format!` changes.
#[test]
fn a_site_in_a_macro_input_has_a_note_and_except_in_a_local_scope_leaves_it_out() {
    let old = "fn a() {\n    let s = format!(\"{}\", f(1));\n    let t = quote! { f(x) };\n}\n";
    let pair = Pair::of(old, &old.replace("f(1)", "h(1)"));
    let (accepted, report) = pair.check("rewrite { f($a) } => { h($a) }\n");
    assert!(
        !accepted && report.contains("2 sites in the input of a macro call: \"src/lib.rs\" line 2, \"src/lib.rs\" line 3"),
        "{report}"
    );
    let (accepted, report) = pair.check("rewrite { f($a) } => { h($a) } except in let t\n");
    assert!(
        accepted && report.contains("1 sites in the input of a macro call: \"src/lib.rs\" line 2;"),
        "{report}"
    );
}

/// The control: a site outside a macro input has no such note.
#[test]
fn a_site_outside_a_macro_input_has_no_macro_note() {
    let pair = Pair::of(&Pair::body("f(1)"), &Pair::body("h(1)"));
    let (accepted, report) = pair.check("rewrite { f($a) } => { h($a) }\n");
    assert!(accepted && !report.contains("input of a macro call"), "{report}");
}

/// A named run is a named hole: `f($..a)` changes both calls of `f(f(1), 2)`.
#[test]
fn a_site_in_a_named_run_of_a_different_site_changes() {
    let pair = Pair::of(&Pair::body("f(f(1), 2)"), &Pair::body("h(h(1), 2)"));
    let (accepted, report) = pair.check("rewrite { f($..a) } => { h($..a) }\n");
    assert!(accepted, "{report}");
}

/// A hole in a macro input binds a node of the parse of the element also at a `(` that starts
/// a token tree: `$x == c` fits `(a) + b == c` with `$x` = `(a) + b`, not `b == c`.
#[test]
fn a_hole_in_a_macro_input_binds_a_node_that_starts_with_a_token_tree() {
    let input = |op: &str| format!("fn a() {{\n    assert!((a) + b {op} c);\n}}\n");
    let pair = Pair::of(&input("=="), &input("!="));
    let (accepted, report) = pair.check("rewrite { $x == c } => { $x != c }\n");
    assert!(accepted, "{report}");
    let (accepted, report) = pair.check("rewrite { b == c } => { b != c }\n");
    assert!(!accepted && report.contains("fits no site"), "{report}");
}

/// The control of a hole that NEW uses two times: an insertion of a different statement at
/// the edge of the hole is a place next to the hole, not a change of its code, so it renders
/// only at the first use (`add … before` the statement whose first token starts the hole).
#[test]
fn an_insertion_at_the_edge_of_a_hole_that_new_uses_two_times_renders_once() {
    let old = "fn a() -> u8 {\n    s.f(1)\n}\n";
    let new = "fn a() -> u8 {\n    let k = 2;\n    s.g(s, 1)\n}\n";
    let pair = Pair::of(old, new);
    let (accepted, report) = pair.check("add { let k = 2; } before { s.f(1) }\nrewrite { $s.f($a) } => { $s.g($s, $a) }\n");
    assert!(accepted, "{report}");
}

/// The control of the node rule in a macro input: a run of elements of the input (here the
/// alternatives of `A | B`) is a site too, as in a list.
#[test]
fn a_run_of_alternatives_in_a_macro_input_is_a_site() {
    let input = |alts: &str| format!("fn a(x: &str) -> bool {{\n    matches!(x, \"a\" | \"b\"{alts})\n}}\n");
    let pair = Pair::of(&input(""), &input(" | \"c\" | \"d\""));
    let (accepted, report) = pair.check("add { | \"c\" | \"d\" } after { \"b\" }\n");
    assert!(accepted, "{report}");
}
