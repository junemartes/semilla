//! The review view of JavaScript, TypeScript, and Python code.

use crate::ReviewData;
use crate::files::Files;
use crate::mapping::Mapping;
use crate::viewfold::ViewFold;

/// The view of one file with the change that `intent` states.
struct Shown {
    text: String,
    data: ReviewData,
}

impl Shown {
    fn of(path: &str, (old, new): (&str, &str), (intent, fold): (&str, ViewFold)) -> Shown {
        let files = |text: &str| {
            let texts = [(path.to_string(), text.to_string())];
            Files::from_texts(texts.into_iter().filter(|(_, text)| !text.is_empty()).collect())
        };
        let (old, new) = (files(old), files(new));
        let verdict = Mapping {
            old: &old,
            new: &new,
            text: intent,
        }
        .check();
        assert!(verdict.accepted(), "{}", verdict.report());
        let data = verdict.review_data(fold).unwrap();
        Shown { text: data.text(), data }
    }

    /// `count` lines, each one with its number.
    fn lines(count: usize, line: impl Fn(usize) -> String) -> String {
        (0..count).map(line).flat_map(|line| [line, "\n".to_string()]).collect()
    }

    /// The kind, the name, and the doc line of each item of the outline of a new file.
    fn outline(path: &str, text: &str) -> Vec<(String, String, Option<String>)> {
        let shown = Shown::of(path, ("", text), (&format!("add file {path:?}"), ViewFold::default()));
        let items = shown
            .data
            .steps
            .into_iter()
            .flat_map(|step| step.statements)
            .flat_map(|stmt| stmt.outline);
        items.map(|item| (item.kind, item.name, item.doc)).collect()
    }
}

#[test]
fn the_head_names_the_files_with_no_compiled_check() {
    let line = |path: &str, texts: (&str, &str), intent: &str| {
        let shown = Shown::of(path, texts, (intent, ViewFold::default()));
        shown.text.lines().find(|line| line.starts_with("not compiled")).map(str::to_string)
    };
    let edit = "replace { a } => { b }";
    let python = line("a.py", ("f(a)\n", "f(b)\n"), edit);
    assert_eq!(
        python.as_deref(),
        Some("not compiled: 1 file (Python): only its syntax trees are compared")
    );
    let script = line("a.tsx", ("f(a)\n", "f(b)\n"), edit);
    assert_eq!(
        script.as_deref(),
        Some("not compiled: 1 file (TypeScript): only its syntax trees are compared")
    );
    // Controls: a Rust file, and a file that the intent file reads as data.
    assert_eq!(line("a.rs", ("fn f() { g(a) }\n", "fn f() { g(b) }\n"), edit), None);
    assert_eq!(
        line("a.py", ("f(a)\n", "f(b)\n"), "file \"a.py\" changed { replace \"f(a)\" => \"f(b)\" }"),
        None
    );
}

#[test]
fn a_new_file_has_an_outline_with_the_first_line_of_each_doc_text() {
    let python = "import os\n\nLIMIT = 3\n\n\nclass Store:\n    \"\"\"\n    Keeps the items.\n\n    More.\n    \"\"\"\n\n\ndef get(name):\n    r\"\"\"Finds one item.\"\"\"\n    return name\n";
    let item = |kind: &str, name: &str, doc: Option<&str>| (kind.to_string(), name.to_string(), doc.map(str::to_string));
    let wanted = [
        item("const", "LIMIT", None),
        item("class", "Store", Some("Keeps the items.")),
        item("fn", "get", Some("Finds one item.")),
    ];
    let items = Shown::outline("a.py", python);
    assert_eq!(items.iter().filter(|item| item.0 != "use").cloned().collect::<Vec<_>>(), wanted);
    let script = "import a from 'a';\n\n/**\n * Keeps the items.\n * @see get\n */\nexport class Store {}\n\n// Not a doc text.\nfunction get() {}\n\n/** The limit. */\nconst LIMIT = 3;\n";
    let wanted = [
        item("class", "Store", Some("Keeps the items.")),
        item("fn", "get", None),
        item("const", "LIMIT", Some("The limit.")),
    ];
    let items = Shown::outline("a.js", script);
    assert_eq!(items.iter().filter(|item| item.0 != "use").cloned().collect::<Vec<_>>(), wanted);
}

/// The names `unsafe` and `cfg` have no special meaning outside Rust.
#[test]
fn a_rust_word_gives_no_flag_in_other_languages() {
    let python = Shown::of("a.py", ("f(a)\n", "f(unsafe)\n"), ("replace { a } => { unsafe }", ViewFold::default()));
    assert!(python.text.contains("flags: none"), "{}", python.text);
    let texts = ("def f():\n    pass\n", "@cfg(1)\ndef f():\n    pass\n");
    let decorated = Shown::of("a.py", texts, ("add { @cfg(1) } before { def f … }", ViewFold::default()));
    assert!(decorated.text.contains("flags: none"), "{}", decorated.text);
    let rust = ("fn f() { g(1); }\n", "fn f() { unsafe { g(1); } }\n");
    let rust = Shown::of("a.rs", rust, ("wrap { g(1); } => { unsafe { … } }", ViewFold::default()));
    assert!(rust.text.contains("unsafe") && !rust.text.contains("flags: none"), "{}", rust.text);
}

/// The flags of a change, with no number of the statement.
fn flags(path: &str, texts: (&str, &str), intent: &str) -> Vec<String> {
    let shown = Shown::of(path, texts, (intent, ViewFold::default()));
    let lines = shown.text.lines().skip_while(|line| *line != "flags:").skip(1);
    let flags = lines.take_while(|line| line.starts_with("  ["));
    flags.filter_map(|line| Some(line.split_once("] ")?.1.to_string())).collect()
}

/// Each language has its own signs that turn a check off.
#[test]
fn a_check_that_is_off_has_a_flag() {
    let script = (
        "function f(a: string) {\n  g(a);\n}\n",
        "function f(a: any) {\n  // @ts-ignore: no types\n  g(a);\n}\n",
    );
    let intent = "in fn f { replace { string } => { any } add {\n// @ts-ignore: no types\n} before { g(a); } }";
    let wanted = [
        "`any` tokens grow from 0 to 1: a.ts fn f",
        "`@ts-ignore` comments grow from 0 to 1: a.ts fn f",
    ];
    assert_eq!(flags("a.ts", script, intent), wanted);
    let calls = ("test(a);\n", "test(expect.any(a));\n");
    let intent = "replace { test(a) } => { test(expect.any(a)) }";
    assert_eq!(flags("a.ts", calls, intent), [""; 0], "a function with the name `any`");

    let python = ("x: int = f(1)\n", "x: Any = f(1)  #type:ignore[arg-type]\n");
    let intent = "replace { int } => { Any } add {\n#type:ignore[arg-type]\n} after { f(1) }";
    let wanted = [
        "`Any` tokens grow from 0 to 1: a.py const x",
        "`type: ignore` comments grow from 0 to 1: a.py const x",
    ];
    assert_eq!(flags("a.py", python, intent), wanted);

    let change = |to: &str| format!("replace {{ g(a) }} => {{ {to} }}");
    let go = "package a\n\nfunc f(a *int) { h(g(a)) }\n";
    let to = "*(*uint)(unsafe.Pointer(a))";
    let wanted = "`unsafe` tokens grow from 0 to 1: a.go fn f";
    assert_eq!(flags("a.go", (go, &go.replace("g(a)", to)), &change(to)), [wanted]);
    let cpp = "void f(int *a) { h(g(a)); }\n";
    let to = "reinterpret_cast<char *>(a)";
    let wanted = "`reinterpret_cast` tokens grow from 0 to 1: a.cc fn f";
    assert_eq!(flags("a.cc", (cpp, &cpp.replace("g(a)", to)), &change(to)), [wanted]);
    let java = ("class A { void f() { } }\n", "class A { @SuppressWarnings(\"all\") void f() { } }\n");
    let intent = "in fn f { add { @SuppressWarnings(\"all\") } }";
    assert_eq!(
        flags("A.java", java, intent),
        ["`@SuppressWarnings` tokens grow from 0 to 1: A.java class A > fn f"]
    );
}

/// A line `#if` selects the code of a build, as a `cfg` of Rust.
#[test]
fn a_condition_of_the_preprocessor_has_a_flag() {
    let old = "#if A\nint f(void) { return 1; }\n#endif\nint g(void) { return 2; }\n";
    let change = |new: &str, intent: &str| flags("a.c", (old, new), intent);
    let wanted = "a `#if` condition changes: #if A -> #if A && B on a.c";
    assert_eq!(change(&old.replace("#if A", "#if A && B"), "replace { A } => { A && B }"), [wanted]);
    let new = "int f(void) { return 1; }\nint g(void) { return 2; }\n";
    let wanted = "a `#if` condition is removed: #if A on a.c";
    assert_eq!(change(new, "remove {\n#if A\n} remove {\n#endif\n}"), [wanted]);
    let new = old.replace("return 2;", "\n#ifdef LOG\nlog();\n#endif\nreturn 2;");
    let wanted = "a `#if` condition is added: #ifdef LOG on a.c fn g";
    assert_eq!(change(&new, "in fn g { add {\n#ifdef LOG\nlog();\n#endif\n} }"), [wanted]);
    let new = format!("{old}int h(void) {{\n#if A\nlog();\n#endif\nreturn 3; }}\n");
    assert_eq!(change(&new, "add fn h"), [""; 0], "the function is new");
    let files = |texts: &[(&str, &str)]| Files::from_texts(texts.iter().map(|(path, text)| (path.to_string(), text.to_string())).collect());
    let (old, new) = (
        files(&[("a.c", "")]),
        files(&[("a.c", ""), ("b.h", "#ifndef B_H\n#define B_H\n#endif\n")]),
    );
    let verdict = Mapping {
        old: &old,
        new: &new,
        text: "add file \"b.h\"",
    }
    .check();
    let text = verdict.review_data(ViewFold::default()).unwrap().text();
    assert!(text.contains("flags: none"), "{text}");
}

/// A large new function shows its first lines and each line that leaves it; a long doc text
/// shows its first paragraph.
#[test]
fn the_short_form_keeps_the_exits_and_the_first_paragraph_of_a_doc_text() {
    let calls: String = Shown::lines(60, |k| format!("    step({k})"));
    let more: String = Shown::lines(12, |k| format!("    Detail {k}."));
    let text = format!("def f(a):\n    \"\"\"Runs.\n\n{more}    \"\"\"\n{calls}    if a:\n        raise Late(a)\n{calls}");
    let shown = Shown::of("a.py", ("x()\n", &format!("x()\n\n\n{text}")), ("add fn f", ViewFold::Large));
    assert!(
        shown.text.contains("raise Late(a)") && shown.text.contains("\"\"\"Runs."),
        "{}",
        shown.text
    );
    assert!(!shown.text.contains("Detail 9") && !shown.text.contains("step(50)"), "{}", shown.text);
    let calls: String = Shown::lines(60, |k| format!("  step({k});"));
    let more: String = Shown::lines(12, |k| format!(" * Detail {k}."));
    let text = format!("/**\n * Runs.\n *\n{more} */\nfunction f(a) {{\n{calls}  if (a) throw late(a);\n{calls}}}\n");
    let shown = Shown::of("a.js", ("x();\n", &format!("x();\n\n{text}")), ("add fn f", ViewFold::Large));
    assert!(shown.text.contains("throw late(a)") && shown.text.contains("* Runs."), "{}", shown.text);
    assert!(!shown.text.contains("Detail 9") && !shown.text.contains("step(50)"), "{}", shown.text);
}

/// Old code inside a new loop or a new function shows each line whose meaning depends on it.
#[test]
fn moved_code_names_its_new_parent() {
    let body = "    a()\n    b()\n    if c:\n        return 1\n    d()\n    e()\n";
    let old = format!("def f():\n{body}");
    let new = format!("def f():\n    return g()\n\n\ndef g():\n{body}");
    let shown = Shown::of(
        "a.py",
        (&old, &new),
        ("move { a() … e() } => { return g() } to fn g", ViewFold::default()),
    );
    assert!(shown.text.contains("now inside a new function at a.py:5"), "{}", shown.text);
    assert!(shown.text.contains("return 1") && !shown.text.contains("  d()"), "{}", shown.text);
    let body = "    a();\n    b();\n    if (c) return this.x;\n    d();\n    e();\n";
    let old = format!("class A {{\n  f() {{\n{body}  }}\n}}\n");
    let new = format!("class A {{\n  f() {{\n    return this.g();\n  }}\n  g() {{\n{body}  }}\n}}\n");
    let shown = Shown::of(
        "a.js",
        (&old, &new),
        ("move { a(); … e(); } => { return this.g(); } to fn g", ViewFold::default()),
    );
    assert!(shown.text.contains("now inside a new function at a.js:5"), "{}", shown.text);
    assert!(shown.text.contains("return this.x") && !shown.text.contains("  d();"), "{}", shown.text);
}

/// Each byte range that the library gives is a range of the file of the caller, and a byte of
/// that file gives its token.
#[test]
fn a_byte_range_counts_the_bytes_of_the_file() {
    let samples = [
        (
            "a.py",
            "def f(a):\n    x = 1\n    if a:\n        g(x)\n\n\ndef h():\n    k()\n",
            ("g(x)", "g(xy)"),
            "replace { g(x) } => { g(xy) }",
        ),
        (
            "a.js",
            "function f(a) {\n  let x = 1\n  if (a) g(x)\n}\nfunction h() {\n  k()\n}\n",
            ("g(x)", "g(xy)"),
            "replace { g(x) } => { g(xy) }",
        ),
    ];
    for (path, text, (from, to), intent) in samples {
        let changed = text.replace(from, to);
        let files = |text: &str| Files::from_texts([(path.to_string(), text.to_string())].into());
        let (old, new) = (files(text), files(&changed));
        let verdict = Mapping {
            old: &old,
            new: &new,
            text: intent,
        }
        .check();
        let at = changed.find("k()").unwrap();
        let (token, origin) = verdict.token_origin(path, at).unwrap();
        assert_eq!(&changed[token.bytes.0..token.bytes.1], "k");
        assert!(matches!(origin, crate::TokenOrigin::Old { token, .. } if &text[token.bytes.0..token.bytes.1] == "k"));
        let (token, fate) = verdict.token_fate(path, text.find("k()").unwrap()).unwrap();
        assert_eq!(&text[token.bytes.0..token.bytes.1], "k");
        assert!(matches!(fate, crate::TokenFate::New { token, .. } if &changed[token.bytes.0..token.bytes.1] == "k"));
        let range = verdict.range_origin(path, (0, changed.len())).unwrap();
        let tokens: String = range.tokens.iter().map(|(token, _)| &changed[token.bytes.0..token.bytes.1]).collect();
        assert_eq!(tokens, changed.split_whitespace().collect::<String>());
        let nodes = verdict.node_map().unwrap();
        let last = &nodes
            .new
            .iter()
            .rfind(|(node, _)| changed[node.bytes.0..].starts_with(['d', 'f']))
            .unwrap()
            .0;
        assert!(
            changed[last.bytes.0..last.bytes.1].ends_with("k()") || changed[last.bytes.0..last.bytes.1].ends_with("k()\n}"),
            "{last:?}"
        );
        assert!(verdict.origin(last).is_some() && verdict.origin_properties().is_some_and(|all| !all.line().contains(": no")));
        for pair in verdict.pairs().unwrap() {
            let places = pair.new.iter().map(|place| changed[place.bytes.0..place.bytes.1].trim());
            assert!(places.clone().all(|text| !text.is_empty()), "{pair:?}");
            assert_ne!(verdict.pair_lines(&pair).len(), 0);
        }
    }
}

/// The text of a statement reads the code of its blocks as the language of the file: a quote or a
/// brace in a regular expression or in a comment opens nothing.
#[test]
fn the_text_of_a_statement_reads_its_code_in_the_language_of_the_file() {
    let run: String = Shown::lines(9, |k| format!("  first(a, 'one long line {k}');"));
    let file = |last: &str| format!("function f(a) {{\n{run}  return a.replace({last});\n}}\n");
    let (old, new) = (file("/[\"{]/g, ''"), file("/[\"{`]/g, \"  '\""));
    let intent = format!("replace {{\n{old}}} => {{\n{new}}} // Why.");
    let shown = Shown::of("a.js", (&old, &new), (&intent, ViewFold::default()));
    assert!(shown.text.contains("[1] replace { … } => { … }"), "{}", shown.text);
    let short = Shown::of(
        "a.js",
        ("f(/[\"{]/);\n", "f(/[\"}]/, \"  '\");\n"),
        ("replace { f(/[\"{]/); } => {\n  f(/[\"}]/, \"  '\"); }", ViewFold::default()),
    );
    assert!(
        short.text.contains("replace { f(/[\"{]/); } => { f(/[\"}]/, \"  '\"); }"),
        "{}",
        short.text
    );
}

/// The indent of a Python statement is a part of its code.
#[test]
fn the_text_of_a_statement_keeps_the_indent_of_python() {
    let texts = (
        "def f(a):\n    if a:\n        return '{'\n    return 2\n",
        "def f(a):\n    if a:\n        return '}'\n    return 3\n",
    );
    let intent =
        "file \"a.py\" {\n  replace {\n    if a:\n        return '{'\n    return 2\n  } => {\n    if a:\n        return '}'\n    return 3\n  }\n}\n";
    let shown = Shown::of("a.py", texts, (intent, ViewFold::default()));
    let lines: Vec<&str> = shown
        .text
        .lines()
        .skip_while(|line| !line.trim_end().ends_with("replace {"))
        .take(7)
        .collect();
    let column = |line: &str| line.len() - line.trim_start().len();
    assert_eq!(lines[1].trim(), "if a:", "{}", shown.text);
    assert_eq!(column(lines[2]), column(lines[1]) + 4, "{}", shown.text);
    assert_eq!(column(lines[3]), column(lines[1]), "{}", shown.text);
}

/// Each statement that comes out of a Python block is moved by the statement of the block: the
/// last one has one end.
#[test]
fn an_unwrap_moves_each_statement_of_a_python_block() {
    let texts = (
        "def f(x):\n    if x:\n        a()\n        b()\n    c()\n",
        "def f(x):\n    a()\n    b()\n    c()\n",
    );
    let shown = Shown::of("a.py", texts, ("replace { if x: $..s } => { $..s }", ViewFold::default()));
    assert!(shown.text.contains("… 2 lines, moved to a.py:2-3 …"), "{}", shown.text);
}

/// A string in the braces of a set is code, and a string alone in a block is a doc text.
#[test]
fn a_string_in_a_set_is_no_doc_text() {
    let count = |text: &str| {
        let python = semilla_syntax::lang::Lang::Python;
        crate::source::Source::parse(&semilla_syntax::lang::marks::mark(python, text), python)
            .docstrings()
            .len()
    };
    assert_eq!(count("x = {\"\"\"a\nb\"\"\"}\n"), 0);
    assert_eq!(count("def f():\n    \"\"\"a\nb\"\"\"\n"), 1);
    assert_eq!(count("\"\"\"a\nb\"\"\"\nx = 1\n"), 1);
}
