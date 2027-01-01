//! The unit tests of the causes of the compiled differences (design 106.22 and 120).

use std::collections::BTreeMap;

use super::*;

/// The entry of a file that is not Rust code, with `depot::use_a` among its affected bodies.
fn entry(id: &str) -> Fact {
    Fact {
        id: id.into(),
        file: Some("depot/data.txt".into()),
        affected: vec!["depot::use_a".into()],
        ..Fact::default()
    }
}

/// The data of one check of the causes of `depot::use_a`: the entries and the
/// verdicts.
#[derive(Default)]
struct Check {
    facts: Vec<Fact>,
    /// [R124-3] The verdicts of the equal-MIR check.
    verdicts: std::collections::BTreeMap<String, Vec<(String, crate::equiv::Verdict)>>,
}

impl Check {
    /// The possible causes of the body and the words of their dependences.
    fn run(&self) -> (Vec<String>, Vec<&'static str>) {
        let workspace = semilla_syntax::Workspace::default();
        let flow = FlowReport::default();
        Causes {
            facts: &self.facts,
            flow: &flow,
            bodies: &[],
            index: crate::checks::BodyIndex::new(&[], &workspace, &workspace),
            sides: [&workspace, &workspace],
            verdicts: &self.verdicts,
            texts_differ: BTreeSet::new(),
            moved: crate::moves::MovedCalls::default(),
            crates: Default::default(),
        }
        .indirect(&Key {
            name: "depot::use_a",
            item: None,
            equal_text: false,
        })
    }
}

#[test]
fn an_indirect_difference_names_the_entries_that_list_the_body_and_never_an_entry_with_no_edit() {
    // `f3` is the entry of compiled code that changes with no edit at its place.
    let no_edit = Fact {
        at: Some(semilla_core::Anchor::item("depot::use_a")),
        ..entry("f3")
    };
    let mut check = Check {
        facts: vec![entry("f1"), entry("f2"), no_edit],
        ..Check::default()
    };
    assert_eq!(
        check.run(),
        (vec!["f1".to_string(), "f2".to_string()], vec!["an affected body of the entry"])
    );
    // An entry of the item that defines the body is a nearer dependence: only it is a cause.
    check.facts[1].affected = vec!["depot".into()];
    assert_eq!(check.run(), (vec!["f2".to_string()], vec!["an edit of the item that defines it"]));
    // Negative: an entry with no edit is no cause, also when it is the only one.
    check.facts.drain(..2);
    assert_eq!(check.run(), (Vec::new(), Vec::new()));
}

#[test]
fn the_item_that_defines_a_body_is_each_prefix_of_its_path_or_of_its_self_type() {
    assert_eq!(parents("<shop::f::Local as shop::Value>::get"), ["shop", "shop::f"]);
    assert_eq!(parents("shop::f::{closure#0}"), ["shop", "shop::f"]);
    // Negative: a body of the crate root has no parent item.
    assert_eq!(parents("main"), Vec::<String>::new());
    assert!(within("shop::f::{closure#0}", "shop::f"));
    assert!(!within("shop::fx", "shop::f"));
}

#[test]
fn a_body_with_equal_mir_text_and_a_changed_verdict_is_a_compiled_difference() {
    use crate::equiv::Verdict;
    let body = |status: crate::BodyStatus| crate::BodyComparison {
        calls: Vec::new(),
        name: "depot::name".into(),
        span: None,
        status,
        config: Vec::new(),
        range: None,
        places: Vec::new(),
        names: Vec::new(),
        elements: None,
        graphs: Vec::new(),
    };
    let equal = body(crate::BodyStatus::Equal {
        level: "n0".into(),
        proof: Vec::new(),
    });
    let verdict = |verdict: Verdict| -> BTreeMap<String, Vec<(String, Verdict)>> {
        std::iter::once(("depot::name".to_string(), vec![("dev".to_string(), verdict)])).collect()
    };
    let one = std::slice::from_ref(&equal);
    // The body reads a static with a new value: the text is equal, and the check finds a change.
    assert!(compiled_change(&equal, one, &verdict(Verdict::MirChanges("a constant".into()))));
    let different = body(crate::BodyStatus::Different { cfg_changed: false });
    assert!(compiled_change(&different, std::slice::from_ref(&different), &BTreeMap::new()));
    // Negative: an equal text with no verdict, or with an equal verdict, is no difference.
    assert!(!compiled_change(&equal, one, &BTreeMap::new()));
    assert!(!compiled_change(&equal, one, &verdict(Verdict::Equivalent("equal MIR".into()))));
    // Negative: two bodies of two targets with one name: the verdict is not known to be of this one.
    let two = [equal.clone(), equal.clone()];
    assert!(!compiled_change(&equal, &two, &verdict(Verdict::MirChanges("a constant".into()))));
}

#[test]
fn the_names_of_an_equal_mir_verdict_are_the_changed_callees_or_the_changed_constants() {
    use crate::equiv::{CHANGED_CALLEE, CHANGED_CONSTANT, SAME_TEXT, Verdict, verdict_names};
    let callee = Verdict::MirChanges(format!("{SAME_TEXT}{CHANGED_CALLEE}`depot::cap`, `depot::cap::{{closure#0}}`"));
    assert_eq!(verdict_names(&callee, CHANGED_CALLEE), ["depot::cap", "depot::cap::{closure#0}"]);
    let constant = Verdict::MirChanges(format!("{SAME_TEXT}{CHANGED_CONSTANT}`shop::NAMES`"));
    assert_eq!(verdict_names(&constant, CHANGED_CONSTANT), ["shop::NAMES"]);
    // Negative: the other words, a changed MIR text, and a proof give no name.
    assert_eq!(verdict_names(&constant, CHANGED_CALLEE), Vec::<String>::new());
    assert_eq!(verdict_names(&Verdict::MirChanges(String::new()), CHANGED_CALLEE), Vec::<String>::new());
    assert_eq!(
        verdict_names(&Verdict::Equivalent("equal MIR".into()), CHANGED_CALLEE),
        Vec::<String>::new()
    );
}
