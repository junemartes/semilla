//! `refine` on JavaScript and Python: code that leaves one place and that an `add` writes again
//! becomes a `move`, as in Rust.

use super::Case;
use crate::Mapping;

/// The file that `refine` writes for the intent file `intent` of the case `name` from `old` to
/// `new`, and the count of its open warnings before and after.
fn refined((name, old, new): (&str, &str, &str), intent: &str) -> (String, usize, usize) {
    let (old, new) = (Case::files(old), Case::files(new));
    let check = |text: &str| {
        let verdict = Mapping { old: &old, new: &new, text }.check();
        assert!(verdict.accepted(), "{name}\n{text}\n{}", verdict.report());
        let open = verdict.warnings().iter().filter(|warning| warning.open()).count();
        (verdict.refined(), open)
    };
    let (text, before) = check(intent);
    let text = text.unwrap_or_else(|| panic!("{name}: refine writes no form"));
    let after = check(&text).1;
    (text, before, after)
}

/// `refine` closes each open warning of a case, and its file has each text of `parts`.
#[track_caller]
fn closes(case: &Case, parts: &[&str]) {
    let (text, before, after) = refined((case.name, case.old, case.new), case.intent);
    for part in parts {
        assert!(text.contains(part), "{}: no {part:?}\n{text}", case.name);
    }
    assert_eq!((before, after), (1, 0), "{}\n{text}", case.name);
}

#[test]
fn refine_states_code_that_goes_into_new_code_as_a_move_into_a_hole() {
    let moved = "{ move { site.toks[site.hi - 1].end } to $moved }";
    closes(
        &Case {
            name: "the new code has a block with no semicolon at the end of its statement",
            old: "=== a.js\nfunction f(site, gone) {\n  const start = site.lo\n  return { start, end: site.toks[site.hi - 1].end }\n}\n",
            new: "=== a.js\nfunction f(site, gone) {\n  const start = site.lo\n  const end = run(() => { zero() }, () => { pick(site.toks[site.hi - 1].end) })\n  return { start, end }\n}\n",
            intent: "step \"The end comes from a call.\" { file \"a.js\" {\n    add { const end = run(() => { … }, () => { … }) } after { const start = site.lo }\n    replace { end: site.toks[site.hi - 1].end } => { end }\n} }\n",
        },
        &["() => { pick($moved) }", moved],
    );
    closes(
        &Case {
            name: "the new code is an `if` of Python with two blocks",
            old: "=== a.py\ndef f(site, gone):\n  start = site.lo\n  return Out(start=start, end=site.toks[site.hi - 1].end)\n",
            new: "=== a.py\ndef f(site, gone):\n  start = site.lo\n  if gone:\n    end = 0\n  else:\n    end = pick(site.toks[site.hi - 1].end)\n  return Out(start=start)\n",
            intent: "step \"The end comes from a branch.\" { file \"a.py\" {\n    add {\n        if gone:\n            …\n        else:\n            …\n    } after { start = site.lo }\n    remove { end=site.toks[site.hi - 1].end }\n} }\n",
        },
        &["end = pick($moved)", moved],
    );
}

#[test]
fn refine_states_an_expression_that_becomes_a_variable_as_one_move() {
    let moved = "move { first.value + second.value * 20 } => { sum } to let sum";
    let cases = [
        Case {
            name: "a constant of JavaScript",
            old: "=== a.js\nfunction f() {\n  start()\n  done(first.value + second.value * 20)\n}\n",
            new: "=== a.js\nfunction f() {\n  start()\n  const sum = first.value + second.value * 20\n  done(sum)\n}\n",
            intent: "step \"The sum has a name.\" { file \"a.js\" {\n    replace { first.value + second.value * 20 } => { sum }\n    add { const sum = first.value + second.value * 20 } after { start() }\n} }\n",
        },
        Case {
            name: "a variable of Python",
            old: "=== a.py\ndef f():\n    start()\n    done(first.value + second.value * 20)\n",
            new: "=== a.py\ndef f():\n    start()\n    sum = first.value + second.value * 20\n    done(sum)\n",
            intent: "step \"The sum has a name.\" { file \"a.py\" {\n    replace { first.value + second.value * 20 } => { sum }\n    add { sum = first.value + second.value * 20 } after { start() }\n} }\n",
        },
    ];
    for case in &cases {
        closes(case, &[moved]);
    }
}

/// The check of a statement pair that takes a block away and writes a similar block at its
/// place asks for a `replace`, and the check accepts the form that it writes.
#[test]
fn a_similar_block_at_one_place_is_no_new_block() {
    let cases = [
        Case {
            name: "the last statement of a block of JavaScript has no semicolon",
            old: "=== a.js\nfunction f(q) {\n  if (old()) {\n    q.push(first.value + 10)\n    q.push(second.value + 20)\n  }\n  return q\n}\n",
            new: "=== a.js\nfunction f(q) {\n  while (ready()) {\n    q.push(first.value + 10)\n    q.push(second.value + 20)\n    report(e)\n  }\n  return q\n}\n",
            intent: "file \"a.js\" {\n    remove { if (old()) { … } }\n    add { while (ready()) { … } } before { return q }\n}\n",
        },
        Case {
            name: "a level of the indent of Python is two spaces",
            old: "=== a.py\ndef f(q):\n  if old():\n    q.append(first.value + 10)\n    if q:\n      q.append(second.value + 20)\n  return q\n",
            new: "=== a.py\ndef f(q):\n  while ready():\n    q.append(first.value + 10)\n    if q:\n      q.append(second.value + 20)\n    report(e)\n  return q\n",
            intent: "file \"a.py\" {\n    remove {\n        if old():\n            …\n    }\n    add {\n        while ready():\n            …\n    } before { return q }\n}\n",
        },
    ];
    for case in &cases {
        let (accepted, report) = Case::check((case.old, case.new), case.intent);
        assert!(
            !accepted && report.contains("in the same place): state the change"),
            "{}\n{report}",
            case.name
        );
        let form = report
            .split("(not tried; `restate` writes it):\n")
            .nth(1)
            .and_then(|rest| rest.split("\n\n").next())
            .unwrap_or_default();
        let path = case.intent.split('"').nth(1).unwrap_or_default();
        let (accepted, report) = Case::check((case.old, case.new), &format!("file \"{path}\" {{\n{form}\n}}\n"));
        assert!(accepted, "{}\n{form}\n{report}", case.name);
    }
}

/// Each of three functions with one shape is written whole on its two sides. The check accepts a
/// form that keeps the code of one function in holes, and one `rewrite` of the three: `refine`
/// takes one of the two for a function.
#[test]
fn refine_takes_one_of_two_forms_that_edit_one_statement() {
    let shapes = [
        (
            "a.rs",
            "pub fn NAME(url: &Url, params: Option<Params>, headers: Option<Headers>, auth: Option<Auth>, FIRSTtime: TimeLAST) -> Response {\n    request(\"NAME!\", url, params, headers, auth, FIRSTtimeLAST)\n}\n",
        ),
        (
            "a.ts",
            "export function NAME(url: Url, params: Params | null, headers: Headers | null, auth: Auth | null, FIRSTtime: TimeLAST): Reply {\n  return request(\"NAME!\", url, params, headers, auth, FIRSTtimeLAST)\n}\n",
        ),
        (
            "a.py",
            "def NAME(url: Url, params: Params | None, headers: Headers | None, auth: Auth | None, FIRSTtime: TimeLAST) -> Reply:\n    return request(\"NAME!\", url, params, headers, auth, FIRSTtimeLAST)\n",
        ),
    ];
    for (path, shape) in shapes {
        let side = |first: &str, last: &str| {
            let of = |name: &str| shape.replace("NAME", name).replace("FIRST", first).replace("LAST", last);
            ["post", "put", "patch"].map(of)
        };
        let (olds, news) = (side("", ", verify"), side("tls, ", ""));
        let pairs = olds.iter().zip(&news).map(|(old, new)| format!("replace {{\n{old}}} => {{\n{new}}}\n"));
        let intent = format!("file \"{path}\" {{\n{}}}\n", pairs.collect::<String>());
        let file = |functions: &[String]| format!("=== {path}\n{}", functions.join("\n\n"));
        let (text, ..) = refined((path, &file(&olds), &file(&news)), &intent);
        assert!(text.contains("rewrite {"), "{path}\n{text}");
    }
}

/// A Python function can end with a comment. The restated form has the closing brace on the next
/// line, so the check reads the form back. A doc comment of JavaScript over an empty line is no
/// part of its function: the form leaves it out, and it stays.
#[test]
fn a_restated_form_is_read_back_next_to_a_comment() {
    let shapes = [
        (
            "a.py",
            "def test_status(server):\n    with Client() as client:\n        response = client.request(\"GET\", server.url)\n        assert response.close() is LAST  # type: ignore\n",
        ),
        (
            "a.js",
            "/**\n * Test the status.\n */\n\nfunction test_status(server) {\n  const response = client.request(\"GET\", server.url)\n  return response.close() && LAST\n}\n",
        ),
    ];
    for (path, shape) in shapes {
        let side = |last: &str| format!("=== {path}\n{}", shape.replace("LAST", last));
        let (old, new) = (side("None"), side("response"));
        let check = |code: &str| Case::check((&old, &new), &format!("file \"{path}\" {{\n{code}\n}}\n"));
        let (_, report) = check("replace fn test_status");
        let form = report.split("`restate` writes it):\n").nth(1).and_then(|rest| rest.split("\n\n").next());
        let form = form.unwrap_or_else(|| panic!("{path}: no form\n{report}"));
        let (accepted, report) = check(form);
        assert!(accepted, "{path}\n{form}\n{report}");
    }
}

/// An import has the name of its module: an attribute after it, and a name before it, are none.
#[test]
fn an_import_has_the_name_of_its_module() {
    let accepted = |old: &str, new: &str, module: &str| {
        let sides = (format!("=== a.ts\n{old}\n"), format!("=== a.ts\n{new}\n"));
        let intent = format!("file \"a.ts\" {{ in use {module:?} {{ replace {{ d }} => {{ e }} }} }}");
        let (accepted, report) = Case::check((&sides.0, &sides.1), &intent);
        assert!(accepted, "{module}: {report}");
    };
    accepted(
        "import d from \"./a.json\" with { type: \"json\" }",
        "import e from \"./a.json\" with { type: \"json\" }",
        "./a.json",
    );
    accepted("import { \"x y\" as d } from \"./b\"", "import { \"x y\" as e } from \"./b\"", "./b");
    accepted("import d = require(\"./c\")", "import e = require(\"./c\")", "./c");
}

/// A block that a `#` comment ends has an error with the mark of that comment.
#[test]
fn the_error_of_a_missing_block_names_the_mark_of_the_comment() {
    let (accepted, report) = Case::check(
        ("=== a.py\na()\n", "=== a.py\nb()\n"),
        "file \"a.py\" { replace { a() # one } => { b() } }",
    );
    assert!(!accepted && report.contains("the `#` comment at line 1"), "{report}");
}

/// A pattern of more than one statement fits them with and with no last `;`, also when they are the
/// whole file, and a `…` on a line of its own is a run of statements.
#[test]
fn a_pattern_of_statements_fits_a_run_of_them() {
    let accepted = |path: &str, (old, new): (&str, &str), (from, to): (&str, &str)| {
        let sides = (format!("=== {path}\n{old}\n"), format!("=== {path}\n{new}\n"));
        let intent = format!("file {path:?} {{ replace {{\n{from}\n}} => {{\n{to}\n}} }}");
        let (accepted, report) = Case::check((&sides.0, &sides.1), &intent);
        assert!(accepted, "{intent}: {report}");
    };
    let body = ("function f() {\n  a();\n  b();\n  c();\n}", "function f() {\n  d();\n  c();\n}");
    accepted("a.js", body, ("a(); b()", "d()"));
    accepted("a.js", body, ("a()\nb()", "d()"));
    accepted("a.js", body, ("a();\nb();", "d();"));
    let file = ("a();\nb();\nc();", "a();\nb();\nd();");
    accepted("a.js", file, ("a();\nb();\nc();", "a();\nb();\nd();"));
    accepted("a.js", file, ("a();\n…\nc();", "a();\n…\nd();"));
    accepted("a.js", file, ("a()\n…\nc()", "a()\n…\nd()"));
    let python = ("def f():\n    a()\n    b()\n    c()", "def f():\n    a()\n    b()\n    d()");
    accepted("a.py", python, ("    a()\n    …\n    c()", "    a()\n    …\n    d()"));
    accepted("a.py", python, ("def f():\n    …\n    c()", "def f():\n    …\n    d()"));
}
