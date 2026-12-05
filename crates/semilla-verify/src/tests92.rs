//! Tests of design 92: the map of the diff, the defects and the open questions of batch 15a.

use semilla_core::report::{ENTRY_SECTIONS, NO_EDIT_SECTION};
use semilla_core::{Category, EntryKind, Fact, Gap, Position, StepReport};

/// A fact of the one list with a kind, nodes, and lines.
fn entry(id: &str, kind: EntryKind, nodes: Vec<usize>, positions: Vec<Position>) -> Fact {
    Fact {
        id: id.into(),
        at: Some(semilla_core::Anchor::item("demo::f")),
        kind: Some(kind),
        nodes,
        positions,
        check: "R90.2-2, a check".into(),
        category: Category::Semantics,
        ..Default::default()
    }
}

fn line(file: &str) -> Position {
    Position {
        file: file.into(),
        old: false,
        start: 1,
        end: 1,
    }
}

// rule+ R92.4-1
// rule- R92.4-1
#[test]
fn an_entry_with_no_node_and_no_changed_line_is_in_its_own_section_and_no_real_edit() {
    let compiled = Fact {
        part: "indirect change".into(),
        ..entry("f2", EntryKind::Replace, Vec::new(), Vec::new())
    };
    assert!(compiled.no_edit() && !compiled.counts_as_real());
    assert_eq!(compiled.section().map(|at| ENTRY_SECTIONS[at]), Some(NO_EDIT_SECTION));
    let api = Fact {
        part: "public api".into(),
        category: Category::Rename,
        ..entry("f3", EntryKind::Rename, Vec::new(), Vec::new())
    };
    assert_eq!(api.section().map(|at| ENTRY_SECTIONS[at]), Some(NO_EDIT_SECTION));
    // Negative: a node, a changed line, a file edit, and the fact of a pair are no such entry.
    for fact in [
        entry("f1", EntryKind::Replace, vec![1], Vec::new()),
        entry("f4", EntryKind::Replace, Vec::new(), vec![line("src/lib.rs")]),
        Fact {
            at: None,
            file: Some("notes.txt".into()),
            ..entry("f5", EntryKind::Replace, Vec::new(), Vec::new())
        },
    ] {
        assert!(!fact.no_edit() && fact.counts_as_real(), "{fact:#?}");
        assert_eq!(fact.section(), Some(0));
    }
    let pair = Fact {
        part: "identity".into(),
        ..entry("f6", EntryKind::Rename, Vec::new(), Vec::new())
    };
    assert_eq!(pair.section().map(|at| ENTRY_SECTIONS[at]), Some("transformations"));
    // The coverage line counts no such entry as a real edit.
    let map = semilla_core::AstMap {
        nodes: 1,
        ..Default::default()
    };
    let line = semilla_core::report::map_coverage_line(&map, &[entry("f1", EntryKind::Replace, vec![1], Vec::new()), compiled], None);
    assert_eq!(line, "changed nodes: 1 in 2 entries; 1 real edits (1 stated by the agent); 0 not mapped");
}

// rule+ R92.5-1
// rule- R92.5-1
#[test]
fn an_entry_that_no_statement_names_has_a_line_with_the_statement_that_states_it() {
    let mut open = entry("f1", EntryKind::Replace, vec![1], vec![line("src/lib.rs")]);
    open.not_stated = true;
    let mut grouped = entry("f2", EntryKind::Replace, vec![2], Vec::new());
    grouped.not_stated = true;
    let gap = Gap {
        text: "`$a.total` => `$a.total()`".into(),
        places: vec!["demo::a/tail".into(), "demo::b/tail".into()],
        items: vec!["demo::a".into(), "demo::b".into()],
        facts: vec!["f2".into()],
        option: "--same 'rewrite $a.total => $a.total()'".into(),
        ..Default::default()
    };
    let report = StepReport {
        facts: vec![open.clone(), grouped.clone()],
        gaps: vec![gap],
        ..Default::default()
    };
    assert_eq!(
        report.not_stated_line(&open).as_deref(),
        Some(format!("not stated (src/lib.rs:1); to state it: {}", semilla_core::report::EDIT_FORM).as_str())
    );
    assert_eq!(
        report.not_stated_line(&grouped).as_deref(),
        Some("not stated; to state it: --same 'rewrite $a.total => $a.total()' (one statement for 2 places: f2)")
    );
    // Negative: a stated entry, and an entry of an earlier version (no kind), have no line.
    let stated = entry("f3", EntryKind::Replace, vec![3], Vec::new());
    assert_eq!(report.not_stated_line(&stated), None);
    let old = Fact {
        kind: None,
        not_stated: true,
        ..open
    };
    assert_eq!(report.not_stated_line(&old), None);
}
