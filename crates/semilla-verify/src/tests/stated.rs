//! The scenarios of the test of a stated rename as a candidate of the rename rule.

use super::*;

/// The five stated pairs of the items of `MANY`.
const NAMES: [(&str, &str); 5] = [("one", "uno"), ("two", "dos"), ("three", "tres"), ("four", "cuatro"), ("five", "cinco")];

/// `MANY` with the five renames of `NAMES` and one edit that is not a rename.
fn five_renames() -> String {
    let names = NAMES;
    names
        .iter()
        .fold(MANY.to_string(), |text, (old, new)| text.replace(&format!("{old}("), &format!("{new}(")))
        .replace("k * 2", "k * 3")
}

/// The fact lines of `report` in sorted order.
fn sorted(report: &StepReport) -> Vec<String> {
    let mut lines = fact_lines(report);
    lines.sort();
    lines
}

/// Five stated pairs above the limit of the search pass the check, and one stated pair is
/// sufficient for the search.
pub(super) fn five_stated_pairs() {
    // The compiler: each item is public.
    let run_agent = run_agent_compiled;
    let names = NAMES;
    let after = five_renames();
    // Five items of one kind in one owner are above the limit of the search: no rename.
    let plain = run_agent(MANY, &after, &[], &[]);
    assert!(
        plain.facts.iter().all(|fact| fact.category != Category::Rename),
        "{:#?}",
        fact_lines(&plain)
    );
    // The five stated pairs pass the check. Each rename fact has the origin `stated`.
    let same: Vec<String> = names.iter().map(|(old, new)| format!("rename tools::{old} tools::{new}")).collect();
    let same: Vec<&str> = same.iter().map(String::as_str).collect();
    let report = run_agent(MANY, &after, &same, &[]);
    assert!(
        report.accepted()
            && report
                .agent_facts
                .iter()
                .all(|fact| fact.holds && fact.result == "holds: Semilla derives the rename from the syntax tree"),
        "{:#?}",
        report.agent_facts
    );
    let lines = fact_lines(&report);
    for (old, new) in names {
        assert!(
            lines.contains(&format!("renamed `demo::tools::{old}` → `demo::tools::{new}` [rename]")),
            "{lines:#?}"
        );
    }
    assert!(
        report
            .facts
            .iter()
            .filter(|fact| fact.category == Category::Rename)
            .all(|fact| fact.status == "stated")
    );
    // The edit that is not a rename keeps its fact, and it is in the gap list.
    assert!(
        lines.contains(&"changed literal `2` → `3` at `demo::keep/tail/rhs` [semantics]".to_string()),
        "{lines:#?}"
    );
    assert_eq!(report.gaps.iter().map(|gap| gap.items.join(",")).collect::<Vec<_>>(), ["demo::keep"]);
    // The order of the options is not important.
    let mut reverse = same.clone();
    reverse.reverse();
    assert_eq!(fact_lines(&run_agent(MANY, &after, &reverse, &[])), lines);
    // One stated pair: the search of Semilla finds the four pairs that are left.
    let one = run_agent(MANY, &after, &same[..1], &[]);
    assert!(
        one.accepted() && sorted(&one) == sorted(&report),
        "{:#?}\n{:#?}",
        sorted(&one),
        sorted(&report)
    );
    assert_eq!(
        one.facts
            .iter()
            .filter(|fact| fact.category == Category::Rename && fact.status == "stated")
            .count(),
        2,
        "{:#?}",
        origins(&one)
    );
}

/// A site that does not follow the stated pairs keeps its own fact in the gap list.
pub(super) fn a_crossed_site_keeps_its_fact() {
    // Negative: a stated pair never makes the check weaker. A site that does not follow the
    // stated pairs keeps its own fact, and it is in the gap list.
    let fields = "pub struct Cart { pub total: u64, pub count: u64, pub a: u64, pub b: u64, pub c: u64 }\npub fn f(c: &Cart) -> u64 { c.total + c.count + c.a + c.b + c.c }\n";
    let crossed = "pub struct Cart { pub sum: u64, pub size: u64, pub x: u64, pub y: u64, pub z: u64 }\npub fn f(c: &Cart) -> u64 { c.sum + c.size + c.x + c.z + c.y }\n";
    let report = run_agent(
        fields,
        crossed,
        &[
            "rename Cart.total Cart.sum",
            "rename Cart.count Cart.size",
            "rename Cart.a Cart.x",
            "rename Cart.b Cart.y",
            "rename Cart.c Cart.z",
        ],
        &[],
    );
    let lines = fact_lines(&report);
    assert!(report.agent_facts.iter().all(|fact| fact.holds), "{:#?}", report.agent_facts);
    assert!(
        lines.contains(&"changed expression `c.b` → `c.z` at `demo::f/tail/lhs/rhs` [semantics]".to_string())
            && lines.contains(&"changed expression `c.c` → `c.y` at `demo::f/tail/rhs` [semantics]".to_string()),
        "{lines:#?}"
    );
    assert!(
        report
            .facts
            .iter()
            .filter(|fact| fact.category == Category::Semantics)
            .all(|fact| fact.status == "derived")
    );
    assert_eq!(
        report.gaps.iter().flat_map(|gap| gap.places.clone()).collect::<Vec<_>>().len(),
        2,
        "{:#?}",
        report.gaps
    );
}

/// A stated pair that does not pass is false with its cause.
pub(super) fn a_pair_that_does_not_pass() {
    let after = five_renames();
    // Negative: the new item is not in the new tree.
    let report = run_agent(MANY, &after, &["rename tools::one tools::eins"], &[]);
    let fact = agent_fact(&report, "a1");
    assert!(
        !report.accepted() && !fact.holds && fact.notes[0] == "`tools::eins` names no item of the new tree",
        "{fact:#?}"
    );
    // Negative: the old item stays in the new tree.
    let report = run_agent(MANY, &after, &["rename keep tools::uno"], &[]);
    let fact = agent_fact(&report, "a1");
    assert!(
        !fact.holds && fact.notes.iter().any(|note| note.starts_with("the stated pair is no fact: ")),
        "{fact:#?}"
    );
    assert!(
        report.facts.iter().all(|fact| fact.category != Category::Rename),
        "{:#?}",
        fact_lines(&report)
    );
    // Design 54.16, negative: Semilla derives no rename with an item of the fact. No option.
    assert!(!fact.notes.iter().any(|note| note.contains("a fact that holds")), "{fact:#?}");
    // Negative: a stated pair does not replace a pair that Semilla derives alone. Since design
    // 90 (R90.8-1) the hint comes first: its check of the form finds the cause.
    let after = MODES
        .replace("Mode::Idle", "State::Rest")
        .replace("Mode", "State")
        .replace("    Idle,", "    Rest,");
    let report = run_agent(MODES, &after, &["rename Mode::Idle State::Busy"], &[]);
    let fact = agent_fact(&report, "a1");
    assert!(
        !fact.holds
            && fact
                .notes
                .iter()
                .any(|note| note == "the stated pair is no fact: `demo::State::Busy` is the item `demo::Mode::Busy` of the old tree: the item stays"),
        "{fact:#?}"
    );
    assert!(fact_lines(&report).contains(&"renamed `demo::Mode::Idle` → `demo::State::Rest` [rename]".to_string()));
    // Design 54.16: the fact that holds is a complete option.
    assert!(
        fact.notes
            .iter()
            .any(|note| note == "a fact that holds: `--same 'rename demo::Mode::Idle demo::State::Rest'`"),
        "{fact:#?}"
    );
}
