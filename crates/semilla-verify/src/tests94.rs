//! The tests of design 94: the transformations of the map of the diff (extract, inline,
//! reorder). The checks of the MIR have their tests in `semilla_normal::transform`; the case set
//! has the cases of `map94`.

use semilla_core::{EntryKind, Fact};

// rule+ R94.3-2
// rule- R94.3-2
#[test]
fn a_transformation_with_the_mark_of_the_order_is_a_real_edit() {
    let entry = |order: Option<&str>| Fact {
        id: "f1".into(),
        kind: Some(EntryKind::Extract),
        nodes: vec![1],
        check: "R94.3-1, equal MIR".into(),
        order: order.map(str::to_string),
        ..Default::default()
    };
    // Positive: the mark makes the entry a real edit, and the head shows it.
    let marked = entry(Some("two parts that each can panic"));
    assert!(marked.counts_as_real(), "{marked:#?}");
    assert!(
        marked.entry_head().unwrap().starts_with("extract, the order can matter (Semilla;"),
        "{:?}",
        marked.entry_head()
    );
    // Negative: with no mark, the entry is a transformation.
    let plain = entry(None);
    assert!(!plain.counts_as_real() && plain.section() == Some(3), "{plain:#?}");
}
