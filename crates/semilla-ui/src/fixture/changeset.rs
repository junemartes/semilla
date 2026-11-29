//! The change set of the demo data set.

use serde_json::json;

use semilla_core::{ChangeSet, Group, GroupKind, Role, Step, Subgroup};

use super::{TOTAL, claim, step, subgroup};

/// Builds the change set: 7 steps, 18 claims, 3 groups, and 10 subgroups.
#[must_use]
pub fn demo_changeset() -> ChangeSet {
    ChangeSet {
        base_tree: "4b825dc642cb6eb9a060e54bf8d69288fbee4904".into(),
        head_tree: "9c1f0e2d3b4a5968778695a4b3c2d1e0f9a8b7c6".into(),
        steps: [fix_steps(), refactor_steps(), api_steps()].concat(),
        groups: demo_groups(),
        subgroups: demo_subgroups(),
        pair_refusals: Vec::new(),
        after_commit: None,
    }
}

/// The steps 1 to 3 of the group `fix`.
fn fix_steps() -> Vec<Step> {
    vec![
        step(
            1,
            "Rename Cart::sum to Cart::total and Cart::count to Cart::len",
            vec![
                claim("c1", "rename", Some("shop_core::cart::Cart::sum"), json!({ "to": "total" })),
                claim("c2", "rename", Some("shop_core::cart::Cart::count"), json!({ "to": "len" })),
            ],
        ),
        step(
            2,
            "Return 0 for an empty cart",
            vec![
                claim(
                    "c3",
                    "add-if",
                    Some(&format!("{TOTAL}/S0")),
                    json!({ "cond": "self.items.is_empty()", "then": "return 0;" }),
                ),
                claim(
                    "c4",
                    "change-operator",
                    Some(&format!("{TOTAL}/S1.0/cond")),
                    json!({ "from": ">", "to": ">=" }),
                ),
            ],
        ),
        step(
            3,
            "Test the empty cart",
            vec![claim(
                "c5",
                "add-item",
                Some("shop_core::cart::tests::empty_cart_total"),
                json!({ "kind": "fn", "test": true }),
            )],
        ),
    ]
}

/// The steps 4 and 5 of the group `refactor`.
fn refactor_steps() -> Vec<Step> {
    vec![
        step(
            4,
            "Extract the price of a line",
            vec![claim(
                "c6",
                "extract-function",
                Some(&format!("{TOTAL}/S2.1")),
                json!({ "new": "shop_core::cart::line_total" }),
            )],
        ),
        step(
            5,
            "Move line_total to the billing module",
            vec![
                claim(
                    "c7",
                    "move-item",
                    Some("shop_core::cart::line_total"),
                    json!({ "to": "shop_core::billing::line_total" }),
                ),
                claim("c8", "invert-if", Some("shop_core::billing::line_total/S0"), json!({})),
            ],
        ),
    ]
}

/// The steps 6 and 7 of the group `api`.
fn api_steps() -> Vec<Step> {
    vec![
        step(
            6,
            "Return Result from Cart::total",
            vec![
                claim("c9", "add-item", Some("shop_core::cart::CartError"), json!({ "kind": "enum" })),
                claim(
                    "c10",
                    "change-signature",
                    Some(TOTAL),
                    json!({ "from": "-> u32", "to": "-> Result<u32, CartError>" }),
                ),
                claim("c11", "wrap-expression", Some(&format!("{TOTAL}/tail")), json!({ "with": "Ok" })),
                claim(
                    "c12",
                    "wrap-expression",
                    Some(&format!("{TOTAL}/S0/then/S0/value")),
                    json!({ "with": "Ok" }),
                ),
                claim("c13", "delete-statement", Some(&format!("{TOTAL}/S2.0/then/S0")), json!({})),
                claim(
                    "c14",
                    "add-return",
                    Some(&format!("{TOTAL}/S2.0/then/S0")),
                    json!({ "value": "Err(CartError::TooMany(item.qty))" }),
                ),
                claim(
                    "c15",
                    "bump-dependency",
                    None,
                    json!({ "crate": "thiserror", "to": "2.0", "file": "shop_core/Cargo.toml" }),
                ),
            ],
        ),
        step(
            7,
            "Update the callers of Cart::total",
            vec![
                claim(
                    "c16",
                    "rewrite-pattern",
                    Some("shop_cli::run/S1/init"),
                    json!({ "from": "$c.total()", "to": "$c.total()?", "sites": ["shop_cli::run/S1/init"] }),
                ),
                claim(
                    "c17",
                    "replace-expression",
                    Some("shop_cli::run/S0/init"),
                    json!({ "from": "load_cart(&path).unwrap()", "to": "load_cart(&path)?" }),
                ),
                claim("c18", "remove-item", Some("shop_core::report::legacy_total"), json!({})),
            ],
        ),
    ]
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

/// The subgroups, with one subgroup with no ID and one edited subgroup.
fn demo_subgroups() -> Vec<Subgroup> {
    // The order here is not the review order: the UI sorts the subgroups by role.
    let subgroups = vec![
        subgroup("G1", Role::Mechanical, "Renames", &["c1", "c2"], false, ""),
        subgroup("G1", Role::Core, "Return early for an empty cart", &["c3"], false, ""),
        subgroup(
            "G1",
            Role::Custom,
            "Quantity limit",
            &["c4"],
            true,
            "The agent moved this claim out of Core logic, because the limit is a separate concern.",
        ),
        subgroup("G1", Role::Tests, "Cover the empty cart", &["c5"], false, ""),
        subgroup("G2", Role::Interface, "Error type and signature", &["c9", "c10"], false, ""),
        subgroup(
            "G2",
            Role::Core,
            "Return errors for bad quantities",
            &["c11", "c12", "c13", "c14", "c18"],
            false,
            "",
        ),
        subgroup("G2", Role::Config, "Dependency for the error type", &["c15"], false, ""),
        subgroup("G2", Role::Propagation, "Call sites", &["c16", "c17"], false, ""),
        subgroup("G3", Role::Mechanical, "Extract and move line_total", &["c6", "c7"], false, ""),
        subgroup(
            "G3",
            Role::Custom,
            "Discount check",
            &["c8"],
            true,
            "The agent says that the inverted check changes no result.",
        ),
    ];
    let mut subgroups = subgroups;
    for sub in &mut subgroups {
        // Old data: a subgroup without an ID. The UI gives it the ID `G1:2`.
        if sub.title == "Quantity limit" {
            sub.id.clear();
        }
        // The agent edited this subgroup. Then the engine added c18 (step 7) to it.
        if sub.title == "Return errors for bad quantities" {
            sub.edited = true;
            sub.new_claims = vec!["c18".into()];
        }
    }
    subgroups
}
