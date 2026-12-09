//! The tests of an added node under plain comment lines of the old tree that stay and get new
//! lines.

use std::collections::BTreeMap;

use crate::files::Files;
use crate::mapping::{Mapping, Verdict};

/// Two trees with one file `src/lib.rs`.
struct Lib {
    old: Files,
    new: Files,
}

impl Lib {
    fn of(old: &str, new: &str) -> Lib {
        let files = |text: &str| Files::from_texts(BTreeMap::from([("src/lib.rs".to_string(), text.to_string())]));
        Lib {
            old: files(old),
            new: files(new),
        }
    }

    fn verdict<'a>(&'a self, text: &'a str) -> Verdict<'a> {
        Mapping {
            old: &self.old,
            new: &self.new,
            text,
        }
        .check()
    }

    /// The report of a check.
    fn report(&self, text: &str) -> String {
        self.verdict(text).report().to_string()
    }

    /// The report of a check that accepts the file, with the origin properties.
    fn equal(&self, text: &str) -> String {
        let verdict = self.verdict(text);
        assert!(verdict.report().contains("result: EQUAL"), "{}", verdict.report());
        let properties = verdict.origin_properties().expect("an accepted file has origins");
        assert!(
            properties.one_answer.is_ok() && properties.two_ways.is_ok() && properties.node_images.is_ok(),
            "{}",
            properties.line()
        );
        verdict.report().to_string()
    }
}

/// One step that holds the statements.
fn step(body: &str) -> String {
    format!("step \"s\" {{\n{body}}}\n")
}

const OLD: &str = "fn f() {\n    let a = 1;\n    // A\n    // B\n    let target = x();\n    let b = 2;\n}\n";
const NEW: &str = "fn f() {\n    let a = 1;\n    // A\n    // B\n    // C\n    let place = other::make(1, 2, 3);\n    let b = 2;\n}\n";

#[test]
fn an_add_under_a_kept_comment_writes_only_the_new_comment_lines() {
    let lib = Lib::of(OLD, NEW);
    lib.equal(&step(
        "    remove { let target = x(); } keep comment\n    add { let place = other::make(1, 2, 3); }\n",
    ));
    // The order of the statements does not count.
    lib.equal(&step(
        "    add { let place = other::make(1, 2, 3); }\n    remove { let target = x(); } keep comment\n",
    ));
    // A `text` statement can say the new line in its place: the `add` then writes no comment.
    lib.equal(&step(
        "    remove { let target = x(); } keep comment\n    add { let place = other::make(1, 2, 3); }\n    text \"B\" => \"B\\n// C\"\n",
    ));
}

#[test]
fn the_kept_comment_lines_are_kept_and_the_new_line_is_in_their_unit() {
    let lib = Lib::of(OLD, NEW);
    let text = step("    remove { let target = x(); } keep comment\n    add { let place = other::make(1, 2, 3); }\n");
    let verdict = lib.verdict(&text);
    let at = NEW.find("// A").expect("the comment is in the new text");
    let (_, origin) = verdict.token_origin("src/lib.rs", at).expect("an accepted file has origins");
    assert!(format!("{origin:?}").contains("Kept"), "{origin:?}");
    let old_at = OLD.find("// A").expect("the comment is in the old text");
    let (_, fate) = verdict.token_fate("src/lib.rs", old_at).expect("an accepted file has origins");
    assert!(format!("{fate:?}").contains("Kept"), "{fate:?}");
}

#[test]
fn a_comment_that_goes_with_its_node_is_written_by_the_add() {
    // Control: with no `keep comment`, the `remove` takes the comment, and the `add` writes
    // each of its comment lines.
    let lib = Lib::of(OLD, NEW);
    let text = step("    remove { let target = x(); }\n    add { let place = other::make(1, 2, 3); }\n");
    lib.equal(&text);
    let verdict = lib.verdict(&text);
    let (_, origin) = verdict.token_origin("src/lib.rs", NEW.find("// A").unwrap_or(0)).expect("origins");
    assert!(format!("{origin:?}").contains("Made(2)"), "{origin:?}");
}

#[test]
fn an_add_above_a_replaced_node_under_its_comment_writes_only_the_new_lines() {
    let old = "fn f() {\n    // A\n    let t = x();\n}\n";
    let new = "fn f() {\n    // A\n    // C\n    let q = 1;\n    let t = y();\n}\n";
    let lib = Lib::of(old, new);
    lib.equal(&step(
        "    replace { let t = x(); } => { let t = y(); }\n    add { let q = 1; } before { let t = x(); }\n",
    ));
    // Control: with no `add`, the new line needs a statement of its own.
    let new = "fn f() {\n    // A\n    // C\n    let t = y();\n}\n";
    let report = Lib::of(old, new).report(&step("    replace { let t = x(); } => { let t = y(); }\n"));
    assert!(report.contains("DIFFERS"), "{report}");
}

#[test]
fn a_comment_that_the_new_tree_has_above_the_next_node_too_is_two_comments() {
    // Control: the new tree has the old comment above the node that stays, so the `add`
    // writes its own copy.
    let old = "// A\nfn b() {}\n";
    let new = "// A\n// C\nfn c() {}\n// A\nfn b() {}\n";
    Lib::of(old, new).equal(&step("    add fn c\n"));
}

const ARGS_OLD: &str = "fn f() {\n    let a = base.join(&n);\n    let b = root.join(&n);\n    run(&a, &b);\n}\n";
const ARGS_NEW: &str = "fn f() {\n    let p = Place::take(&base.join(&n), &root.join(&n));\n    let (a, b) = (p.a(), p.b());\n    run(&a, &b);\n}\n";
const ARGS: &str = "    remove { let a = base.join(&n); }
    remove { let b = root.join(&n); }
    add { let p = Place::take(&$x, &$y); } {
        move { base.join(&n) } to $x
        move { root.join(&n) } to $y
    }
    add { let (a, b) = (p.a(), p.b()); }
";

#[test]
fn an_inner_move_fills_a_hole_of_the_code_that_an_add_writes() {
    let lib = Lib::of(ARGS_OLD, ARGS_NEW);
    let text = step(ARGS);
    lib.equal(&text);
    let verdict = lib.verdict(&text);
    let at = ARGS_NEW.find("root").expect("the argument is in the new text");
    let (_, origin) = verdict.token_origin("src/lib.rs", at).expect("an accepted file has origins");
    assert!(format!("{origin:?}").contains("Moved(5)"), "{origin:?}");
}

#[test]
fn the_target_line_of_a_hole_survives_removal_of_the_source_function() {
    let lib = Lib::of("fn old() { take(value()); }\nfn run() {}\n", "fn run() {\n    use_it(value());\n}\n");
    let text = step("    remove fn old\n    add { use_it($v); } { in fn old { move { value() } to $v } }\n");
    let report = lib.equal(&text);
    assert!(report.contains("move: true at \"src/lib.rs\" lines 1, 2"), "{report}");
}

#[test]
fn a_moved_function_waits_for_the_condition_it_imports_from_a_third_file() {
    crate::tests_map::Tree {
        old: &[
            ("a.rs", "fn run() { keep(); old(); }"),
            ("b.rs", "fn start() {}"),
            ("c.rs", "fn test() { let x = check(1); }"),
        ],
        new: &[
            ("a.rs", ""),
            ("b.rs", "fn start() {}\nfn run() { keep(); if check(1) { go(); } }"),
            ("c.rs", "fn test() {}"),
        ],
        intent: r#"file "a.rs" {
            move { fn run() { … } } to file "b.rs" {
                remove { old(); }
                add { if $gate { go(); } } after { keep(); } {
                    file "c.rs" { move { check(1) } to $gate }
                }
            }
        }
        file "c.rs" { remove { let x = check(1); } }"#,
    }
    .equal();
}

#[test]
fn a_move_to_a_hole_that_no_outer_add_has_is_false() {
    let lib = Lib::of(ARGS_OLD, ARGS_NEW);
    let report = lib.report(&step(&ARGS.replace("to $y", "to $z")));
    assert!(report.contains("move: FALSE: no hole `$z` in the NEW of an outer `add`"), "{report}");
    // Control: with no hole in NEW, the `add` writes the arguments, and each move is false.
    let report = lib.report(&step(&ARGS.replace("Place::take(&$x, &$y)", "Place::take(…)")));
    assert!(report.contains("move: FALSE: no hole `$x`"), "{report}");
}

#[test]
fn a_statement_moves_into_the_block_that_a_wrap_makes() {
    let old = "fn f() {\n    let others = e();\n    let around = a();\n    let all = g(others, around);\n    use_it(all);\n}\n";
    let new = "fn f() {\n    let around = a();\n    let all = if c() {\n        h()\n    } else {\n        let others = e();\n        g(others, around)\n    };\n    use_it(all);\n}\n";
    let lib = Lib::of(old, new);
    lib.equal(&step(
        "    wrap { g(others, around) } => { if c() { h() } else { … } }\n    move { let others = e(); } to fn f\n",
    ));
    // Control: with no move, the `…` of the wrap holds the new statement, which no statement
    // writes.
    let report = lib.report(&step("    wrap { g(others, around) } => { if c() { h() } else { … } }\n"));
    assert!(report.contains("DIFFERS"), "{report}");
}

#[test]
fn a_replacement_keeps_its_argument_and_imports_the_old_fallback() {
    let old = "fn fallback() { original(2); }\nfn run() { take(value()); }\n";
    let new = "fn run() { both(value(), original(2)); }\n";
    let lib = Lib::of(old, new);
    let intent = step(
        r#"remove fn fallback
        replace { take($keep) } => { both($keep, $fallback) } {
            file "src/lib.rs" { in fn fallback { move { original(2) } to $fallback } }
        }
    "#,
    );
    lib.equal(&intent);
    let verdict = lib.verdict(&intent);
    let origin = |text| verdict.token_origin("src/lib.rs", new.find(text).unwrap()).unwrap().1;
    assert!(
        matches!(origin("original"), crate::TokenOrigin::Old { carrier: crate::Carrier::Moved(3), token, .. } if token.bytes.0 == old.find("original").unwrap())
    );
    assert!(matches!(origin("value"), crate::TokenOrigin::Old { token, .. } if token.bytes.0 == old.find("value").unwrap()));
    let other = Lib::of(old, &new.replace("original(2)", "original(3)"));
    assert!(other.report(&intent).contains("DIFFERS"));
    let duplicate = intent.replace("both($keep, $fallback)", "both($fallback, $fallback)");
    let twice = Lib::of(old, "fn run() { both(original(2), original(2)); }");
    assert!(twice.report(&duplicate).contains("one new occurrence"), "{}", twice.report(&duplicate));
}

#[test]
fn a_replacement_with_an_import_still_reports_a_run_over_changed_code() {
    let lib = Lib::of("fn prior() { from(); } fn run() { take(a()); }", "fn run() { both(b(), from()); }");
    let intent = step(
        r#"remove fn prior
        replace { take(…) } => { both(…, $other) } {
            file "src/lib.rs" { in fn prior { move { from() } to $other } }
        }
    "#,
    );
    let report = lib.report(&intent);
    assert!(report.contains("HOLE:"), "{report}");
}

#[test]
fn a_copied_function_can_receive_code_from_a_different_old_function() {
    let old = "fn seed(x: u8) { take(x); }\nfn other() { fallback(); }";
    let new = "fn seed(x: u8) { take(x); }\nfn second(x: u8) { both(x, fallback()); }";
    let lib = Lib::of(old, new);
    let intent = step(
        r#"remove fn other
        copy fn seed to second {
            replace { take($x) } => { both($x, $y) } {
                file "src/lib.rs" { in fn other { move { fallback() } to $y } }
            }
        }
    "#,
    );
    lib.equal(&intent);
    let origin = lib.verdict(&intent).token_origin("src/lib.rs", new.rfind("fallback").unwrap()).unwrap().1;
    assert!(
        matches!(origin, crate::TokenOrigin::Old { carrier: crate::Carrier::Moved(4), token, .. } if token.bytes.0 == old.find("fallback").unwrap())
    );
}
