//! The tests of the references of a body (`oracle_refs.rs`).

use std::collections::{BTreeMap, BTreeSet};

use semilla_verify::equiv::{CHANGED_CALLEE, CHANGED_CHAIN, CHANGED_GLUE, CHANGED_LAYOUT, Verdict, verdict_names};

use super::ReferenceScope;

/// A record of the body `k::run` with an equal text on each side: its external calls and its
/// glue as the driver writes them.
fn record(externals: &serde_json::Value, glue: &serde_json::Value) -> semilla_normal::BodyRecord {
    let line = serde_json::json!({ "name": "k::run", "level": "n0", "text": "same", "externals": externals, "gl": glue });
    semilla_normal::parse_records(&line.to_string()).unwrap().remove(0)
}

fn glue(parts: &[&str], drop: Option<&str>) -> serde_json::Value {
    serde_json::json!([{ "t": "k::Opts", "a": "k::Opts", "d": drop, "p": parts }])
}

fn changed_of(changed: &BTreeSet<String>, old: &semilla_normal::BodyRecord, new: &semilla_normal::BodyRecord) -> Verdict {
    let scope = ReferenceScope {
        changed,
        trait_methods: &BTreeMap::new(),
        rename: &str::to_string,
    };
    scope.changed_of(old, new).verdict()
}

/// [R128-1] [R128-2] Two records with equal texts: a new part of the glue of a type is a changed
/// glue, the drop function of a glue in the set of the changed bodies is a changed callee, and a
/// call into another crate of the workspace is a callee. Negative: an equal glue, a drop function
/// and an external call that are not in the set, and a call of the standard library.
#[test]
fn an_equal_text_with_a_changed_glue_or_a_changed_callee_of_another_crate_is_no_proof() {
    let externals = serde_json::json!([{ "path": "k::Opts::new", "badges": [] }, { "path": "core::panicking::panic", "badges": [] }]);
    let drop = Some("<k::Opts as core::ops::drop::Drop>::drop");
    let old = record(&externals, &glue(&["name: alloc::string::String"], drop));
    let new = record(
        &externals,
        &glue(
            &["name: alloc::string::String", "label: core::option::Option<alloc::string::String>"],
            drop,
        ),
    );
    let none = BTreeSet::new();
    let verdict = changed_of(&none, &old, &new);
    assert_eq!(verdict_names(&verdict, CHANGED_GLUE), ["k::Opts"]);
    assert_eq!(verdict_names(&verdict, CHANGED_CALLEE), Vec::<String>::new());
    let changed: BTreeSet<String> = ["k::Opts::new", "<k::Opts as core::ops::drop::Drop>::drop"].map(str::to_string).into();
    let both = changed_of(&changed, &old, &new);
    assert_eq!(
        verdict_names(&both, CHANGED_CALLEE),
        ["<k::Opts as core::ops::drop::Drop>::drop", "k::Opts::new"]
    );
    assert_eq!(verdict_names(&both, CHANGED_GLUE), ["k::Opts"]);
    // Negative: the same glue and no changed callee is a proof; the set of the changed bodies
    // decides for a call of another crate.
    assert_eq!(changed_of(&none, &old, &old), Verdict::Equivalent("equal MIR".into()));
    let other: BTreeSet<String> = ["core::panicking::panic".to_string()].into();
    assert_eq!(
        changed_of(&other, &old, &old),
        Verdict::MirChanges(format!("the same MIR text; {CHANGED_CALLEE}`core::panicking::panic`"))
    );
    // The body itself is no impl method of a call of its own trait method.
    let calls_trait = record(&serde_json::json!([{ "path": "k::Tax::rate", "badges": [] }]), &serde_json::json!([]));
    let itself: BTreeSet<String> = ["k::run".to_string()].into();
    let methods: BTreeMap<String, String> = [("k::run".to_string(), "k::Tax::rate".to_string())].into();
    let scope = ReferenceScope {
        changed: &itself,
        trait_methods: &methods,
        rename: &str::to_string,
    };
    assert_eq!(
        scope.changed_of(&calls_trait, &calls_trait).verdict(),
        Verdict::Equivalent("equal MIR".into())
    );
    // A glue of one record only is a changed glue.
    let no_glue = record(&externals, &serde_json::json!([]));
    assert_eq!(verdict_names(&changed_of(&none, &no_glue, &new), CHANGED_GLUE), ["k::Opts"]);
}

/// [R128-1] The names of each kind of a verdict text with two kinds; a name with "; " in it (an
/// array type) stays one name.
#[test]
fn the_names_of_a_verdict_with_two_kinds_are_the_names_of_each_kind() {
    let text = format!("the same MIR text; {CHANGED_CALLEE}`k::f::<[u8; 4]>`, `k::g`; {CHANGED_GLUE}`k::Opts`");
    let verdict = Verdict::MirChanges(text);
    assert_eq!(verdict_names(&verdict, CHANGED_CALLEE), ["k::f::<[u8; 4]>", "k::g"]);
    assert_eq!(verdict_names(&verdict, CHANGED_GLUE), ["k::Opts"]);
}

/// [R128-4] A changed callee that is no changed body of the start set gets its way to one: the
/// first callee of each body of the closure, to the end, and a cycle ends. Negative: a callee of
/// the start set has no way.
#[test]
fn a_changed_callee_of_the_closure_names_its_way_to_a_changed_body() {
    let externals = serde_json::json!([{ "path": "k::b", "badges": [] }, { "path": "k::c", "badges": [] }]);
    let old = record(&externals, &serde_json::json!([]));
    let changed: BTreeSet<String> = ["k::b", "k::c", "k::q"].map(str::to_string).into();
    let scope = ReferenceScope {
        changed: &changed,
        trait_methods: &BTreeMap::new(),
        rename: &str::to_string,
    };
    let toward: BTreeMap<String, String> = [("k::b", "k::q"), ("k::q", "k::b")].map(|(a, b)| (a.to_string(), b.to_string())).into();
    let verdict = scope.changed_of(&old, &old).with_chains(&toward).verdict();
    assert_eq!(verdict_names(&verdict, CHANGED_CALLEE), ["k::b", "k::c"]);
    assert_eq!(verdict_names(&verdict, CHANGED_CHAIN), ["k::b → k::q"]);
}

/// [R128-6] A body of the workspace that library code runs for a record (`lib`) is a callee of
/// the record: a changed one makes an equal text no proof. Negative: a `lib` body that is not in
/// the set of the changed bodies.
#[test]
fn a_body_that_library_code_runs_for_a_record_is_a_callee() {
    let line = serde_json::json!({ "name": "k::copy", "level": "n0", "text": "same", "lib": ["<k::Item as core::clone::Clone>::clone"] });
    let record = semilla_normal::parse_records(&line.to_string()).unwrap().remove(0);
    let changed: BTreeSet<String> = ["<k::Item as core::clone::Clone>::clone".to_string()].into();
    let verdict = changed_of(&changed, &record, &record);
    assert_eq!(verdict_names(&verdict, CHANGED_CALLEE), ["<k::Item as core::clone::Clone>::clone"]);
    assert_eq!(changed_of(&BTreeSet::new(), &record, &record), Verdict::Equivalent("equal MIR".into()));
}

/// A record of `k::size` with an equal text and the layouts that it reads.
fn with_layouts(layouts: &serde_json::Value) -> semilla_normal::BodyRecord {
    let line = serde_json::json!({ "name": "k::size", "level": "n0", "text": "same", "ly": layouts });
    semilla_normal::parse_records(&line.to_string()).unwrap().remove(0)
}

/// [R128-9] Two records with equal texts: a layout that the body reads with another digest is a
/// changed layout, named by the types of the workspace in it. Negative: the same digest is a
/// proof, and a layout that the other record does not read is a change too.
#[test]
fn an_equal_text_with_a_changed_layout_is_no_proof() {
    let layout = |digest: &str| serde_json::json!([{ "t": "core::option::Option<k::Plain>", "a": ["k::Plain"], "l": digest }]);
    let old = with_layouts(&layout("size 8 align 4 parts 01"));
    let new = with_layouts(&layout("size 24 align 8 parts 02"));
    let none = BTreeSet::new();
    let verdict = changed_of(&none, &old, &new);
    assert_eq!(verdict_names(&verdict, CHANGED_LAYOUT), ["k::Plain"]);
    assert_eq!(verdict_names(&verdict, CHANGED_GLUE), Vec::<String>::new());
    assert_eq!(changed_of(&none, &old, &old), Verdict::Equivalent("equal MIR".into()));
    let no_read = with_layouts(&serde_json::json!([]));
    assert_eq!(verdict_names(&changed_of(&none, &no_read, &new), CHANGED_LAYOUT), ["k::Plain"]);
}
