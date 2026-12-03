//! The unit tests of the causes of the compiled differences (design 106.22 and 120).

use std::collections::BTreeMap;

use super::*;

/// An entry that lists `depot::use_a` among its affected bodies, with a compare and the
/// symbols that link it to the body.
fn entry(id: &str, compare: semilla_core::Compare, through: &[&str]) -> Fact {
    Fact {
        id: id.into(),
        compare,
        affected: vec!["depot::use_a".into()],
        through: through
            .iter()
            .map(|symbol| ((*symbol).to_string(), vec!["depot::use_a".to_string()]))
            .collect(),
        ..Fact::default()
    }
}

/// The data of one check of the causes of `depot::use_a`: the entries, the edits and the
/// items of each entry, the pairs of types, and the items that the body uses.
#[derive(Default)]
struct Check {
    facts: Vec<Fact>,
    changed: Vec<Changed>,
    pairs: Vec<crate::typepair::Checked>,
    uses: [BTreeSet<String>; 2],
    /// [R124-1] The entries whose edits are each a plain comment.
    comments: BTreeSet<String>,
    /// [R124-3] The verdicts of the equal-MIR check.
    verdicts: std::collections::BTreeMap<String, Vec<(String, crate::equiv::Verdict)>>,
}

impl Check {
    /// The possible causes of the body and the words of their dependences.
    fn run(&self) -> (Vec<String>, Vec<&'static str>) {
        let workspace = semilla_syntax::Workspace::default();
        let flow = FlowReport::default();
        let mut changed = self.changed.clone();
        changed.resize(self.facts.len(), Changed::default());
        Causes {
            facts: &self.facts,
            flow: &flow,
            bodies: &[],
            by_macro: Vec::new(),
            by_element: Vec::new(),
            index: crate::checks::BodyIndex::new(&[], &workspace, &workspace),
            changed,
            places: crate::links::Places::new([&workspace, &workspace]),
            pairs: &self.pairs,
            sides: [&workspace, &workspace],
            comments: self.comments.clone(),
            verdicts: &self.verdicts,
            texts_differ: BTreeSet::new(),
            moved: crate::moves::MovedCalls::default(),
        }
        .indirect(&Key {
            name: "depot::use_a",
            item: None,
            one_side: false,
            uses: self.uses.clone(),
            fields: fields::BodyFields::default(),
            equal_text: false,
        })
    }
}

/// The edits of an entry, and the items that it changes on the old side and on the new side.
fn changed(edits: [usize; 1], old: Option<&str>, new: Option<&str>) -> Changed {
    Changed {
        edits: edits.into_iter().collect(),
        items: [old, new].map(|item| item.map(str::to_string).into_iter().collect()),
        fields: fields::FieldChange::default(),
        comment: false,
        members: false,
    }
}

#[test]
fn an_indirect_difference_names_the_entries_of_the_items_that_it_uses_and_never_an_entry_with_no_code() {
    use semilla_core::Compare;
    // The body calls `a`: only the entry of `a` is a cause, not the entries of `b` and `c`
    // that list the body too, and not the comment.
    let mut check = Check {
        facts: vec![
            entry("f1", Compare::CodeDifferent, &["depot::Tool::a"]),
            entry("f2", Compare::CodeDifferent, &[]),
            entry("f3", Compare::CodeDifferent, &[]),
            entry("f4", Compare::NoCode, &[]),
        ],
        ..Check::default()
    };
    assert_eq!(check.run(), (vec!["f1".to_string()], vec!["the body names a changed symbol"]));
    // Negative: with no dependence of the compiler, the entries that list the body are the
    // possible causes, each one time, and still not the entry with no compiled code.
    check.facts.remove(0);
    assert_eq!(
        check.run(),
        (vec!["f2".to_string(), "f3".to_string()], vec!["an affected body of the entry"])
    );
    // An entry with no compiled code is no cause, also when it is the only one.
    check.facts.drain(..2);
    assert_eq!(check.run(), (Vec::new(), Vec::new()));
}

#[test]
fn a_symbol_of_a_changed_element_names_the_entry_that_changes_its_item_on_the_same_side() {
    use semilla_core::Compare;
    // The old body calls `Old::a`; the entry of the move `Old::a` → `New::a` has the old item
    // on the old side. The entry of `Other` changes an item that the body does not use.
    let mut check = Check {
        facts: vec![
            entry("f1", Compare::CodeEqual, &[]),
            entry("f2", Compare::CodeDifferent, &[]),
            entry("f3", Compare::NoCode, &[]),
        ],
        changed: vec![
            changed([1], Some("depot::Old::a"), Some("depot::New::a")),
            changed([2], None, Some("depot::Other")),
            changed([3], Some("depot::Old::a"), None),
        ],
        uses: [["depot::Old::a".to_string()].into(), BTreeSet::new()],
        ..Check::default()
    };
    assert_eq!(check.run(), (vec!["f1".to_string()], vec!["the body names a changed symbol"]));
    // The new body calls the new definition of the pair: the same entry.
    check.uses.reverse();
    check.uses[1] = ["depot::New::a".to_string()].into();
    assert_eq!(check.run(), (vec!["f1".to_string()], vec!["the body names a changed symbol"]));
    // Negative: an item of the other side is a different item (the new body names a new
    // `depot::Old::a`): no link, so the entries that list the body are the possible causes.
    check.uses[1] = ["depot::Old::a".to_string()].into();
    assert_eq!(
        check.run(),
        (vec!["f1".to_string(), "f2".to_string()], vec!["an affected body of the entry"])
    );
}

#[test]
fn a_body_of_a_pair_of_types_names_its_declarations_and_its_own_nodes() {
    use semilla_core::Compare;
    // Edit 1 declares the pair; edits 2 and 3 are nodes that follow it. The node of edit 3 is
    // in a different body.
    let mut check = Check {
        facts: vec![
            entry("f1", Compare::CodeDifferent, &[]),
            entry("f2", Compare::CodeDifferent, &[]),
            entry("f3", Compare::CodeDifferent, &[]),
        ],
        changed: vec![changed([1], None, None), changed([2], None, None), changed([3], None, None)],
        pairs: vec![crate::typepair::Checked {
            edits: vec![1, 2, 3],
            follows: vec![2, 3],
            bodies: vec!["depot::use_a".into(), "depot::use_b".into()],
            ..crate::typepair::Checked::default()
        }],
        ..Check::default()
    };
    check.facts[0].affected.clear();
    check.facts[2].affected = vec!["depot::use_b".into()];
    assert_eq!(
        check.run(),
        (vec!["f1".to_string(), "f2".to_string()], vec!["the body uses a type of a pair of types"])
    );
    // Negative: a body that the pair does not have gets no entry of the pair.
    check.pairs[0].bodies = vec!["depot::use_b".into()];
    assert_eq!(check.run(), (vec!["f2".to_string()], vec!["an affected body of the entry"]));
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
fn an_entry_whose_edits_are_each_a_plain_comment_is_no_cause_on_any_dependence() {
    use semilla_core::Compare;
    // The comment entry `f2` has a compare with compiled code and a symbol link to the body (a
    // comment inside a struct whose derived code changes): it is still no cause.
    let mut check = Check {
        facts: vec![
            entry("f1", Compare::CodeDifferent, &["depot::Pt"]),
            entry("f2", Compare::CodeDifferent, &["depot::Pt"]),
        ],
        comments: std::iter::once("f2".to_string()).collect(),
        ..Check::default()
    };
    assert_eq!(check.run(), (vec!["f1".to_string()], vec!["the body names a changed symbol"]));
    // Negative: an entry with an edit that is not a comment stays a cause.
    check.comments.clear();
    assert_eq!(
        check.run(),
        (vec!["f1".to_string(), "f2".to_string()], vec!["the body names a changed symbol"])
    );
}

#[test]
fn a_body_with_equal_mir_text_and_a_changed_verdict_is_a_compiled_difference() {
    use crate::equiv::Verdict;
    let body = |status: crate::BodyStatus| crate::BodyComparison {
        name: "depot::name".into(),
        span: None,
        status,
        config: Vec::new(),
        differs_in: Vec::new(),
        equal_in: Vec::new(),
        stopped: Vec::new(),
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
fn an_added_or_a_removed_member_is_a_cause_only_of_a_body_that_names_the_member() {
    use semilla_core::Compare;
    // The three entries remove three methods of one `impl`; each links the body through the
    // `impl`. The body calls only `area`.
    let member = |edit: usize, item: &str| Changed {
        members: true,
        ..changed([edit], Some(item), None)
    };
    let mut check = Check {
        facts: vec![
            entry("f1", Compare::CodeDifferent, &["<depot::Sq as depot::Shape>"]),
            entry("f2", Compare::CodeDifferent, &["<depot::Sq as depot::Shape>"]),
        ],
        changed: vec![member(0, "depot::<Sq as Shape>::area"), member(1, "depot::<Sq as Shape>::half")],
        uses: [
            ["depot::<Sq as Shape>", "depot::<Sq as Shape>::area"]
                .into_iter()
                .map(str::to_string)
                .collect(),
            BTreeSet::new(),
        ],
        ..Check::default()
    };
    assert_eq!(check.run(), (vec!["f1".to_string()], vec!["the body names a changed symbol"]));
    // Negative: an entry with an edit that is not a member keeps the link of the `impl`.
    check.changed[1].members = false;
    assert_eq!(
        check.run(),
        (vec!["f1".to_string(), "f2".to_string()], vec!["the body names a changed symbol"])
    );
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

/// [R128-14] An entry "type change" that an indirect difference names as a cause gets the compare
/// "code different" from "code equal" or "no code"; an entry of a different kind, an entry that
/// no indirect difference names, and a direct cause keep their compare.
#[test]
fn a_type_change_that_an_indirect_difference_names_is_never_code_equal() {
    use semilla_core::Compare::{CodeDifferent, CodeEqual, NoCode};
    use semilla_core::report::EntryKind;
    let fact = |id: &str, kind: EntryKind, compare| Fact {
        id: id.into(),
        kind: Some(kind),
        compare,
        ..Fact::default()
    };
    let mut facts = vec![
        fact("f1", EntryKind::TypeChange, CodeEqual),
        fact("f2", EntryKind::TypeChange, NoCode),
        fact("f3", EntryKind::Replace, CodeEqual),
        fact("f4", EntryKind::TypeChange, CodeEqual),
        fact("f5", EntryKind::TypeChange, CodeEqual),
    ];
    let difference = |class, causes: &[&str]| CompiledDifference {
        body: "depot::use_a".into(),
        class,
        causes: causes.iter().map(|cause| (*cause).to_string()).collect(),
        ..CompiledDifference::default()
    };
    let compiled = CompiledCauses {
        differences: vec![
            difference(CauseClass::Indirect, &["f1", "f2", "f3"]),
            difference(CauseClass::Direct, &["f5"]),
        ],
        ..CompiledCauses::default()
    };
    caused_type_changes(&mut facts, compiled);
    let compares: Vec<semilla_core::Compare> = facts.iter().map(|fact| fact.compare).collect();
    assert_eq!(compares, vec![CodeDifferent, CodeDifferent, CodeEqual, CodeEqual, CodeEqual]);
}
