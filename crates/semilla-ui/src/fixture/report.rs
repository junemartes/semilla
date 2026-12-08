//! The verification report of the demo data set.

use semilla_core::report::Effect;
use semilla_core::{Category, ClaimStatus, Report, StepReport, Uncovered, View};

use super::{result, texts, verified};

/// Builds the verification report for [`crate::fixture::demo_changeset`].
///
/// # Panics
/// Does not panic: each anchor text of the fixture is valid.
#[must_use]
pub fn demo_report() -> Report {
    let steps = [fix_steps(), refactor_steps(), api_steps()].concat();
    let mut report = Report {
        steps,
        organization: Vec::new(),
        warnings: vec!["G3: the claim c8 is refuted.".into()],
        panic_delta: 0,
        api_level: None,
        accepted: false,
        phase: "full".into(),
        pending: 0,
        ..Default::default()
    };
    report.finish();
    report
}

/// The steps 1 to 3 of the group `fix`.
fn fix_steps() -> Vec<StepReport> {
    let mut c4 = texts(verified("c4", 2, "smt", Category::Semantics), "item.qty > MAX_QTY", "item.qty >= MAX_QTY");
    c4.effect = Some(Effect::Widen);
    c4.witness = Some("item.qty = 100, MAX_QTY = 100".into());
    vec![
        StepReport {
            step: 1,
            intent: "Rename Cart::sum to Cart::total and Cart::count to Cart::len".into(),
            claims: vec![
                texts(verified("c1", 1, "N1", Category::Rename), "fn sum(&self)", "fn total(&self)"),
                texts(verified("c2", 1, "N1", Category::Rename), "fn count(&self)", "fn len(&self)"),
            ],
            ..Default::default()
        },
        StepReport {
            step: 2,
            intent: "Return 0 for an empty cart".into(),
            claims: vec![
                texts(
                    verified("c3", 2, "shape", Category::Semantics),
                    "",
                    "if self.items.is_empty() {\n    return 0;\n}",
                ),
                c4,
            ],
            ..Default::default()
        },
        StepReport {
            step: 3,
            intent: "Test the empty cart".into(),
            claims: vec![texts(
                verified("c5", 3, "shape", Category::Semantics),
                "",
                "#[test]\nfn empty_cart_total() {\n    assert_eq!(Cart::default().total(), Ok(0));\n}",
            )],
            ..Default::default()
        },
    ]
}

/// The steps 4 and 5 of the group `refactor`.
fn refactor_steps() -> Vec<StepReport> {
    let mut c8 = texts(
        result(
            "c8",
            5,
            ClaimStatus::Refuted {
                reason: "the MIR is different: the branches compare a float.".into(),
            },
            None,
        ),
        "if item.discount == 0.0 { base } else { base - item.discount }",
        "if item.discount != 0.0 { base - item.discount } else { base }",
    );
    c8.hint = Some("Tag the claim as change-condition (semantics), or keep the old order of the branches.".into());
    vec![
        StepReport {
            step: 4,
            intent: "Extract the price of a line".into(),
            claims: vec![texts(
                verified("c6", 4, "N1", Category::Semantics),
                "sum += item.price * item.qty;",
                "sum += line_total(item);",
            )],
            ..Default::default()
        },
        StepReport {
            step: 5,
            intent: "Move line_total to the billing module".into(),
            claims: vec![
                texts(verified("c7", 5, "N1", Category::Move), "cart::line_total", "billing::line_total"),
                c8,
            ],
            ..Default::default()
        },
    ]
}

/// The steps 6 and 7 of the group `api`.
fn api_steps() -> Vec<StepReport> {
    vec![
        StepReport {
            step: 6,
            intent: "Return Result from Cart::total".into(),
            claims: vec![
                texts(
                    verified("c9", 6, "shape", Category::Semantics),
                    "",
                    "#[derive(Debug, PartialEq, thiserror::Error)]\npub enum CartError {\n    #[error(\"quantity {0} is over the limit\")]\n    TooMany(u32),\n}",
                ),
                texts(verified("c10", 6, "shape", Category::Semantics), "-> u32", "-> Result<u32, CartError>"),
                texts(verified("c11", 6, "shape", Category::Semantics), "sum", "Ok(sum)"),
                texts(verified("c12", 6, "shape", Category::Semantics), "return 0;", "return Ok(0);"),
                texts(verified("c13", 6, "shape", Category::Semantics), "continue;", ""),
                texts(
                    verified("c14", 6, "shape", Category::Semantics),
                    "",
                    "return Err(CartError::TooMany(item.qty));",
                ),
                texts(verified("c15", 6, "file", Category::Manifest), "", "thiserror = \"2.0\""),
            ],
            ..Default::default()
        },
        StepReport {
            step: 7,
            // Removed: the unwrap in shop_cli::run and the expect in legacy_total.
            panic_delta: -2,
            intent: "Update the callers of Cart::total".into(),
            claims: vec![
                texts(verified("c16", 7, "shape", Category::Semantics), "cart.total()", "cart.total()?"),
                texts(
                    verified("c17", 7, "free", Category::Semantics),
                    "load_cart(&path).unwrap()",
                    "load_cart(&path)?",
                ),
                texts(
                    verified("c18", 7, "shape", Category::Semantics),
                    "pub fn legacy_total(cart: &Cart) -> u32 {\n    cart.total().checked_add(0).expect(\"total\")\n}",
                    "",
                ),
            ],
            uncovered: vec![Uncovered {
                step: 7,
                view: View::Syntax,
                at: Some("shop_core::report::summary/S0/init".parse().expect("valid anchor")),
                file: None,
                description: "cart.total() → cart.total().unwrap_or(0)".into(),
                hint: Some("Add this site to the rewrite-pattern claim c16, or add a replace-expression claim.".into()),
            }],
            ..Default::default()
        },
    ]
}
