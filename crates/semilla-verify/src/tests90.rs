//! Tests of design 90: the map of the diff (batch 15a).

use semilla_core::{AstEntry, AstMap, AstState, Category, EntryKind, Fact, StepReport};
use semilla_report::views;

use super::*;

fn fact(id: &str, kind: Option<EntryKind>, nodes: Vec<usize>, item: &str) -> Fact {
    Fact {
        id: id.into(),
        kind,
        nodes,
        check: if kind.is_some() { "R90.2-1, equal MIR".into() } else { String::new() },
        at: Some(semilla_core::Anchor::item(item)),
        description: format!("the fact {id}"),
        category: Category::Semantics,
        ..Default::default()
    }
}

fn map(count: usize, entries: &[&str]) -> AstMap {
    let entry = |id: &&str| AstEntry {
        change: "changed".into(),
        node: "expression".into(),
        at: "demo::f".into(),
        place: "src/lib.rs:1".into(),
        state: AstState::Semilla,
        by: String::new(),
        rule: "R90.2-1".into(),
        before: String::new(),
        after: String::new(),
        template: String::new(),
        kind: Some(EntryKind::SameCode),
        syntax_only: false,
        entry: id.to_string(),
    };
    AstMap {
        nodes: count,
        entries: entries.iter().map(entry).collect(),
        ..Default::default()
    }
}

// rule+ R90.7-1 R90.7-2
// rule- R90.7-1 R90.7-2
#[test]
fn the_properties_of_the_map_find_a_node_in_two_entries_and_an_entry_with_no_check() {
    let facts = vec![
        fact("f1", Some(EntryKind::SameCode), vec![1], "demo::f"),
        fact("f2", Some(EntryKind::Replace), vec![2], "demo::g"),
    ];
    assert_eq!(diffmap::problems(&map(2, &["f1", "f2"]), &facts), [] as [std::string::String; 0]);
    let twice = vec![
        fact("f1", Some(EntryKind::SameCode), vec![1, 2], "demo::f"),
        fact("f2", Some(EntryKind::Replace), vec![2], "demo::g"),
    ];
    assert!(
        diffmap::problems(&map(2, &["f1", "f2"]), &twice)
            .iter()
            .any(|problem| problem.contains("n2 is in two entries"))
    );
    let unchecked = vec![
        fact("f1", None, vec![1], "demo::f"),
        fact("f2", Some(EntryKind::Replace), vec![2], "demo::g"),
    ];
    assert!(
        diffmap::problems(&map(2, &["f1", "f2"]), &unchecked)
            .iter()
            .any(|problem| problem.contains("f1 has no kind or no check"))
    );
}

// rule+ R90.5-1 R90.5-3
// rule- R90.5-1 R90.5-3
#[test]
fn the_one_list_has_the_real_edits_first_grouped_by_item_and_the_coverage_line() {
    let mut real = fact("f1", Some(EntryKind::Replace), vec![2], "demo::g");
    real.check = "R90.2-2, 1 changed MIR element".into();
    real.not_stated = true;
    let same = fact("f2", Some(EntryKind::SameCode), vec![1], "demo::f");
    let report = StepReport {
        step: 0,
        intent: "test".into(),
        facts: vec![same.clone(), real.clone()],
        ast: Some(map(2, &["f2", "f1"])),
        ..Default::default()
    };
    let text = views::text_report(std::slice::from_ref(&report));
    let at = |needle: &str| text.find(needle).unwrap_or_else(|| panic!("no `{needle}` in:\n{text}"));
    assert!(
        at("changed nodes: 2 in 2 entries; 1 real edits (0 stated by the agent); 0 not mapped") < at("  real edits:"),
        "{text}"
    );
    assert!(
        at("  real edits:") < at("  item `demo::g`:")
            && at("  item `demo::g`:") < at("◆ f1 replace (Semilla; R90.2-2, 1 changed MIR element): the fact f1")
            && at("◆ f1 replace") < at("  transformations:")
            && at("  transformations:") < at("◆ f2 same code (Semilla; R90.2-1, equal MIR)"),
        "{text}"
    );
    // [R92.5-1] The line below the entry has the mark and the statement that states it.
    // [R130-17] An item states its edit with a form: the line names no option `--change`.
    assert!(
        text.contains(&format!("\n      not stated; to state it: {}\n", semilla_core::report::EDIT_FORM)) && !text.contains("--change"),
        "{text}"
    );
    // A record of an earlier version (no kind) keeps the groups and the line of today.
    let mut old_map = map(1, &["f1"]);
    old_map.entries[0].kind = None;
    let old = StepReport {
        facts: vec![fact("f1", None, Vec::new(), "demo::f")],
        ast: Some(old_map),
        ..report
    };
    let text = views::text_report(std::slice::from_ref(&old));
    assert!(
        text.contains("other facts, filled in by Semilla:") && !text.contains("real edits:") && !text.contains("changed nodes:"),
        "{text}"
    );
}
