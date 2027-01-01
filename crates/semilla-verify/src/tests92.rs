//! Tests of design 92: the map of the diff, the defects and the open questions of batch 15a.

use semilla_core::{Category, EntryKind, Fact, Position};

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
    assert_eq!(compiled.section(), Some(1));
    let api = Fact {
        part: "public api".into(),
        category: Category::Rename,
        ..entry("f3", EntryKind::Rename, Vec::new(), Vec::new())
    };
    assert_eq!(api.section(), Some(1));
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
    assert_eq!(pair.section(), Some(3));
}
