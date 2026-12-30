//! The tests of the text of the trees and of the intent file in an output: no such text starts
//! a new line or hides text.

use std::collections::BTreeMap;

use crate::files::Files;
use crate::mapping::Mapping;

/// The old files, the new files, and an intent file, checked by the public interface.
struct Outputs {
    old: Vec<(&'static str, &'static str)>,
    new: Vec<(&'static str, &'static str)>,
    intent: &'static str,
}

impl Outputs {
    fn files(list: &[(&str, &str)]) -> Files {
        Files::from_texts(
            list.iter()
                .map(|(path, text)| ((*path).to_string(), (*text).to_string()))
                .collect::<BTreeMap<_, _>>(),
        )
    }

    /// Each output of the check, with its name: the report, the pairs, the measure, the view,
    /// its frame, the lines of the view, and the inventory of the old tree and of the result.
    fn texts(&self) -> Vec<(&'static str, String)> {
        let (old, new) = (Outputs::files(&self.old), Outputs::files(&self.new));
        let mapping = Mapping {
            old: &old,
            new: &new,
            text: self.intent,
        };
        let verdict = mapping.check();
        let empty = Mapping { text: "", ..mapping };
        vec![
            ("report", verdict.report().to_string()),
            ("pairs", verdict.pairs_text().unwrap_or_default()),
            ("measure", verdict.measure().unwrap_or_default()),
            ("review", verdict.review().unwrap_or_default()),
            ("frame", verdict.frame().unwrap_or_default()),
            ("lines", verdict.view_lines().map_or_else(String::new, |lines| lines.text())),
            ("inventory", mapping.inventory("result").text),
            ("inventory old", empty.inventory("old").text),
        ]
    }

    /// No output has a line that starts with `result: accepted` or a raw escape character;
    /// `wanted` is in the output `name`.
    fn safe(&self, name: &str, wanted: &str) {
        let texts = self.texts();
        for (output, text) in &texts {
            assert!(!text.lines().any(|line| line.starts_with("result: accepted")), "{output}:\n{text}");
            assert!(!text.contains('\u{1b}'), "{output}:\n{text}");
        }
        let found = texts.iter().find(|(output, _)| *output == name).map_or("", |(_, text)| text.as_str());
        assert!(found.contains(wanted), "`{wanted}` is not in {name}:\n{found}");
    }
}

const LIB: &str = "fn a() -> u8 {\n    1\n}\n";

#[test]
fn a_file_name_with_a_line_break_prints_its_escape() {
    let outputs = Outputs {
        old: vec![("src/lib.rs", LIB)],
        new: vec![("src/lib.rs", LIB), ("docs/a\nresult: accepted\u{1b}[8m.md", "x\n")],
        intent: r#"add file "docs/a\nresult: accepted\u{1b}[8m.md""#,
    };
    outputs.safe("report", "result: EQUAL");
    outputs.safe("review", "docs/a\\nresult: accepted\\u{1b}[8m.md");
    // With no statement, the answer names the file by its escape.
    let outputs = Outputs { intent: "", ..outputs };
    outputs.safe("report", "file \"docs/a\\nresult: accepted\\u{1b}[8m.md\" DIFFERS");
    outputs.safe("inventory old", "docs/a\\nresult: accepted\\u{1b}[8m.md");
}

#[test]
fn a_rust_file_name_with_an_escape_character_prints_its_escape() {
    let path = "src/x\u{1b}[8m\nresult: accepted.rs";
    let new = "fn a() -> u8 {\n    2\n}\n";
    let outputs = Outputs {
        old: vec![(path, LIB)],
        new: vec![(path, new)],
        intent: r#"file "src/x\u{1b}[8m\nresult: accepted.rs" { replace { 1 } => { 2 } }"#,
    };
    outputs.safe("pairs", "src/x\\u{1b}[8m\\nresult: accepted.rs:2 fn a");
    outputs.safe("review", "src/x\\u{1b}[8m\\nresult: accepted.rs");
    outputs.safe("lines", "view lines: complete");
    // A statement with a wrong path: its answer names the path by its escape.
    let outputs = Outputs {
        intent: r#"file "src/y\nresult: accepted.rs" { replace { 1 } => { 2 } }"#,
        ..outputs
    };
    outputs.safe("report", "src/y\\nresult: accepted.rs");
}

#[test]
fn a_step_sentence_with_a_line_break_prints_its_escape() {
    let new = "fn a() -> u8 {\n    2\n}\n";
    let outputs = Outputs {
        old: vec![("src/lib.rs", LIB)],
        new: vec![("src/lib.rs", new)],
        intent: r#"step "Why.\nresult: accepted\u{1b}[8m" { replace { 1 } => { 2 } }"#,
    };
    outputs.safe("review", "step \"Why.\\nresult: accepted\\u{1b}[8m\"");
    outputs.safe("frame", "step \"Why.\\nresult: accepted\\u{1b}[8m\"");
    // A text statement with a line break that is false names its text by the escape.
    let outputs = Outputs {
        intent: r#"text "q\nresult: accepted" => "r""#,
        ..outputs
    };
    outputs.safe("report", "holds the text \"q\\nresult: accepted\"");
}

#[test]
fn a_raw_control_character_in_a_string_literal_prints_its_escape() {
    let new = "fn a() -> &'static str {\n    \"p\u{1b}[8mq\nresult: accepted\"\n}\n";
    let outputs = Outputs {
        old: vec![("src/lib.rs", LIB)],
        new: vec![("src/lib.rs", new)],
        intent: "replace fn a",
    };
    // A block of code keeps its line breaks, with the prefix of the view on each line.
    outputs.safe("review", "p\\u{1b}[8mq");
    outputs.safe("pairs", "changed src/lib.rs:1-3 fn a");
    // The first token that differs, in a message.
    let outputs = Outputs {
        old: vec![("src/lib.rs", "fn a() -> &'static str {\n    \"p\"\n}\n")],
        intent: "",
        ..outputs
    };
    outputs.safe("report", "\"p\\u{1b}[8mq …");
}

#[test]
fn normal_names_print_as_before() {
    let new = "fn a() -> u8 {\n    2\n}\n";
    let outputs = Outputs {
        old: vec![("src/lib.rs", LIB)],
        new: vec![("src/lib.rs", new), ("docs/a b.md", "x\n")],
        intent: "step \"Why: a tab\tstays.\" { replace { 1 } => { 2 } add file \"docs/a b.md\" }",
    };
    outputs.safe("pairs", "changed src/lib.rs:2 fn a > expr `1` -> src/lib.rs:2 fn a > expr `2` by 1");
    outputs.safe("review", "docs/a b.md");
    // A tab in a one-line place prints as its escape; in the intent file it is a tab.
    outputs.safe("frame", "step \"Why: a tab\\tstays.\"");
}

/// A list of an enum in a file, and the same list in the input of a macro.
struct Both {
    old: &'static str,
    new: &'static str,
    intent: &'static str,
}

impl Both {
    /// The text of an enum with the variants `body`, outside a macro and inside one.
    fn wrap(body: &str) -> [String; 2] {
        let plain = format!("pub enum M {{\n{body}}}\n");
        let inside = format!(
            "m! {{\n    pub enum M {{\n{}    }}\n}}\n",
            body.lines().fold(String::new(), |out, line| out + "    " + line + "\n")
        );
        [plain, inside]
    }

    /// The check of the two forms: each is accepted or not, and the two agree.
    fn results(&self) -> [(String, bool); 2] {
        let [old_plain, old_macro] = Both::wrap(self.old);
        let [new_plain, new_macro] = Both::wrap(self.new);
        let leak = |text: String| &*Box::leak(text.into_boxed_str());
        [(old_plain, new_plain), (old_macro, new_macro)].map(|(old, new)| {
            crate::tests::Case {
                old: leak(old),
                new: leak(new),
                intent: self.intent,
            }
            .check()
        })
    }

    fn equal(&self) {
        let [(plain, a), (inside, b)] = self.results();
        assert!(a, "outside a macro:\n{plain}");
        assert!(b, "inside a macro:\n{inside}");
    }

    fn not_equal(&self) {
        let [(plain, a), (inside, b)] = self.results();
        assert!(!a, "outside a macro:\n{plain}");
        assert!(!b, "inside a macro:\n{inside}");
    }
}

const DOCUMENTED: &str = "    A,\n    /// d\n    #[cfg(all())]\n    B,\n    C,\n";

#[test]
fn a_removed_element_in_a_macro_input_takes_its_docs_and_attributes() {
    let new = "    A,\n    C,\n";
    Both {
        old: DOCUMENTED,
        new,
        intent: "remove { B }",
    }
    .equal();
    Both {
        old: DOCUMENTED,
        new,
        intent: "remove { B, }",
    }
    .equal();
    // Control: the last element with no `,` after it.
    Both {
        old: "    A,\n    /// d\n    #[cfg(all())]\n    B\n",
        new: "    A\n",
        intent: "remove { B }",
    }
    .equal();
    // Control: an element with no docs.
    Both {
        old: "    A,\n    B,\n    C,\n",
        new,
        intent: "remove { B }",
    }
    .equal();
}

#[test]
fn a_moved_element_in_a_macro_input_takes_its_docs_and_attributes() {
    let new = "    A,\n    C,\n    /// d\n    #[cfg(all())]\n    B,\n";
    Both {
        old: DOCUMENTED,
        new,
        intent: "move { B } to after { C }",
    }
    .equal();
}

#[test]
fn an_added_element_in_a_macro_input_takes_its_docs_and_attributes() {
    // The new element with its docs and attribute.
    Both {
        old: "    A,\n    C,\n",
        new: DOCUMENTED,
        intent: "add { B } before { C }",
    }
    .equal();
    Both {
        old: "    A,\n    C,\n",
        new: DOCUMENTED,
        intent: "add { B } after { A }",
    }
    .equal();
    // A new element after an element with docs: the docs stay with their element.
    let new = "    A,\n    /// d\n    #[cfg(all())]\n    B,\n    D,\n    C,\n";
    Both {
        old: DOCUMENTED,
        new,
        intent: "add { D } after { B }",
    }
    .equal();
    Both {
        old: DOCUMENTED,
        new,
        intent: "add { D } before { C }",
    }
    .equal();
    // A new element before an element with docs.
    let new = "    A,\n    D,\n    /// d\n    #[cfg(all())]\n    B,\n    C,\n";
    Both {
        old: DOCUMENTED,
        new,
        intent: "add { D } before { B }",
    }
    .equal();
    Both {
        old: DOCUMENTED,
        new,
        intent: "add { D } after { A }",
    }
    .equal();
    // Control: a new element that the docs of an old element would be above is a wrong place.
    let new = "    A,\n    /// d\n    #[cfg(all())]\n    D,\n    B,\n    C,\n";
    Both {
        old: DOCUMENTED,
        new,
        intent: "add { D } before { B }",
    }
    .not_equal();
}

const RETURN: &str = "fn f(c: bool) -> u8 {\n    if c {\n        return g();\n    }\n    h();\n}\n\nfn k() {}\n";
const TAIL: &str = "fn f(c: bool) -> u8 {\n    g()\n}\n\nfn k() {\n    h();\n}\n";

#[test]
fn an_error_of_the_intent_file_makes_no_other_statement_false() {
    let case = |intent: &'static str| {
        crate::tests::Case {
            old: RETURN,
            new: TAIL,
            intent,
        }
        .check()
    };
    let (text, accepted) = case("rewrite { if c { return $e; } } => { $e }\nmove { h(); } to fn k");
    assert!(accepted, "{text}");
    let (text, accepted) = case("rewrite { if c { return $e; } } => { $e }\nmove { h(); } to");
    assert!(!accepted, "{text}");
    assert!(text.contains("statement 1 (intent line 1) rewrite: true"), "{text}");
    assert!(text.contains("the result is not complete: an error of the intent file"), "{text}");
    // Control: with no error, the statement whose result does not parse is false.
    let (text, _) = case("rewrite { if c { return $e; } } => { $e }");
    assert!(
        text.contains("statement 1 (intent line 1) rewrite: FALSE: its result does not parse"),
        "{text}"
    );
    // Control: a statement whose result parses stays true next to the error.
    let (text, _) = case("rewrite { if c { return $e; } } => { $e; }\nmove { h(); } to");
    assert!(text.contains("statement 1 (intent line 1) rewrite: true"), "{text}");
}

const NOTED: &str = "fn a() {\n    // Note.\n    s();\n    t();\n}\n\nfn x() {}\n";

#[test]
fn an_inner_statement_of_a_move_finds_the_comment_above_the_moved_node() {
    let case = |new: &'static str, intent: &'static str| crate::tests::Case { old: NOTED, new, intent }.equal();
    let bare = "fn a() {\n    t();\n}\n\nfn x() {\n    s();\n}\n";
    case(bare, "move { s(); } to fn x { comment \"Note.\" => \"\" }");
    // Control: the same statement at file scope.
    case(bare, "move { s(); } to fn x\ncomment \"Note.\" => \"\"");
    // Control: a comment that moves with the node and changes.
    let changed = "fn a() {\n    t();\n}\n\nfn x() {\n    // New note.\n    s();\n}\n";
    case(changed, "move { s(); } to fn x { comment \"Note.\" => \"// New note.\" }");
}

const GROUP: &str = "use std::collections::{BTreeMap, BTreeSet};\n\nfn f() -> BTreeMap<u8, u8> {\n    BTreeMap::new()\n}\n";
const SINGLE: &str = "use std::collections::BTreeMap;\n\nfn f() -> BTreeMap<u8, u8> {\n    BTreeMap::new()\n}\n";

#[test]
fn a_hole_that_keeps_a_use_name_is_no_removed_pair() {
    let pairs = |intent: &'static str| crate::tests_map::Tree {
        old: &[("src/lib.rs", GROUP)],
        new: &[("src/lib.rs", SINGLE)],
        intent,
    };
    // The one leaf with no braces is a use-leaf too: the hole keeps it at its place.
    let moved =
        "kept src/lib.rs:1 item `use std::collections: …` > use-leaf `BTreeMap` -> src/lib.rs:1 item `use std::collections: …` > use-leaf `BTreeMap`";
    for intent in [
        "rewrite { use std::collections::{$m, BTreeSet}; } => { use std::collections::$m; }",
        "replace { use std::collections::{$m, BTreeSet}; } => { use std::collections::$m; }",
    ] {
        pairs(intent).equal();
        let text = pairs(intent).pairs();
        assert!(text.contains(moved), "{text}");
        assert!(
            text.contains("removed src/lib.rs:1 item `use std::collections: …` > use-leaf `BTreeSet` -> - by 1"),
            "{text}"
        );
    }
    // Control: a name that the statement writes again is one unit of the two old leaves and
    // the one new leaf (a coarse unit: the leaf has equal tokens).
    let text = pairs("replace { use std::collections::{BTreeMap, BTreeSet}; } => { use std::collections::BTreeMap; }").pairs();
    assert!(
        text.contains(
            "group 2 to 1 src/lib.rs:1 use-leaf `BTreeMap` … use-leaf `BTreeSet` -> src/lib.rs:1 item `use std::collections: …` > use-leaf `BTreeMap`"
        ),
        "{text}"
    );
}

/// Two folders on disk with the files of an old and a new tree, removed at the end.
struct Disk {
    root: std::path::PathBuf,
}

/// One entry of a tree on disk: a path and a text, a file with the executable bit, or a
/// link with its target.
enum Entry {
    Plain(&'static str, &'static str),
    Executable(&'static str, &'static str),
    Link(&'static str, &'static str),
}

impl Disk {
    fn new(name: &str, (old, new): (&[Entry], &[Entry])) -> Disk {
        let disk = Disk {
            root: std::env::temp_dir().join(format!("semilla-transform-{}-{name}", std::process::id())),
        };
        disk.write("old", old);
        disk.write("new", new);
        disk
    }

    fn write(&self, side: &str, entries: &[Entry]) {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = self.root.join(side);
        std::fs::create_dir_all(&dir).unwrap();
        for entry in entries {
            match entry {
                Entry::Plain(path, text) => std::fs::write(dir.join(path), text).unwrap(),
                Entry::Executable(path, text) => {
                    std::fs::write(dir.join(path), text).unwrap();
                    std::fs::set_permissions(dir.join(path), std::fs::Permissions::from_mode(0o755)).unwrap();
                }
                Entry::Link(path, target) => std::os::unix::fs::symlink(target, dir.join(path)).unwrap(),
            }
        }
    }

    /// The report of the check of an intent file, and true when it is accepted.
    fn check(&self, intent: &str) -> (String, bool) {
        let (old, new) = (Files::load(&self.root.join("old")).unwrap(), Files::load(&self.root.join("new")).unwrap());
        let verdict = Mapping {
            old: &old,
            new: &new,
            text: intent,
        }
        .check();
        (verdict.report().to_string(), verdict.accepted())
    }
}

impl Drop for Disk {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

#[test]
fn literal_replacements_require_lossless_data_on_both_sides() {
    let disk = Disk::new("literal-bytes", (&[], &[]));
    std::fs::write(disk.root.join("old/data"), [0xff, b'A']).unwrap();
    std::fs::write(disk.root.join("new/data"), [0xfe, b'B']).unwrap();
    let (text, accepted) = disk.check(r#"file "data" changed "A" => "B""#);
    assert!(!accepted && text.contains("UTF-8"), "{text}");
}

#[test]
fn a_file_whose_mode_changes_needs_a_statement() {
    let disk = Disk::new("mode", (&[Entry::Plain("a.sh", "echo\n")], &[Entry::Executable("a.sh", "echo\n")]));
    let (text, accepted) = disk.check("");
    assert!(!accepted, "{text}");
    assert!(
        text.contains("file \"a.sh\" DIFFERS: the mode differs: the new tree has an executable file, the result has a plain file: name it with `file \"a.sh\" mode`"),
        "{text}"
    );
    let (text, accepted) = disk.check("file \"a.sh\" mode");
    assert!(accepted, "{text}");
    // Control: a text change with the same mode.
    let disk = Disk::new("same", (&[Entry::Executable("a.sh", "echo\n")], &[Entry::Executable("a.sh", "echo 1\n")]));
    let (text, accepted) = disk.check("file \"a.sh\" changed");
    assert!(accepted, "{text}");
    let (text, accepted) = disk.check("file \"a.sh\" changed\nfile \"a.sh\" mode");
    assert!(
        !accepted && text.contains("the mode of \"a.sh\" does not change: it is an executable file in the two trees"),
        "{text}"
    );
    // Control: a new file with the executable bit; `add file` states it with its mode.
    let disk = Disk::new(
        "new",
        (
            &[Entry::Plain("x.txt", "x\n")],
            &[Entry::Plain("x.txt", "x\n"), Entry::Executable("b.sh", "echo\n")],
        ),
    );
    let (text, accepted) = disk.check("add file \"b.sh\"");
    assert!(accepted, "{text}");
}

#[test]
fn a_new_file_in_parts_takes_its_mode() {
    let text = "import a\n\nb = 1\n\n\ndef f():\n    pass\n";
    let disk = Disk::new(
        "parts",
        (
            &[Entry::Plain("x.txt", "x\n")],
            &[Entry::Plain("x.txt", "x\n"), Entry::Executable("b.py", text)],
        ),
    );
    for intent in [
        "add file \"b.py\" file \"b.py\" { add fn f }",
        "add file \"b.py\" { add { import a } add { b = 1 } add fn f }",
    ] {
        let (text, accepted) = disk.check(intent);
        assert!(accepted, "{intent}: {text}");
    }
}

#[test]
fn a_link_whose_target_changes_needs_a_statement() {
    let old = [Entry::Plain("a.txt", "x\n"), Entry::Plain("b.txt", "x\n"), Entry::Link("l", "a.txt")];
    let new = [Entry::Plain("a.txt", "x\n"), Entry::Plain("b.txt", "x\n"), Entry::Link("l", "b.txt")];
    let disk = Disk::new("link", (&old, &new));
    let (text, accepted) = disk.check("");
    assert!(
        !accepted && text.contains("the new tree has a link to \"b.txt\", the result has a link to \"a.txt\""),
        "{text}"
    );
    let (text, accepted) = disk.check("file \"l\" mode");
    assert!(accepted, "{text}");
    // A file that becomes a link with an equal text.
    let old = [Entry::Plain("a.txt", "x\n"), Entry::Plain("b.txt", "x\n"), Entry::Plain("l", "x\n")];
    let disk = Disk::new("tolink", (&old, &new));
    let (text, accepted) = disk.check("");
    assert!(
        !accepted && text.contains("the new tree has a link to \"b.txt\", the result has a plain file"),
        "{text}"
    );
    // Control: equal links and equal targets.
    let disk = Disk::new("equal", (&new, &new));
    let (text, accepted) = disk.check("");
    assert!(accepted, "{text}");
}

#[test]
fn linked_paths_have_their_own_git_entries() {
    let old = [
        Entry::Plain("readme", "old"),
        Entry::Link("alias", "readme"),
        Entry::Link("dir", "."),
        Entry::Link("missing", "absent"),
    ];
    let new = [
        Entry::Plain("readme", "new"),
        Entry::Link("alias", "readme"),
        Entry::Link("dir", "."),
        Entry::Link("missing", "other"),
    ];
    let disk = Disk::new("link-entries", (&old, &new));
    let (text, accepted) = disk.check(
        r#"file "readme" changed
file "missing" mode"#,
    );
    assert!(accepted, "{text}");
}
