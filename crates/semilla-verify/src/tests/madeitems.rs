//! The scenarios of the test of an item that a macro call makes.

use super::*;

/// The library with the macro `make`.
const BASE: &str = "pub struct Guard;\npub fn keep() {}\nmacro_rules! make {\n    ($($t:tt)*) => {\n        $($t)*\n    };\n}\n";

/// The test names of the two sides: no test.
fn none() -> [BTreeSet<String>; 2] {
    [BTreeSet::new(), BTreeSet::new()]
}

/// The step with one call `make! { … }` at the end of the file that makes the items of
/// `items`, with the optional reason of the call.
fn run(items: &[(&str, bool)], bodies: &[&str], reason: Option<&str>) -> StepReport {
    let after = format!(
        "{BASE}make! {{ {} }}\n",
        items
            .iter()
            .map(|item| item.0.replace("#[test] ", "#[test]\n"))
            .collect::<Vec<_>>()
            .join(" ")
    );
    let made = Some([crate::made::Made::default(), made_data(&after, &[("make! {", "", items, bodies)])]);
    // The body of `keep` is equal: the body check has data in each case.
    let mut list: Vec<BodyComparison> = bodies.iter().map(|name| body(name, "src/lib.rs", 5, BodyStatus::AfterOnly)).collect();
    list.push(body("demo::keep", "src/lib.rs", 2, equal("n0")));
    let oracle = MacroBodies(list, none(), made);
    let (_d1, old) = load(BASE);
    let (_d2, new) = load(&after);
    let mut step = step(Vec::new());
    if let Some(reason) = reason {
        step.reasons.insert("demo::make!#0".into(), reason.into());
    }
    // The compiler: `Guard` and `keep` are public; the made items come from `made`.
    let api = public(&["demo::Guard", "demo::keep"]);
    verify_compiled([api, api], [&old, &new], &step, &oracle, true)
}

/// A public function, a function that no different crate can use, and a test function.
pub(super) fn made_functions() {
    // A public function that a different crate can use: a line in the public API list.
    let report = run(&[("pub fn made_one() -> u32 { 1 }", true)], &["demo::made_one"], None);
    assert!(report.facts[0].description.ends_with("(makes: `pub fn made_one`)"), "{report:#?}");
    assert!(
        report.accepted() && !report.facts[0].spotlight && report.facts[0].affected == ["demo::made_one"],
        "{report:#?}"
    );
    assert_eq!(report.api_level.as_deref(), Some("minor"), "{report:#?}");
    assert!(
        report.api_changes[0].starts_with("added `pub fn made_one` (the macro call `make! {"),
        "{report:#?}"
    );
    // The compiler says that no different crate can use the function: no API line.
    let report = run(&[("pub fn made_one() -> u32 { 1 }", false)], &["demo::made_one"], None);
    assert!(
        report.accepted() && report.api_level.as_deref() == Some("patch") && report.api_changes.is_empty(),
        "{report:#?}"
    );
    // A test function: the text of batch 6a stays.
    let report = run(&[("#[test] fn test26() { }", false)], &["demo::test26"], None);
    assert!(report.facts[0].description.ends_with("(makes: `test26`)"), "{report:#?}");
    assert!(
        report.accepted() && !report.facts[0].spotlight && report.api_level.as_deref() == Some("patch"),
        "{report:#?}"
    );
}

/// Each item kind is in the list, and an impl of `Drop` needs a reason.
pub(super) fn item_kinds_and_a_drop_impl() {
    // Each item kind is in the list.
    let report = run(
        &[
            ("pub struct Made;", true),
            ("pub(crate) const LIMIT: u32 = 1;", false),
            ("impl Guard { pub fn get(&self) -> u32 { 1 } }", true),
            ("pub use std::fmt::Debug;", true),
        ],
        &["demo::Guard::get"],
        None,
    );
    assert!(
        report.facts[0]
            .description
            .ends_with("(makes: `impl Guard`, `pub struct Made`, `pub use std::fmt::Debug`, `pub(crate) const LIMIT`)"),
        "{report:#?}"
    );
    assert!(
        report.accepted() && report.api_level.as_deref() == Some("minor") && report.api_changes.len() == 3,
        "{report:#?}"
    );
    // An impl of `Drop`: the compiler calls it with no call in the text. The fact needs a reason.
    let drop_impl = [("impl Drop for Guard { fn drop(&mut self) { } }", true)];
    let report = run(&drop_impl, &["<demo::Guard as core::ops::Drop>::drop"], None);
    assert!(report.facts[0].description.ends_with("(makes: `impl Drop for Guard`)"), "{report:#?}");
    assert!(
        rust_spotlight(&report)
            && report.facts[0].spotlight
            && report.facts[0]
                .spotlight_why
                .as_deref()
                .is_some_and(|why| why.starts_with("an implicit call: the macro call `make! {") && why.contains("makes `impl Drop for Guard`")),
        "{report:#?}"
    );
    assert!(
        report.spotlight.iter().any(|line| line.starts_with("implicit call: demo::make!#0 (")),
        "{report:#?}"
    );
    let report = run(
        &drop_impl,
        &["<demo::Guard as core::ops::Drop>::drop"],
        Some("the guard writes a log line"),
    );
    // [R130-18] The made impl is Rust code: the reason is a text, and the fact keeps none.
    assert!(report.accepted() && report.facts[0].reason.is_none(), "{report:#?}");
}

/// An `unsafe impl`, an attribute that can change the behavior, and the impl of a derive.
pub(super) fn unsafe_code_and_attributes() {
    // An `unsafe impl`: a line in the spotlight list of the step.
    let report = run(&[("unsafe impl Send for Guard { }", true)], &[], None);
    assert!(
        report
            .spotlight
            .iter()
            .any(|line| line.starts_with("unsafe code: demo::make!#0 (the macro call `make! {")
                && line.ends_with("makes `unsafe impl Send for Guard`)")),
        "{report:#?}"
    );
    // An attribute that can change the behavior: the rule of a new item.
    let report = run(&[("#[no_mangle] pub extern \"C\" fn made_fn() { }", true)], &["demo::made_fn"], None);
    assert!(
        rust_spotlight(&report)
            && report.facts[0].spotlight_why.as_deref().is_some_and(|why| why
                .starts_with("a new item with an attribute that can change the behavior: `no_mangle` on `pub fn made_fn`, which the macro call")),
        "{report:#?}"
    );
    // An impl of a derive has the attributes of the compiler: no spotlight.
    let report = run(
        &[(
            "#[automatically_derived] impl ::core::clone::Clone for Guard { #[inline] fn clone(&self) -> Guard { Guard } }",
            true,
        )],
        &[],
        None,
    );
    assert!(report.accepted() && !report.facts[0].spotlight, "{report:#?}");
}

/// Items that Semilla cannot list, and a call that makes no item.
pub(super) fn items_that_semilla_cannot_list() {
    // A text that Semilla cannot read: the fact says so, and the API level is `major`.
    let report = run(&[("fn broken(a b) { }", false)], &[], None);
    assert!(
        report.facts[0].description.ends_with("(makes items that Semilla cannot list)"),
        "{report:#?}"
    );
    assert!(
        rust_spotlight(&report)
            && report.facts[0]
                .spotlight_why
                .as_deref()
                .is_some_and(|why| why.contains("makes items that Semilla cannot list")),
        "{report:#?}"
    );
    assert_eq!(report.api_level.as_deref(), Some("major"), "{report:#?}");
    assert!(
        report.api_changes[0].ends_with("it makes items that Semilla cannot list (the public API can change)"),
        "{report:#?}"
    );
    // The oracle gives no compiler data: the fact and its spotlight stay, and the API level
    // waits for the record of the compiler.
    let after = format!("{BASE}make! {{ pub fn made_one() -> u32 {{ 1 }} }}\n");
    let report = run_derived_with(
        BASE,
        &after,
        &MacroBodies(vec![body("demo::made_one", "src/lib.rs", 5, BodyStatus::AfterOnly)], none(), None),
    );
    assert!(
        report.facts[0].description.ends_with("(makes items that Semilla cannot list)") && rust_spotlight(&report) && report.api_level.is_none(),
        "{report:#?}"
    );
    // A call that makes no item.
    let report = run(&[], &[], None);
    assert!(
        report.facts[0].description.ends_with("(makes no item in the checked configurations)")
            && report.accepted()
            && report.api_level.as_deref() == Some("patch"),
        "{report:#?}"
    );
}
