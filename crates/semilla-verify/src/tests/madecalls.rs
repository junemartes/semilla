//! The scenarios of the test of a body that a macro call makes.

use super::*;

/// A test module with a macro that makes one test function for each call.
const BASE: &str = "pub fn snake(text: &str) -> String {\n    text.to_lowercase()\n}\n#[cfg(test)]\nmod tests {\n    macro_rules! t {\n        ($t:ident : $a:expr => $b:expr) => {\n            #[test]\n            fn $t() {\n                assert_eq!(super::snake($a), $b)\n            }\n        };\n    }\n\n    t!(test1: \"A\" => \"a\");\n    t!(test2: \"B\" => \"b\");\n}\n";

/// The full paths of the test functions `list`.
fn names(list: &[&str]) -> BTreeSet<String> {
    list.iter().map(|name| format!("demo::tests::{name}")).collect::<BTreeSet<String>>()
}

/// The body `name` from a macro. Its span is in the definition of the macro.
fn made(name: &str, status: BodyStatus) -> BodyComparison {
    body(&format!("demo::tests::{name}"), "src/lib.rs", 9, status)
}

/// The compiler data: each call `t!(testN: …)` makes the test function `testN`.
fn data(source: &str) -> crate::made::Made {
    let mut calls: Vec<(String, String, String)> = Vec::new();
    for n in 1..=3 {
        calls.push((
            format!("t!(test{n}:"),
            format!("#[test] fn test{n}() {{ }}"),
            format!("demo::tests::test{n}"),
        ));
    }
    let closures: Vec<String> = calls.iter().map(|call| format!("{}::{{closure#0}}", call.2)).collect();
    let items: Vec<[(&str, bool); 1]> = calls.iter().map(|call| [(call.1.as_str(), false)]).collect();
    let bodies: Vec<[&str; 2]> = calls
        .iter()
        .zip(&closures)
        .map(|(call, closure)| [call.2.as_str(), closure.as_str()])
        .collect();
    let list: Vec<MadeCall> = calls
        .iter()
        .enumerate()
        .map(|(index, call)| (call.0.as_str(), "tests", &items[index][..], &bodies[index][..]))
        .collect();
    made_data(source, &list)
}

/// The compiler data of the two sides.
fn both(before: &str, after: &str) -> [crate::made::Made; 2] {
    [data(before), data(after)]
}

/// A new call and a removed call: the fact of the call lists the body, with no spotlight.
pub(super) fn a_new_or_a_removed_call() {
    // 1. A new call: the fact of the call lists the body. No spotlight.
    let after = BASE.replace(
        "    t!(test2: \"B\" => \"b\");\n",
        "    t!(test2: \"B\" => \"b\");\n    t!(test3: \"C\" => \"c\");\n",
    );
    let oracle = MacroBodies(
        vec![made("test3", BodyStatus::AfterOnly), made("test3::{closure#0}", BodyStatus::AfterOnly)],
        [names(&["test1", "test2"]), names(&["test1", "test2", "test3"])],
        Some(both(BASE, &after)),
    );
    let report = run_derived_with(BASE, &after, &oracle);
    assert_eq!(
        descriptions(&report),
        ["added macro call `t!(test3: \"C\" => \"c\")` (makes: `test3`)"],
        "{report:#?}"
    );
    assert!(
        report.accepted() && !report.facts[0].spotlight && report.facts[0].compare == Compare::CodeDifferent,
        "{report:#?}"
    );
    assert_eq!(report.facts[0].affected, ["demo::tests::test3", "demo::tests::test3::{closure#0}"]);
    // A removed call: the same rule.
    let oracle = MacroBodies(
        vec![made("test3", BodyStatus::BeforeOnly), made("test3::{closure#0}", BodyStatus::BeforeOnly)],
        [names(&["test1", "test2", "test3"]), names(&["test1", "test2"])],
        Some(both(&after, BASE)),
    );
    let report = run_derived_with(&after, BASE, &oracle);
    assert_eq!(
        descriptions(&report),
        ["removed macro call `t!(test3: \"C\" => \"c\")` (made: `test3`)"],
        "{report:#?}"
    );
    assert!(report.accepted() && report.facts.iter().all(|fact| !fact.spotlight), "{report:#?}");
}

/// A changed call covers its body, and a new module with new calls needs no reason.
pub(super) fn a_changed_call_or_a_new_module() {
    // 2. A changed call: the fact of the call covers the body.
    let oracle = MacroBodies(
        vec![made("test2", different(false))],
        [names(&["test1", "test2"]), names(&["test1", "test2"])],
        Some(both(BASE, BASE)),
    );
    let report = run_derived_with(BASE, &BASE.replace("\"B\" => \"b\"", "\"B\" => \"c\""), &oracle);
    assert_eq!(report.facts.len(), 1, "{report:#?}");
    assert_eq!(
        report.facts[0].description,
        "changed macro call `t!(test2: \"B\" => \"b\")` → `t!(test2: \"B\" => \"c\")` (makes: `test2`)"
    );
    assert!(
        report.accepted() && !report.facts[0].spotlight && report.facts[0].affected == ["demo::tests::test2"],
        "{report:#?}"
    );
    assert!(report.facts[0].description.ends_with("(makes: `test2`)"), "{report:#?}");
    // A new module with a new macro and new calls needs no reason.
    let (head, module) = BASE.split_at(BASE.find("#[cfg(test)]").unwrap());
    let oracle = MacroBodies(
        vec![made("test1", BodyStatus::AfterOnly), made("test2", BodyStatus::AfterOnly)],
        [BTreeSet::new(), names(&["test1", "test2"])],
        Some(both(head, BASE)),
    );
    let report = run_derived_with(head, &format!("{head}{module}"), &oracle);
    assert!(report.accepted() && report.facts.iter().all(|fact| !fact.spotlight), "{report:#?}");
    assert!(!descriptions(&report).iter().any(|text| text.contains("does not see")), "{report:#?}");
}

/// A changed definition is one fact with one spotlight, and one reason is sufficient.
pub(super) fn a_changed_definition() {
    // 3. A changed definition: one fact and one spotlight. The text names the lost tests.
    let after = BASE.replace("            #[test]\n", "");
    let oracle = MacroBodies(
        vec![
            body("demo::tests::test1", "src/lib.rs", 8, different(true)),
            body("demo::tests::test2", "src/lib.rs", 8, different(true)),
        ],
        [names(&["test1", "test2"]), BTreeSet::new()],
        Some(both(BASE, &after)),
    );
    let report = run_derived_with(BASE, &after, &oracle);
    assert_eq!(report.facts.len(), 1, "{report:#?}");
    let fact = &report.facts[0];
    assert!(
        report.open_spotlight() && fact.spotlight && fact.description.starts_with("changed macro `t`: "),
        "{report:#?}"
    );
    assert_eq!(
        fact.spotlight_why.as_deref(),
        Some(
            "a changed macro: the MIR of 2 bodies that the macro makes changed with no edit of the text of a call; 2 test(s) no longer exist: `test1`, `test2`"
        ),
        "{fact:#?}"
    );
    // One reason with the key of the macro is sufficient.
    let (_d1, old) = load(BASE);
    let (_d2, new) = load(&after);
    let mut step = step(Vec::new());
    step.reasons.insert(fact.reason_place(), "the tests go to a different runner".into());
    let report = crate::verify_step_with(
        &StepInput {
            step: &step,
            before: &old,
            after: &new,
        },
        &oracle,
        &NoOracle,
        true,
    )
    .report;
    assert!(report.accepted() && report.facts.len() == 1, "{report:#?}");
}

/// A body with no macro call that has a fact is a fact with a spotlight.
pub(super) fn a_body_with_no_call() {
    // A body with no macro call that has a fact keeps the old rule: a fact with a spotlight.
    let oracle = MacroBodies(
        vec![made("test9", BodyStatus::AfterOnly)],
        [names(&["test1", "test2"]), names(&["test1", "test2"])],
        Some(both(BASE, BASE)),
    );
    let report = run_derived_with(BASE, &BASE.replace("text.to_lowercase()", "text.to_uppercase()"), &oracle);
    assert!(
        report.open_spotlight()
            && descriptions(&report)
                .iter()
                .any(|text| text.starts_with("code that Semilla does not see: `demo::tests::test9`")),
        "{report:#?}"
    );
}
