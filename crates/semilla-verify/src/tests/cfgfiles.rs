//! The helpers of the test of a module file under a condition that is off.

use super::*;

/// The text of each fact of `report`, with its category, its compare, and its spotlight.
pub(super) fn fact_lines(report: &StepReport) -> Vec<String> {
    report
        .facts
        .iter()
        .map(|fact| {
            format!(
                "{} [{} · {}]{}",
                fact.description,
                fact.category.name(),
                fact.compare.name(),
                if fact.spotlight { " spotlight" } else { "" }
            )
        })
        .collect()
}

/// A file of the module that does not parse keeps the file fact and the spotlight.
pub(super) fn assert_broken_file_keeps_its_fact(before: &[(&str, &str)], after: [(&str, &str); 6], windows_new: &str, oracle: &UnitBodies) {
    let broken = windows_new.replace("pub fn shut(a: u32)", "pub fn shut(a: u32");
    let mut bad = after;
    bad[3] = ("src/sys/windows.rs", broken.as_str());
    let report = run_units(before, &bad, oracle, &[]);
    let fact = report
        .facts
        .iter()
        .find(|fact| fact.description.starts_with("src/sys/windows.rs: changed"))
        .unwrap_or_else(|| panic!("{report:#?}"));
    assert_eq!(fact.category, Category::File);
    assert!(
        fact.spotlight
            && fact
                .spotlight_why
                .as_deref()
                .unwrap_or("")
                .starts_with("Semilla cannot parse this file: "),
        "{fact:#?}"
    );
    // No item of the file shows as removed.
    assert!(!report.facts.iter().any(|fact| fact.description.contains("demo::sys#1")), "{report:#?}");
}
