//! The tests of the complete converter: the plain comment at the start of a new site, a `//`
//! comment at the end of a written side, a named hole that NEW uses two times, and the proof of
//! the forms of one file (see "The converter" in `README.md`).

use crate::files::Files;
use crate::mapping::Mapping;

/// The two trees of a file `src/lib.rs`.
fn trees(old: &str, new: &str) -> (Files, Files) {
    let files = |text: &str| Files::from_texts([("src/lib.rs".to_string(), text.to_string())].into_iter().collect());
    (files(old), files(new))
}

/// The answers of the converter for an intent text, as `rounds why` for each statement.
fn converted(old: &str, new: &str, text: &str) -> Vec<(Option<usize>, String, String)> {
    let (old, new) = trees(old, new);
    let verdict = Mapping { old: &old, new: &new, text }.check_forms();
    (verdict.converted().iter())
        .map(|converted| (converted.rounds, converted.why.clone(), converted.form.clone()))
        .collect()
}

/// A plain comment that the statement makes before the first token of its new site is in the
/// form: the result of the form equals the new tree.
#[test]
fn the_form_holds_the_comment_at_the_start_of_the_new_site() {
    let answers = converted(
        "fn f() {\n    let r = match x {\n        A => 1,\n    };\n    g(r);\n}\n",
        "fn f() {\n    // note\n    let given = h(x);\n    g(r);\n}\n",
        "replace { let r = match x { … }; } => { let given = … ; }\n",
    );
    assert_eq!(answers.len(), 1, "{answers:?}");
    assert!(answers[0].0.is_some() && answers[0].2.contains("// note"), "{answers:?}");
}

/// A side whose code ends with a `//` comment is a block that the parser reads back: the close
/// brace goes on the next line.
#[test]
fn a_side_that_ends_with_a_line_comment_is_a_block() {
    let code = "a(1); // one";
    let text = format!(
        "replace {} => {}\n",
        crate::pattern::Pattern::side_block(code, semilla_syntax::lang::Lang::Rust),
        crate::pattern::Pattern::side_block("b();", semilla_syntax::lang::Lang::Rust)
    );
    let entries = crate::intent::Parser::parse(&text, semilla_syntax::lang::Lang::Rust);
    let mut stmts = Vec::new();
    crate::intent::Entry::stmts(&entries, &mut stmts);
    assert_eq!(stmts.len(), 1, "{text}\n{entries:?}");
    assert_eq!(crate::pattern::Pattern::side_block("", semilla_syntax::lang::Lang::Rust), "{ }");
}

/// A named hole that NEW uses two times holds code that stays: the second use is a copy of it,
/// so the `rewrite` has no hole over a change and stays one statement.
#[test]
fn a_named_hole_used_two_times_is_context() {
    let (o, n) = trees("fn f() {\n    h(a);\n    h(b);\n}\n", "fn f() {\n    k(a, a);\n    k(b, b);\n}\n");
    let verdict = Mapping {
        old: &o,
        new: &n,
        text: "rewrite { h($x) } => { k($x, $x) }\n",
    }
    .check();
    assert!(verdict.equal(), "{}", verdict.report());
    assert!(verdict.holes_over_change().is_empty(), "{:?}", verdict.holes_over_change());
}

/// The form states the change at the smallest pair of nodes that holds it and whose old code
/// is in the old file one time; else at a wider pair, up to the whole site.
#[test]
fn the_form_states_the_change_at_the_smallest_pair() {
    let small = converted(
        "fn f() {\n    let b = g(a, 2);\n}\n",
        "fn f() {\n    let b = g(a, 3);\n}\n",
        "replace { let b = …; } => { let b = …; }\n",
    );
    assert_eq!(small.len(), 1, "{small:?}");
    assert_eq!((small[0].0, small[0].2.as_str()), (Some(0), "replace { 2 } => { 3 }"), "{small:?}");
    let wide = converted(
        "fn f() {\n    let a = g(1);\n    let b = g(1);\n}\n",
        "fn f() {\n    let a = g(2);\n    let b = g(1);\n}\n",
        "replace { let a = …; } => { let a = …; }\n",
    );
    assert_eq!(wide.len(), 1, "{wide:?}");
    assert_eq!(wide[0].2, "replace { let a = g(1); } => { let a = g(2); }", "{wide:?}");
}

/// The proof of the forms of one file tries each form: a refused trial names the forms that
/// its answers name, a form whose site fits more than one site goes back wider, and the rest
/// is tried again with no limit of the trials. Here the smallest pair of each of 30 forms is
/// also in a different file, so each form fits two sites at first.
#[test]
fn the_proof_tries_each_form_of_a_file() {
    let fns = |name: &str, first: bool| -> String {
        let value = |k: usize| if first { 100 + k } else { 200 + k };
        (0..30)
            .map(|k| {
                format!(
                    "fn {name}{k}() {{
    let {name}{k} = g({});
}}
",
                    value(k)
                )
            })
            .collect::<Vec<String>>()
            .concat()
    };
    let files = |a: String| {
        let texts = [("src/a.rs".to_string(), a), ("src/b.rs".to_string(), fns("b", true))];
        Files::from_texts(texts.into_iter().collect())
    };
    let (old, new) = (files(fns("a", true)), files(fns("a", false)));
    let text = (0..30)
        .map(|k| format!("replace {{ let a{k} = …; }} => {{ let a{k} = …; }}\n"))
        .collect::<Vec<String>>()
        .concat();
    let verdict = Mapping {
        old: &old,
        new: &new,
        text: &text,
    }
    .check_forms();
    let answers = verdict.converted();
    assert_eq!(answers.len(), 30, "{answers:?}");
    assert!(answers.iter().all(|answer| answer.rounds.is_some()), "{answers:?}");
}
