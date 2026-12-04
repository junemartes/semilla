//! Tests of design 92: the map of the diff, the defects and the open questions of batch 15a.

use std::cell::Cell;

use semilla_core::report::{ENTRY_SECTIONS, NO_EDIT_SECTION};
use semilla_core::{AgentFacts, AstState, Category, EntryKind, Fact, Gap, NodeMir, Position, Step, StepReport};
use semilla_syntax::Workspace;

use super::*;

const MANIFEST: &str = "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n";

/// Loads a crate `demo` with one file `src/lib.rs`.
fn load(text: &str) -> (tempfile::TempDir, Workspace) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("Cargo.toml"), MANIFEST).unwrap();
    std::fs::create_dir_all(dir.path().join("src")).unwrap();
    std::fs::write(dir.path().join("src/lib.rs"), text).unwrap();
    let ws = Workspace::load_for_tests(dir.path()).unwrap();
    (dir, ws)
}

fn step(agent: AgentFacts) -> Step {
    Step {
        index: 0,
        intent: "test".into(),
        claims: Vec::new(),
        tree_before: "a".into(),
        tree_after: "b".into(),
        reasons: BTreeMap::default(),
        syntax_only: true,
        build_check: None,
        agent,
        tags: Vec::new(),
        configurations: None,
    }
}

/// A body oracle with no body that counts the runs of the body compare: one for each run of the
/// core check of a step.
#[derive(Default)]
struct Counting(Cell<usize>);

impl BodyOracle for Counting {
    type Store = crate::NoStore;

    fn compare(&self, _: &Step, _: &BTreeMap<String, String>, _: &[String]) -> anyhow::Result<Vec<BodyComparison>> {
        self.0.set(self.0.get() + 1);
        Ok(Vec::new())
    }
}

/// The outcome of a step of the syntax-only check, the two trees, and the count of the core
/// checks.
fn run(before: &str, after: &str, agent: AgentFacts) -> (StepOutcome, [Workspace; 2], usize, [tempfile::TempDir; 2]) {
    let (d1, old) = load(before);
    let (d2, new) = load(after);
    let step = step(agent);
    let counting = Counting::default();
    let outcome = verify_step_with(
        &StepInput {
            step: &step,
            before: &old,
            after: &new,
        },
        &counting,
        &NoOracle,
        true,
    );
    let runs = counting.0.get();
    (outcome, [old, new], runs, [d1, d2])
}

fn texts(report: &StepReport) -> Vec<String> {
    report.facts.iter().map(|fact| fact.description.clone()).collect()
}

// rule+ R92.1-1
// rule- R92.1-1
#[test]
fn a_tie_of_the_one_map_gives_no_pair_and_a_use_that_follows_a_pair_decides_it() {
    let old = "pub fn one(x: u32) -> u32 {\n    x + 1\n}\n";
    let new = "pub fn uno(x: u32) -> u32 {\n    x + 1\n}\npub fn eins(x: u32) -> u32 {\n    x + 1\n}\n";
    let (tie, ..) = run(old, new, AgentFacts::default());
    assert!(
        !texts(&tie.report).iter().any(|text| text.starts_with("renamed ")),
        "{:#?}",
        texts(&tie.report)
    );
    assert!(
        tie.report
            .notes
            .iter()
            .any(|note| note.starts_with("`demo::one` → `demo::eins`, `demo::one` → `demo::uno` show(s) as removed and added: a tie of the one map")),
        "{:#?}",
        tie.report.notes
    );
    // The source order never decides: the other order of the two new items gives no pair too.
    let (other, ..) = run(
        old,
        "pub fn eins(x: u32) -> u32 {\n    x + 1\n}\npub fn uno(x: u32) -> u32 {\n    x + 1\n}\n",
        AgentFacts::default(),
    );
    assert!(
        !texts(&other.report).iter().any(|text| text.starts_with("renamed ")),
        "{:#?}",
        texts(&other.report)
    );
    // Negative: a use that follows one pair is an anchor: one pair, no tie.
    let used = |text: &str, name: &str| format!("{text}pub fn two(x: u32) -> u32 {{\n    {name}(x) * 2\n}}\n");
    let (anchored, ..) = run(&used(old, "one"), &used(new, "uno"), AgentFacts::default());
    assert!(
        texts(&anchored.report).contains(&"renamed `demo::one` → `demo::uno`".to_string()),
        "{:#?}",
        texts(&anchored.report)
    );
    assert!(
        !anchored.report.notes.iter().any(|note| note.contains("a tie of the one map")),
        "{:#?}",
        anchored.report.notes
    );
}

const MOVES: (&str, &str) = (
    "pub mod a {\n    pub fn far(x: u32) -> u32 {\n        x + 7\n    }\n}\npub fn keep(x: u32) -> u32 {\n    x * 3\n}\n",
    "pub mod a {}\n#[cfg(not(test))]\npub mod b {\n    pub fn far(x: u32) -> u32 {\n        x + 7\n    }\n}\npub fn hold(x: u32) -> u32 {\n    x * 3\n}\n",
);

// rule+ R92.2-2
// rule- R92.2-2
#[test]
fn a_pair_that_does_not_pass_its_check_changes_no_other_pair() {
    let (outcome, ..) = run(MOVES.0, MOVES.1, AgentFacts::default());
    let texts = texts(&outcome.report);
    // The rename passes: the move that changes the `cfg` conditions on its path does not stop it.
    assert!(texts.contains(&"renamed `demo::keep` → `demo::hold`".to_string()), "{texts:#?}");
    // Design 104 (R104.1-2): the move with a new `cfg` gate is a pair now; the gate is an entry
    // inside it, and it changes no other pair.
    assert!(
        texts.iter().any(|text| text.starts_with("moved `demo::a::far` → `demo::b::far`")),
        "{texts:#?}"
    );
    // With the same conditions on the path, the move passes too.
    let (same, ..) = run(MOVES.0, &MOVES.1.replace("#[cfg(not(test))]\n", ""), AgentFacts::default());
    assert!(
        texts_of(&same.report, "moved `demo::a::far` → `demo::b::far`"),
        "{:#?}",
        same.report.facts
    );
}

fn texts_of(report: &StepReport, start: &str) -> bool {
    report.facts.iter().any(|fact| fact.description.starts_with(start))
}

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

/// The outcome of a syntax-only step with the MIR evidence of its nodes, and the facts after
/// the shape of the entries, then the fields of the one fact (`diffmap::entries`): the kind and
/// the check with the labels of pass B.
fn labeled(before: &str, after: &str, evidence: &impl Fn(usize) -> NodeMir) -> StepOutcome {
    let (mut outcome, trees, _, _dirs) = run(before, after, AgentFacts::default());
    let indices: Vec<usize> = outcome
        .edits
        .iter()
        .enumerate()
        .filter(|(_, edit)| crate::edits::is_node(edit))
        .map(|(index, _)| index)
        .collect();
    for (place, index) in indices.iter().enumerate() {
        outcome.report.node_mir.insert(*index, evidence(place));
    }
    let mut map = outcome.report.ast.clone().unwrap();
    diffmap::shape(&mut outcome, [&trees[0], &trees[1]], &mut map, &indices);
    outcome.report.ast = Some(map);
    diffmap::entries(&mut outcome, [&trees[0], &trees[1]]);
    outcome
}

/// The facts of two changed nodes in two functions after the shape and the fields of the one
/// fact, with a join of a transformation from the second node to the first, and with the two
/// nodes stated or not.
fn joined(stated: bool) -> StepOutcome {
    let old = "pub fn a(x: u32) -> u32 {\n    x + 2\n}\npub fn b(x: u32) -> u32 {\n    x * 5\n}\n";
    let new = old.replace("x + 2", "x + 3").replace("x * 5", "x * 6");
    let (mut outcome, trees, _, _dirs) = run(old, &new, AgentFacts::default());
    let indices: Vec<usize> = outcome
        .edits
        .iter()
        .enumerate()
        .filter(|(_, edit)| crate::edits::is_node(edit))
        .map(|(index, _)| index)
        .collect();
    assert_eq!((indices.len(), outcome.report.facts.len()), (2, 2), "{:#?}", outcome.report.facts);
    for index in &indices {
        let kind = crate::diffmap::NodeKind {
            kind: EntryKind::Extract,
            syntax_only: false,
            rule: "R94.1-1",
            check: "a part of the extract".into(),
            order: None,
        };
        if stated {
            outcome.transforms.take(*index, kind);
        } else {
            outcome.transforms.nodes.insert(*index, kind);
        }
    }
    outcome.transforms.joins.push((indices[1], indices[0]));
    let mut map = outcome.report.ast.clone().unwrap();
    diffmap::shape(&mut outcome, [&trees[0], &trees[1]], &mut map, &indices);
    outcome.report.ast = Some(map);
    diffmap::entries(&mut outcome, [&trees[0], &trees[1]]);
    outcome
}
