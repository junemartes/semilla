//! The tests of the reverse closure of the changed bodies (`reach.rs`).

use super::super::EquivSide;
use super::closure_config;

/// The records of one side: `k::side` with the text `side`, the impl method `area` of `Shape`
/// for `Square` (its trait method from the compiler in `tm`, or none), a closure that calls the
/// trait method, the generic body that makes the closure, a caller of it, a body that library
/// code runs (`clone`), the body whose `lib` names it, and a body with no link.
fn side(side: &str, trait_method: Option<&str>) -> Vec<semilla_normal::BodyRecord> {
    let lines = [
        serde_json::json!({ "name": "k::side", "level": "n0", "text": side }),
        serde_json::json!({ "name": "<k::Square as k::Shape>::area", "level": "n0", "text": "area", "callees": ["k::side"],
            "impl_of": ["k::Shape", "k::Square"], "tm": trait_method }),
        serde_json::json!({ "name": "k::total::{closure#0}", "level": "n0", "text": "closure", "callees": ["k::Shape::area"],
            "indirect": ["a trait method on a type parameter"] }),
        serde_json::json!({ "name": "k::total", "level": "n0", "text": "total", "callees": ["k::total::{closure#0}"] }),
        serde_json::json!({ "name": "k::report", "level": "n0", "text": "report", "callees": ["k::total"] }),
        serde_json::json!({ "name": "<k::Item as core::clone::Clone>::clone", "level": "n0", "text": "clone", "callees": ["k::side"] }),
        serde_json::json!({ "name": "k::copy", "level": "n0", "text": "copy", "lib": ["<k::Item as core::clone::Clone>::clone"] }),
        serde_json::json!({ "name": "k::alone", "level": "n0", "text": "alone" }),
    ];
    let text: Vec<String> = lines.iter().map(serde_json::Value::to_string).collect();
    semilla_normal::parse_records(&text.join("\n")).unwrap()
}

/// [R128-6] The trait method of an impl method is the trait item of the compiler (`tm`), not a
/// position in the sorted list `impl_of`: a closure that calls `k::Shape::area` reaches the
/// changed `side`, and so do the bodies that make and call it. A body whose `lib` names a body
/// that reaches `side` is in the closure. Negative: with no `tm`, the impl method has no trait
/// method, and a body with no link is never in the closure.
#[test]
fn the_trait_item_of_the_compiler_and_the_bodies_that_library_code_runs_join_the_closure() {
    let (old, new) = (side("one", Some("k::Shape::area")), side("two", Some("k::Shape::area")));
    let reach = closure_config(&EquivSide::new(&old), &EquivSide::new(&new), &[]);
    for name in ["k::side", "k::total::{closure#0}", "k::total", "k::report", "k::copy"] {
        assert!(reach.must_inline.contains(name), "{name} is not in the closure");
    }
    assert!(!reach.must_inline.contains("k::alone"));
    let (old, new) = (side("one", None), side("two", None));
    let reach = closure_config(&EquivSide::new(&old), &EquivSide::new(&new), &[]);
    assert!(!reach.must_inline.contains("k::report"));
    assert!(reach.must_inline.contains("k::copy"));
}

/// [R148-2] A body whose calls the compiler resolves (no `indirect` entry) names the instance of
/// each call: its call of the trait method `k::Shape::area` reaches no impl method, so the
/// closure is not in the closure of the changed `side`.
#[test]
fn a_resolved_call_of_a_trait_method_reaches_no_other_impl() {
    let resolved = |text: &str| {
        let mut records = side(text, Some("k::Shape::area"));
        for record in &mut records {
            record.indirect.clear();
        }
        records
    };
    let (old, new) = (resolved("one"), resolved("two"));
    let reach = closure_config(&EquivSide::new(&old), &EquivSide::new(&new), &[]);
    assert!(!reach.must_inline.contains("k::total::{closure#0}"));
    assert!(reach.must_inline.contains("k::copy"));
}
