//! The change set of the demo data set.

use semilla_core::{ChangeSet, Group, GroupKind};

use super::step;

/// Builds the change set: 7 steps in 3 groups.
#[must_use]
pub fn demo_changeset() -> ChangeSet {
    ChangeSet {
        base_tree: "4b825dc642cb6eb9a060e54bf8d69288fbee4904".into(),
        head_tree: "9c1f0e2d3b4a5968778695a4b3c2d1e0f9a8b7c6".into(),
        steps: vec![
            step(1, "Rename Cart::sum to Cart::total and Cart::count to Cart::len"),
            step(2, "Return 0 for an empty cart"),
            step(3, "Test the empty cart"),
            step(4, "Extract the price of a line"),
            step(5, "Move line_total to the billing module"),
            step(6, "Return Result from Cart::total"),
            step(7, "Update the callers of Cart::total"),
        ],
        groups: demo_groups(),
        subgroups: Vec::new(),
    }
}

/// The three groups.
fn demo_groups() -> Vec<Group> {
    vec![
        Group {
            id: "G1".into(),
            title: "Return 0 for an empty cart".into(),
            kind: GroupKind::Fix,
            why: "The report showed a wrong total for an empty cart.".into(),
            steps: vec![1, 2, 3],
        },
        Group {
            id: "G2".into(),
            title: "Return Result from Cart::total".into(),
            kind: GroupKind::Api,
            why: "A quantity over the limit is an error now. Before, the cart skipped the item without a message.".into(),
            steps: vec![6, 7],
        },
        Group {
            id: "G3".into(),
            title: "Extract pricing into billing module".into(),
            kind: GroupKind::Refactor,
            why: "The billing module gets the price rules, so the cart only adds the lines.".into(),
            steps: vec![4, 5],
        },
    ]
}
