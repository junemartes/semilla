use std::collections::BTreeMap;

use semilla_core::causes::{CauseClass, CompiledDifference};

use super::{Chain, Link};

/// A difference of one body with its class, its causes, and its words.
fn found(body: &str, class: CauseClass, causes: &[&str], by: &str) -> CompiledDifference {
    CompiledDifference {
        body: body.into(),
        place: "src/lib.rs:1".into(),
        class,
        causes: causes.iter().map(|cause| (*cause).to_string()).collect(),
        by: by.into(),
        indirect_parts: Vec::new(),
        ..CompiledDifference::default()
    }
}

/// The differences after the chain, with the links of each body (`(body, [link])`).
fn after(differences: &[CompiledDifference], links: &[(&str, Vec<Link>)]) -> Vec<CompiledDifference> {
    let links: BTreeMap<String, Vec<Link>> = links.iter().map(|(body, list)| ((*body).to_string(), list.clone())).collect();
    let chain = Chain::new(differences, &links);
    differences.iter().map(|difference| chain.apply(difference)).collect()
}

#[test]
fn a_body_with_no_class_gets_the_causes_of_its_chain_and_a_cycle_ends() {
    let differences = [
        found("k::a", CauseClass::Unknown, &[], ""),
        found("k::p", CauseClass::Unknown, &[], ""),
        found("k::q", CauseClass::Unknown, &[], ""),
        found("k::c", CauseClass::Direct, &["f2"], ""),
        found("k::d", CauseClass::Indirect, &["f2"], "it calls a changed body"),
    ];
    let links = [
        ("k::a", vec![Link::of_way("k::b → k::c").unwrap()]),
        ("k::p", vec![Link::named("k::q")]),
        ("k::q", vec![Link::named("k::p"), Link::named("k::d")]),
        ("k::d", vec![Link::named("k::c")]),
    ];
    let out = after(&differences, &links);
    assert_eq!(out[0].class, CauseClass::Indirect);
    assert_eq!(out[0].causes, ["f2"]);
    assert_eq!(out[0].by, "it names a changed definition: `k::b` (a chain of 2 links)");
    assert_eq!((out[1].class, out[1].causes.clone()), (CauseClass::Indirect, vec!["f2".to_string()]));
    assert_eq!(out[1].by, "it names a changed definition: `k::q` (a chain of 2 links)");
    // Negative: a direct difference, and an indirect difference whose chain adds no entry, keep
    // their text.
    assert_eq!(out[3], differences[3]);
    assert_eq!(out[4], differences[4]);
}

#[test]
fn a_chain_that_ends_at_no_entry_gives_the_reason_of_its_last_link() {
    let differences = [
        found("k::a", CauseClass::Unknown, &[], ""),
        found("k::x", CauseClass::Build, &[], "the build configuration changes"),
        found("k::lone", CauseClass::Unknown, &[], ""),
    ];
    let links = [("k::a", vec![Link::named("k::x")]), ("k::lone", vec![Link::named("k::gone")])];
    let out = after(&differences, &links);
    assert_eq!(out[0].class, CauseClass::Build);
    assert_eq!(
        out[0].by,
        "it names `k::x`, which has no cause in the source: the build configuration changes"
    );
    // Negative: a link to no compiled difference gives no class.
    assert_eq!(out[2], differences[2]);
}

#[test]
fn the_chain_replaces_the_fallback_and_keeps_a_dependence_of_the_compiler() {
    let differences = [
        found("k::a", CauseClass::Indirect, &["f9"], super::FALLBACK),
        found("k::b", CauseClass::Indirect, &["f3"], "the body names a changed symbol"),
        found("k::c", CauseClass::Direct, &["f2"], ""),
    ];
    let links = [("k::a", vec![Link::named("k::c")]), ("k::b", vec![Link::named("k::c")])];
    let out = after(&differences, &links);
    assert_eq!(
        (out[0].causes.clone(), out[0].by.as_str()),
        (vec!["f2".to_string()], "it names a changed definition: `k::c`")
    );
    // Negative: an indirect difference with a dependence of the compiler keeps its text.
    assert_eq!(out[1], differences[1]);
}
