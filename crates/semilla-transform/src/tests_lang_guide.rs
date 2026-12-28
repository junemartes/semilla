//! The examples and the rules of the part "JavaScript, TypeScript, and Python" of `GUIDE.md`.

use super::Case;

const QUEUE: &str = "=== web/queue.ts\nimport { info } from './log'\n\ninterface Options {\n  name: string\n}\n\nclass Queue {\n  push(item: Item) {\n    if (this.items.length > 10) {\n      info('full')\n    }\n    this.items.push(item)\n  }\n}\n";
const QUEUE_NEW: &str = "=== web/queue.ts\nimport { info, warn } from './log'\n\nconst EMPTY = new Queue()\n\ninterface Options {\n  name: string\n  limit?: number\n}\n\nclass Queue {\n  push(item: Item) {\n    const limit = this.options.limit ?? 10\n    if (this.items.length > limit) {\n      info('full')\n    }\n    this.items.push(item)\n  }\n}\n";
const READ: &str = "=== app/read.py\nfrom os import path\n\n\nclass Reader:\n    \"\"\"Reads.\"\"\"\n\n    mode = 1\n    size = 2\n\n\ndef read(handle):\n    data = handle.read()\n    return data\n";
const READ_NEW: &str = "=== app/read.py\nfrom os import path, sep\n\n\nclass Reader:\n    \"\"\"Reads a file.\"\"\"\n\n    size = 2\n\n\ndef read(handle):\n    try:\n        data = handle.read()\n    finally:\n        handle.close()\n    return data\n";

/// The intent files in the part of the guide for the other languages, in their order.
fn examples() -> Vec<&'static str> {
    let part = crate::GUIDE
        .split("\n## JavaScript, TypeScript, and Python\n")
        .nth(1)
        .expect("the guide has the part");
    let part = part.split("\n## ").next().unwrap_or_default();
    part.split("```text\n").skip(1).filter_map(|rest| rest.split("```").next()).collect()
}

#[track_caller]
fn accepted((old, new): (&str, &str), intent: &str) {
    let (accepted, report) = Case::check((old, new), intent);
    assert!(accepted, "{intent}\n{report}");
}

#[test]
fn the_check_accepts_each_example_of_the_guide() {
    let examples = examples();
    let [script, python] = examples.as_slice() else {
        panic!("the guide has {} examples", examples.len());
    };
    accepted((QUEUE, QUEUE_NEW), script);
    accepted((READ, READ_NEW), python);
}

/// A constructor is a `fn`, a `let` and an arrow function at the top level are a `const`, and a
/// `$$` is one `$` of a name.
#[test]
fn the_names_of_the_guide_fit_the_code() {
    let class = "=== a.js\nclass A {\n  constructor() {\n    this.a = 1\n  }\n}\n";
    accepted(
        (class, &class.replace('1', "2")),
        "in fn constructor in class A { replace { 1 } => { 2 } }",
    );
    let top = "=== a.js\nlet a = 1\nconst f = (x) => x + 1\n";
    accepted(
        (top, &top.replace('1', "2")),
        "in const a { replace { 1 } => { 2 } } in const f { replace { 1 } => { 2 } }",
    );
    let name = "=== a.js\nf($item, 1)\n";
    accepted((name, &name.replace('1', "2")), "replace { f($$item, 1) } => { f($$item, 2) }");
    let except = "=== a.py\ntry:\n    a()\nexcept ValueError:\n    b(1)\n";
    accepted((except, &except.replace('1', "2")), "in arm { ValueError } { replace { 1 } => { 2 } }");
}

/// A semicolon that JavaScript can leave out, a line break, and the width of the indent of
/// Python are no change. A line break in the text of a template is one.
#[test]
fn the_layout_that_the_guide_names_is_no_change() {
    accepted(("=== a.js\nf(a)\ng()\n", "=== a.js\nf(\n  a\n);\ng();\n"), "");
    accepted(("=== a.py\nif a:\n  if b:\n    c()\n", "=== a.py\nif a:\n    if b:\n        c()\n"), "");
    let texts = [
        ("=== a.js\nf(`a b`)\n", "=== a.js\nf(`a\nb`)\n"),
        ("=== a.py\nif a:\n    b()\nc()\n", "=== a.py\nif a:\n    b()\n    c()\n"),
    ];
    for (old, new) in texts {
        assert!(!Case::check((old, new), "").0, "{new}");
    }
}

/// A statement in no `file` entry reads the language with the most changed files.
#[test]
fn a_statement_with_no_file_reads_one_language() {
    let files = |one: &str| format!("=== a.js\nf({one})\n=== b.ts\nf({one})\n=== c.py\nf({one})\n");
    let rewrite = "rewrite { f(1) } => { f(2) }";
    let (accepted_all, report) = Case::check((&files("1"), &files("2")), rewrite);
    assert!(
        !accepted_all && report.contains("file \"c.py\" DIFFERS") && !report.contains("file \"b.ts\" DIFFERS"),
        "{report}"
    );
    accepted((&files("1"), &files("2")), &format!("{rewrite} file \"c.py\" {{ {rewrite} }}"));
}
