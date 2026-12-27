use crate::{Files, Mapping};

fn notes(old: &[(&str, &str)], new: &[(&str, &str)], text: &str) -> String {
    let files = |items: &[(&str, &str)]| Files::from_texts(items.iter().map(|(p, t)| (p.to_string(), t.to_string())).collect());
    let old = files(old);
    let new = files(new);
    let verdict = Mapping { old: &old, new: &new, text }.check();
    assert!(verdict.accepted(), "{}", verdict.report());
    verdict.notes_text()
}

#[test]
fn the_bulk_hint_needs_one_step_and_an_exact_set_of_paths() {
    let a = r#"file "d/a.txt" changed "old" => "new""#;
    let b = r#"file "d/b.txt" changed "old" => "new""#;
    let before = &[("d/a.txt", "old"), ("d/b.txt", "old"), ("d/c.txt", "old")];
    let after = &[("d/a.txt", "new"), ("d/b.txt", "new"), ("d/c.txt", "old")];
    let text = format!("step \"Update both examples.\" {{ {a} {b} }}");
    let hint = r#"files under "d" ending ".txt""#;
    assert!(notes(&before[..2], &after[..2], &text).contains(hint));
    assert!(!notes(before, after, &text).contains(hint));
    let split = format!("step \"Update A.\" {{ {a} }} step \"Update B.\" {{ {b} }}");
    assert!(!notes(&before[..2], &after[..2], &split).contains(hint));
}

#[test]
fn a_key_must_explain_the_entire_change_to_the_manifest() {
    let path = "Cargo.toml";
    let before = "dep = { version = '1' }";
    let after = "dep = { version = '2' }";
    let check = |value: &str| {
        notes(
            &[(path, before)],
            &[(path, value)],
            &format!("file {path:?} changed {before:?} => {value:?}"),
        )
    };
    assert!(check(after).contains("dep.version"));
    assert!(!check(&format!("{after} # pinned")).contains("changed key"));
}

#[test]
fn long_literals_get_an_editorial_note() {
    let value = "new\n".repeat(100);
    let text = format!("file \"a\" changed \"old\" => {value:?}");
    assert!(notes(&[("a", "old")], &[("a", &value)], &text).contains("101 lines"));
}

#[test]
fn flag_deleted_code_in_another_file_until_the_move_is_checked() {
    let body = "def project_name(self):\n    name = self.metadata['name']\n    return name\n";
    let old = &[("manager.py", body)];
    let new = &[("manager.py", ""), ("compat.py", body)];
    let change = |op| format!("file \"manager.py\" changed {{ {op} }}\nadd file \"compat.py\"");
    let deletion = change(format!("delete {body:?}"));
    let hint = notes(old, new, &deletion);
    assert!(hint.contains("use a move") && hint.contains("compat.py"), "{hint}");
    let transfer = change(format!("move {body:?} to \"compat.py\""));
    assert!(!notes(old, new, &transfer).contains("use a move"));
    let two = &[("manager.py", ""), ("compat.py", body), ("other.py", body)];
    assert!(!notes(old, two, &format!("{deletion}\nadd file \"other.py\"")).contains("use a move"));
}

#[test]
fn step_notes_distinguish_release_notes_and_large_whole_files() {
    let note = |text| {
        notes(
            &[],
            &[("changelog.d/23.md", "Fix")],
            &format!("step {text:?} {{ add file \"changelog.d/23.md\" }}"),
        )
    };
    assert!(note("Fix the parser.").contains("only release notes"));
    assert!(!note("Announce the parser fix.").contains("only release notes"));
    let large = "item\n".repeat(100);
    let add = |title| notes(&[], &[("x", &large)], &format!("step {title:?} {{ add file \"x\" }}"));
    assert!(add("Add x.").contains("100 lines in whole files"));
    assert!(!add("Show all items. List one per line.").contains("100 lines in whole files"));
}

#[test]
fn unchecked_text_changes_get_a_note_in_ordinary_reviews() {
    assert!(notes(&[("a", "before")], &[("a", "after")], r#"file "a" changed"#).contains("checked replacement"));
}

#[test]
fn a_statement_on_the_bytes_of_a_source_file_gets_one_note_that_asks_for_its_code() {
    let hint = |path: &str, text: &str| notes(&[(path, "a = 1\nb = 2\n")], &[(path, "a = 3\nb = 4\n")], text);
    let bytes = |path: &str| format!("file {path:?} changed {{ replace \"1\" => \"3\" }}\nfile {path:?} changed \"2\" => \"4\"");
    for (path, name) in [("a.py", "Python"), ("a.js", "JavaScript"), ("a.ts", "TypeScript")] {
        let text = hint(path, &bytes(path));
        let note = format!("{path:?} is {name} code, and a statement on its bytes reads no syntax");
        assert_eq!(text.matches(&note).count(), 1, "{text}");
        let code = format!("file {path:?} {{ replace {{ 1 }} => {{ 3 }} replace {{ 2 }} => {{ 4 }} }}");
        assert!(!hint(path, &code).contains("reads no syntax"));
    }
    assert!(!hint("a.txt", &bytes("a.txt")).contains("reads no syntax"));
}
