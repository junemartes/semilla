use semilla_core::EntryKind;
use semilla_syntax::{Edit, EditKind, Workspace};

use super::{Context, RULE_CONTROL};
use crate::diffmap::{NodeKind, RULE_ADD, RULE_SAME};

/// The edits of the syntax diff of two texts of `src/lib.rs`.
fn edits(before: &str, after: &str) -> Vec<Edit> {
    let load = |text: &str| {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("Cargo.toml"), "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n").unwrap();
        std::fs::create_dir_all(dir.path().join("src")).unwrap();
        std::fs::write(dir.path().join("src/lib.rs"), text).unwrap();
        Workspace::load_for_tests(dir.path()).unwrap()
    };
    semilla_syntax::diff::diff(&load(before), &load(after), &semilla_syntax::Renames::default())
}

/// The kind of the first edit of `kind` after the rules of design 111, for a node with equal MIR.
fn kind_of(edits: &[Edit], kind: EditKind) -> NodeKind {
    let edit = edits.iter().find(|edit| edit.kind == kind).expect("an edit of the kind");
    let same = NodeKind::new(EntryKind::SameCode, false, RULE_SAME, "equal MIR".into());
    Context { edits }.kind(edit, same)
}

#[test]
fn a_node_with_equal_mir_and_a_new_control_dependence_is_a_move_and_not_same_code() {
    // Into a new branch: the chain of the enclosing nodes changes.
    let into = edits(
        "pub fn f(v: &mut Vec<u32>, w: u32) {\n    v.push(1);\n    v.push(2);\n}\n",
        "pub fn f(v: &mut Vec<u32>, w: u32) {\n    v.push(1);\n    if w > 0 {\n        v.push(2);\n    }\n}\n",
    );
    let found = kind_of(&into, EditKind::Moved);
    assert_eq!((found.kind, found.rule), (EntryKind::Move, RULE_CONTROL), "{found:?}");
    assert!(found.check.contains("to the block `demo::f/S1/then`"), "{found:?}");
    // The same block, and an edit of the condition of the enclosing branch: a guard changes.
    let mut guarded = edits(
        "pub fn f(v: &mut Vec<u32>, w: u32) {\n    if w > 0 {\n        v.push(1);\n    }\n}\n",
        "pub fn f(v: &mut Vec<u32>, w: u32) {\n    if w > 1 {\n        v.push(1);\n    }\n}\n",
    );
    let mut moved = guarded
        .iter()
        .find(|edit| matches!(edit.kind, EditKind::Replaced | EditKind::Modified))
        .expect("the changed condition")
        .clone();
    moved.kind = EditKind::Moved;
    moved.before = Some("demo::f/S0/then/S0".parse().unwrap());
    moved.after = Some("demo::f/S0/then/S1".parse().unwrap());
    guarded.push(moved);
    let found = kind_of(&guarded, EditKind::Moved);
    assert_eq!((found.kind, found.rule), (EntryKind::Move, RULE_CONTROL), "{found:?}");
    assert!(found.check.contains("an edit at `demo::f/S0/cond"), "{found:?}");
}

#[test]
fn a_node_that_keeps_its_block_and_its_guards_keeps_same_code() {
    // The same block; the other edit is in the other branch, not in a head of the branch.
    let mut other = edits(
        "pub fn f(v: &mut Vec<u32>, w: u32) {\n    if w > 0 {\n        v.push(1);\n    } else {\n        v.push(2);\n    }\n}\n",
        "pub fn f(v: &mut Vec<u32>, w: u32) {\n    if w > 0 {\n        v.push(1);\n    } else {\n        v.push(3);\n    }\n}\n",
    );
    let mut moved = other.first().expect("the changed literal").clone();
    moved.kind = EditKind::Moved;
    moved.before = Some("demo::f/S0/then/S0".parse().unwrap());
    moved.after = Some("demo::f/S0/then/S1".parse().unwrap());
    other.push(moved);
    let found = kind_of(&other, EditKind::Moved);
    assert_eq!(found.kind, EntryKind::SameCode, "{found:?}");
}

#[test]
fn an_added_or_a_removed_node_with_no_element_of_its_own_is_never_same_code() {
    let added = edits(
        "pub fn f(x: u32) -> u32 {\n    x.rotate_left(16)\n}\n",
        "pub fn f(x: u32) -> u32 {\n    const R: u32 = 20;\n    x.rotate_left(R)\n}\n",
    );
    let found = kind_of(&added, EditKind::Inserted);
    assert_eq!(
        (found.kind, found.syntax_only, found.rule),
        (EntryKind::Add, false, RULE_ADD),
        "{found:?}"
    );
    let removed = edits(
        "pub fn f(x: u32) -> u32 {\n    const R: u32 = 20;\n    x.rotate_left(R)\n}\n",
        "pub fn f(x: u32) -> u32 {\n    x.rotate_left(16)\n}\n",
    );
    let found = kind_of(&removed, EditKind::Deleted);
    assert_eq!((found.kind, found.rule), (EntryKind::Delete, RULE_ADD), "{found:?}");
}

#[test]
fn a_moved_node_with_a_new_control_dependence_is_the_same_move_with_and_with_no_compiled_code() {
    let into = edits(
        "pub fn f(v: &mut Vec<u32>, w: u32) {\n    v.push(1);\n    v.push(2);\n}\n",
        "pub fn f(v: &mut Vec<u32>, w: u32) {\n    v.push(1);\n    if w > 0 {\n        v.push(2);\n    }\n}\n",
    );
    let edit = into.iter().find(|edit| edit.kind == EditKind::Moved).expect("a moved node");
    // The kind of the syntax (no MIR element) and the kind of a node with no unique owner.
    let kinds = [
        NodeKind::new(EntryKind::Move, true, crate::diffmap::RULE_SYNTAX, "no MIR element; the matcher".into()),
        NodeKind::new(
            EntryKind::Move,
            false,
            super::RULE_NO_UNIQUE_OWNER,
            "the kind of the edit by the syntax".into(),
        ),
    ]
    .map(|found| Context { edits: &into }.kind(edit, found));
    assert!(
        kinds
            .iter()
            .all(|found| (found.kind, found.syntax_only, found.rule) == (EntryKind::Move, false, RULE_CONTROL)),
        "{kinds:?}"
    );
    assert!(
        kinds[0].check.starts_with("equal tokens of the node, and its control dependence changes"),
        "{kinds:?}"
    );
    // A move in the same block with the same guards keeps the kind of the syntax.
    let order = edits(
        "pub fn f(v: &mut Vec<u32>) {\n    v.push(1);\n    v.push(2);\n}\n",
        "pub fn f(v: &mut Vec<u32>) {\n    v.push(2);\n    v.push(1);\n}\n",
    );
    let syntax = NodeKind::new(EntryKind::Move, true, crate::diffmap::RULE_SYNTAX, "no MIR element; the matcher".into());
    if let Some(edit) = order.iter().find(|edit| edit.kind == EditKind::Moved) {
        assert_eq!(Context { edits: &order }.kind(edit, syntax.clone()), syntax);
    }
}
