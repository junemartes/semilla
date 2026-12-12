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
