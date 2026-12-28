//! Conditions keep the complete mapping and the source of each local hole.

use crate::tests::Case;

#[test]
fn a_finite_set_selects_each_old_site() {
    Case {
        old: "fn f() { a.go(1); b.go(1); c.go(1); }",
        new: "fn f() { a.go(2); b.go(2); c.go(1); }",
        intent: "rewrite { $x.go(1) } => { $x.go(2) } where $x in { a, b }",
    }
    .equal();
}

#[test]
fn conditions_compose_and_compare_whole_token_sequences() {
    Case {
        old: "fn f() { a.go(1); b.go(1); other.a.go(1); }",
        new: "fn f() { a.go(2); b.go(1); other.a.go(1); }",
        intent: "replace { $x.go(1) } => { $x.go(2) } where $x != { b } and $x == { a }",
    }
    .equal();
}

#[test]
fn a_negative_set_keeps_excluded_sites() {
    Case {
        old: "fn f() { a.go(1); b.go(1); c.go(1); }",
        new: "fn f() { a.go(1); b.go(2); c.go(1); }",
        intent: "rewrite { $x.go(1) } => { $x.go(2) } where $x not in { a, c }",
    }
    .equal();
}

#[test]
fn a_run_condition_does_not_cache_failure_for_a_different_start() {
    Case {
        old: "fn f() { a(1, 2); a(2); }",
        new: "fn f() { a(1, 2); b(2); }",
        intent: "rewrite { a($..args) } => { b($..args) } where $args == { 2 }",
    }
    .equal();
}

#[test]
fn an_unexplained_change_outside_the_selected_set_fails() {
    Case {
        old: "fn f() { a.go(1); b.go(1); }",
        new: "fn f() { a.go(2); b.go(2); }",
        intent: "rewrite { $x.go(1) } => { $x.go(2) } where $x == { a }",
    }
    .not_equal("DIFFERS");
}

#[test]
fn a_condition_does_not_allow_a_hole_to_hide_a_change() {
    Case {
        old: "fn f() { a.go(); }",
        new: "fn f() { b.go(); }",
        intent: "rewrite { $x.go() } => { b.go() } where $x == { a }",
    }
    .refused("HOLE:");
}

#[test]
fn a_condition_cannot_name_an_absent_hole() {
    Case {
        old: "fn f() { a(1); }",
        new: "fn f() { a(2); }",
        intent: "replace { a(1) } => { a(2) } where $typo == { a }",
    }
    .not_equal("no such hole");
}

#[test]
fn bad_conditions_are_errors_and_later_statements_still_parse() {
    for condition in [
        "where $x in {}",
        "where $x in { , a }",
        "where $x in { a,, b }",
        "where $x == { $y }",
        "where $x = { a }",
        "where x == { a }",
    ] {
        let text = format!("rewrite {{ $x.go(1) }} => {{ $x.go(2) }} {condition}\nreplace {{ b(1) }} => {{ b(2) }}");
        let entries = crate::intent::Parser::parse(&text, semilla_syntax::lang::Lang::Rust);
        assert!(!crate::intent::Entry::errors(&entries).is_empty(), "{text}");
        let mut statements = Vec::new();
        crate::intent::Entry::stmts(&entries, &mut statements);
        assert_eq!(statements.len(), 1, "{text}: {entries:?}");
    }
}

#[test]
fn a_binding_shares_tokens_but_keeps_each_local_origin() {
    Case {
        old: "fn f() { let chosen = key; a(key, 1); b(key, 3); a(other, 1); }",
        new: "fn f() { let chosen = key; a(key, 2); b(key, 4); a(other, 1); }",
        intent: "bind { let chosen = $key; } { rewrite { a($key, 1) } => { a($key, 2) } rewrite { b($key, 3) } => { b($key, 4) } }",
    }
    .equal();
}

#[test]
fn a_binding_can_have_a_condition_and_does_not_leak() {
    Case {
        old: "fn f() { a(1); b(1); c(1); }",
        new: "fn f() { a(2); b(3); c(3); }",
        intent: "bind { $name(1) } where $name == { a } { rewrite { $name(1) } => { $name(2) } } rewrite { $name(1) } => { $name(3) } where $name not in { a }",
    }.equal();
}

#[test]
fn an_ambiguous_binding_fails_even_when_values_are_equal() {
    Case {
        old: "fn f() { a(1); a(1); }",
        new: "fn f() { a(2); a(2); }",
        intent: "bind { $name(1) } { rewrite { $name(1) } => { $name(2) } }",
    }
    .not_equal("exactly one old-tree site");
}

#[test]
fn a_binding_with_no_site_fails() {
    Case {
        old: "fn f() { a(1); }",
        new: "fn f() { a(2); }",
        intent: "bind { missing($name) } { rewrite { a(1) } => { a(2) } }",
    }
    .not_equal("bind at intent line");
}

#[test]
fn a_binding_reads_an_unchanged_file() {
    crate::tests_map::Tree {
        old: &[
            ("src/key.rs", "const CHOSEN: Key = key;"),
            ("src/lib.rs", "fn f() { a(key, 1); a(other, 1); }"),
        ],
        new: &[
            ("src/key.rs", "const CHOSEN: Key = key;"),
            ("src/lib.rs", "fn f() { a(key, 2); a(other, 1); }"),
        ],
        intent: "bind { const CHOSEN: Key = $key; } { rewrite { a($key, 1) } => { a($key, 2) } }",
    }
    .equal();
}

#[test]
fn a_binding_does_not_hide_an_unchanged_file_with_an_unmodified_site() {
    crate::tests_map::Tree {
        old: &[
            ("src/key.rs", "const CHOSEN: Key = key;"),
            ("src/lib.rs", "fn f() { a(key, 1); }"),
            ("src/other.rs", "fn g() { a(key, 1); }"),
        ],
        new: &[
            ("src/key.rs", "const CHOSEN: Key = key;"),
            ("src/lib.rs", "fn f() { a(key, 2); }"),
            ("src/other.rs", "fn g() { a(key, 1); }"),
        ],
        intent: "bind { const CHOSEN: Key = $key; } { rewrite { a($key, 1) } => { a($key, 2) } }",
    }
    .not_equal("DIFFERS");
}

#[test]
fn nested_bindings_cannot_shadow_outer_holes() {
    Case {
        old: "fn f() { a(1); }",
        new: "fn f() { a(2); }",
        intent: "bind { $name(1) } { bind { $name(1) } { rewrite { $name(1) } => { $name(2) } } }",
    }
    .not_equal("already shared");
}

#[test]
fn constrained_matches_keep_overlapping_nested_sites() {
    Case {
        old: "fn f() { a(a(1)); b(1); }",
        new: "fn f() { a(a(1, 2), 2); b(1); }",
        intent: "rewrite { $name($arg) } => { $name($arg, 2) } where $name == { a }",
    }
    .equal();
}

#[test]
fn a_deferred_file_keeps_its_shared_bindings() {
    crate::tests_map::Tree {
        old: &[("src/a.rs", "fn keep() {}\nfn f() { a(1); b(1); }\n")],
        new: &[("src/a.rs", "fn keep() {}\n"), ("src/b.rs", "fn f() { a(2); b(1); }\n")],
        intent: "add file \"src/b.rs\"\nmove { fn f … } to file \"src/b.rs\"\nbind { $name(1) } where $name == { a } { file \"src/b.rs\" { rewrite { $name(1) } => { $name(2) } } }",
    }.equal();
}

#[test]
fn binding_text_inside_a_literal_is_not_a_reference() {
    Case {
        old: "fn f() { let chosen = key; a(key, \"$key\", 1); }",
        new: "fn f() { let chosen = key; a(key, \"$key\", 2); }",
        intent: "bind { let chosen = $key; } { replace { a($key, \"$key\", 1) } => { a($key, \"$key\", 2) } }",
    }
    .equal();
}

#[test]
fn multiple_conditions_can_select_no_site() {
    Case {
        old: "fn f() { a(1); }",
        new: "fn f() { a(2); }",
        intent: "rewrite { $name(1) } => { $name(2) } where $name == { a } and $name != { a }",
    }
    .not_equal("no site satisfies the hole conditions");
}

#[test]
fn a_binding_header_cannot_start_an_output_line() {
    let entries = crate::intent::Parser::parse(
        "bind {\n let chosen = $key;\n} { replace { a($key) } => { b($key) } }",
        semilla_syntax::lang::Lang::Rust,
    );
    let [crate::intent::Entry::Bind { head, .. }] = entries.as_slice() else {
        panic!("a binding expected: {entries:?}");
    };
    assert!(head.contains("\\n"), "{head}");
    assert!(!head.contains('\n'), "{head}");
}

#[test]
fn peer_conditions_compare_the_tokens_of_each_site_in_either_order() {
    Case {
        old: "fn f() { old(a.x, a.x); old(a.x, b.x); }",
        new: "fn f() { same(a.x, a.x); other(a.x, b.x); }",
        intent: "rewrite { old($a, $b) } => { same($a, $b) } where $b == $a\nrewrite { old($a, $b) } => { other($a, $b) } where $b != $a",
    }
    .equal();
}
