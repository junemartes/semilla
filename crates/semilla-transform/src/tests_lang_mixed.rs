//! Changes with files of more than one language.

use super::Case;

/// A Rust file, a Python file, and a JavaScript file with the same names.
const OLD: &str = "=== a.rs\nfn f() { g(1); }\nfn g(x: u8) {}\n=== b.py\ndef f():\n    g(1)\n\n\ndef g(x):\n    pass\n=== c.js\nfunction f() { g(1); }\nfunction g(x) {}\n";

/// `OLD` with each replacement in the text of the whole case.
fn new(edits: &[(&str, &str)]) -> String {
    edits.iter().fold(OLD.to_string(), |text, (from, to)| {
        assert_eq!(text.matches(from).count(), 1, "{from}");
        text.replace(from, to)
    })
}

fn run(new: String, intent: &'static str) -> (String, bool, String) {
    let case = Case {
        name: "",
        old: OLD,
        new: Box::leak(new.into_boxed_str()),
        intent,
    };
    case.run()
}

/// The code of a statement in no `file` entry is Rust when a Rust file changes. It fits no code
/// of a different language, also when the tokens are the same.
#[test]
fn a_statement_in_no_file_entry_reads_only_the_files_of_its_language() {
    let rust = ("{ g(1); }\nfn g", "{ g(2); }\nfn g");
    let (report, accepted, _) = run(new(&[rust]), "replace { 1 } => { 2 }");
    assert!(accepted, "{report}");
    let (report, accepted, _) = run(new(&[("fn f() { g(1); }\nfn g(x", "fn f() { h(1); }\nfn h(x")]), "rename g => h");
    assert!(accepted, "{report}");
    let python = ("    g(1)\n", "    g(3)\n");
    let script = ("{ g(1); }\nfunction", "{ g(4); }\nfunction");
    let intent = "replace { 1 } => { 2 }\nfile \"b.py\" { replace { 1 } => { 3 } }\nfile \"c.js\" { replace { 1 } => { 4 } }";
    let (report, accepted, view) = run(new(&[rust, python, script]), intent);
    assert!(accepted, "{report}");
    assert!(view.contains("not compiled: 2 files (JavaScript, Python)"), "{view}");
}

/// A false statement names the changed file of the other language that it does not read.
#[test]
fn a_false_statement_names_the_file_that_it_does_not_read() {
    let rust = ("{ g(1); }\nfn g", "{ g(2); }\nfn g");
    let python = ("    pass\n", "    return x\n");
    let intent = "file \"a.rs\" { replace { 1 } => { 2 } }\nreplace { pass } => { return x }";
    let (report, accepted, _) = run(new(&[rust, python]), intent);
    assert!(!accepted);
    let hint = "a statement in no `file` entry reads only the Rust files here: for a Python file, write `file \"b.py\" { … }` around it";
    assert!(report.contains(hint), "{report}");
    // Control: a change with one language has no hint.
    let (report, accepted, _) = run(new(&[rust]), "replace { 9 } => { 2 }");
    assert!(!accepted && !report.contains("in no `file` entry"), "{report}");
}

/// A move into an item looks for the item in the files of the language of its code.
#[test]
fn a_move_finds_its_target_in_its_own_language() {
    let edits = [
        ("fn f() { g(1); }\n", "fn f() { t(); }\nfn t() { g(1); }\n"),
        ("    g(1)\n\n\n", "    t()\n\n\ndef t():\n    g(1)\n\n\n"),
    ];
    let intent = "file \"a.rs\" { move { g(1); } => { t(); } to fn t }\nfile \"b.py\" { move { g(1) } => { t() } to fn t }";
    let (report, accepted, _) = run(new(&edits), intent);
    assert!(accepted, "{report}");
}

/// An equal file whose language no statement reads stays out of the check, also when it has each
/// name of a statement: a large script does not make a Rust check slower.
#[test]
fn an_equal_file_of_a_different_language_is_not_read() {
    let paths = |edits: &[(&str, &str)], text: &str| {
        let (old, new) = (Case::files(OLD), Case::files(&new(edits)));
        let narrow = crate::narrow::Narrow { old: &old, new: &new, text };
        narrow.files().0.texts.into_keys().collect::<Vec<String>>()
    };
    let rust = ("fn f() { g(1); }\nfn g", "fn f() { g(2); }\nfn g");
    let script = ("function f() { g(1); }", "function f() { g(2); }");
    assert_eq!(paths(&[rust], "replace { g(1) } => { g(2) }"), ["a.rs"]);
    assert_eq!(paths(&[script], "replace { g(1) } => { g(2) }"), ["c.js"]);
    assert_eq!(paths(&[rust], "file \"b.py\" { replace { g(1) } => { g(2) } }"), ["a.rs", "b.py"]);
}

/// A statement on a class reads each file that has a class of the name, as one on a function does:
/// the check finds the class of an equal file too.
#[test]
fn a_name_in_an_equal_file_is_found_for_each_kind_word() {
    let refused = |path: &str, code: &str, intent: &str| {
        let sides = (
            format!("=== a{path}\n{code}\n=== b{path}\n{code}\n"),
            format!("=== a{path}\n=== b{path}\n{code}\n"),
        );
        let (accepted, report) = Case::check((&sides.0, &sides.1), intent);
        assert!(!accepted, "{intent}: {report}");
        let (accepted, report) = Case::check((&sides.0, &sides.1), &format!("file \"a{path}\" {{ {intent} }}"));
        assert!(accepted, "{intent}: {report}");
    };
    refused(".py", "class A:\n    pass", "remove class A");
    refused(".ts", "class A {}", "remove class A");
    refused(".ts", "interface A {}", "remove interface A");
    refused(".ts", "namespace A {}", "remove namespace A");
    refused(".ts", "function a() {}", "remove fn a");
}

/// The path of a `file` gives the language of an intent file with no trees. A path in a sentence
/// gives none.
#[test]
fn a_path_in_a_sentence_is_no_file_of_the_intent() {
    let lang = |text: &str| crate::regions::Intent::lang_of_paths(text).name();
    assert_eq!(lang("step \"Move the entry to main.py\" { file \"a.rs\" { remove fn f } }"), "Rust");
    assert_eq!(lang("step \"It is in \\\"main.rs\\\".\" { file \"a.py\" { remove fn f } }"), "Python");
    assert_eq!(lang("step \"See main.py\" { remove fn f }"), "Rust");
}
