//! A hand-made data set for the demo and the tests.
//!
//! The workspace `shop` has two crates: `shop_core` (a library) and `shop_cli` (a binary).
//! The change set has three groups, as in the example of design section 11.3:
//!
//! - G1 `fix`: return 0 for an empty cart, with two renames and a new test.
//! - G2 `api`: return `Result` from `Cart::total`, with one uncovered difference.
//! - G3 `refactor`: extract the price of a line into a `billing` module, with one refuted claim.

use std::collections::BTreeMap;

use serde_json::Value;

use semilla_core::view::{FlowEdge, FlowGraph, FlowKind, FlowNode, Status};
use semilla_core::{Category, Claim, ClaimResult, ClaimStatus, Role, Step, Subgroup};

use crate::{SourcePair, UiData};

mod changeset;
mod graph;
mod report;
mod tree;

pub use changeset::demo_changeset;
pub use graph::demo_graph;
pub use report::demo_report;
pub use tree::demo_tree;

const TOTAL: &str = "shop_core::cart::Cart::total";

fn claim(id: &str, op: &str, at: Option<&str>, args: Value) -> Claim {
    Claim {
        id: id.to_string(),
        op: op.to_string(),
        at: at.map(|at| at.parse().expect("the fixture anchors are valid")),
        args: match args {
            Value::Object(map) => map,
            _ => serde_json::Map::default(),
        },
    }
}

fn result(claim: &str, step: usize, status: ClaimStatus, category: Option<Category>) -> ClaimResult {
    ClaimResult {
        build_code: None,
        claim: claim.to_string(),
        step,
        status,
        category,
        effect: None,
        witness: None,
        hint: None,
        before: None,
        after: None,
        affected: Vec::new(),
        complete_calls: Vec::new(),
    }
}

fn verified(claim: &str, step: usize, proof: &str, category: Category) -> ClaimResult {
    result(claim, step, ClaimStatus::Verified { proof: proof.to_string() }, Some(category))
}

fn texts(mut result: ClaimResult, before: &str, after: &str) -> ClaimResult {
    result.before = (!before.is_empty()).then(|| before.to_string());
    result.after = (!after.is_empty()).then(|| after.to_string());
    result
}

fn step(index: usize, intent: &str, claims: Vec<Claim>) -> Step {
    Step {
        index,
        intent: intent.to_string(),
        claims,
        tree_before: format!("{:040x}", index * 0x1111),
        tree_after: format!("{:040x}", (index + 1) * 0x1111),
        reasons: BTreeMap::default(),
        syntax_only: false,
        build_check: None,
        agent: semilla_core::AgentFacts::default(),
        tags: Vec::new(),
        configurations: None,
    }
}

fn subgroup(group: &str, role: Role, title: &str, claims: &[&str], edited: bool, why: &str) -> Subgroup {
    // The engine gives each subgroup the ID `<group>:<role>`.
    let role_name = serde_json::to_value(role)
        .ok()
        .and_then(|value| value.as_str().map(str::to_string))
        .unwrap_or_default();
    Subgroup {
        id: format!("{group}:{role_name}"),
        group: group.to_string(),
        role,
        title: title.to_string(),
        why: why.to_string(),
        claims: claims.iter().map(std::string::ToString::to_string).collect(),
        edited,
        new_claims: Vec::new(),
    }
}

fn flow_node(id: &str, label: &str, kind: FlowKind, status: Status, anchor: Option<&str>) -> FlowNode {
    FlowNode {
        id: id.to_string(),
        label: label.to_string(),
        kind,
        status,
        anchor: anchor.map(str::to_string),
    }
}

fn flow_edge(from: &str, to: &str, label: Option<&str>, status: Status) -> FlowEdge {
    FlowEdge {
        from: from.to_string(),
        to: to.to_string(),
        label: label.map(str::to_string),
        status,
    }
}

/// Builds two flow views: `Cart::total` and `shop_cli::run`.
#[must_use]
pub fn demo_flows() -> Vec<FlowGraph> {
    use FlowKind::{Branch, Entry, Exit, Loop, Statement, Stub, Summary};
    use Status::{Added, Changed, Extracted, Removed, Same, Uncovered};
    let t = |path: &str| format!("{TOTAL}/{path}");
    let total = FlowGraph {
        function: TOTAL.to_string(),
        breadcrumb: vec!["shop_core".into(), "cart".into(), "Cart::total".into()],
        nodes: vec![
            flow_node("n0", "from: shop_cli::run", Stub, Same, Some("shop_cli::run")),
            flow_node("n1", "from: report::summary", Stub, Uncovered, Some("shop_core::report::summary")),
            flow_node("n2", "entry: Cart::total", Entry, Same, None),
            flow_node("n3", "if self.items.is_empty()", Branch, Added, Some(&t("S0"))),
            flow_node("n4", "return Ok(0)", Exit, Added, Some(&t("S0"))),
            flow_node("n5", "let mut sum = 0", Statement, Same, Some(&t("S1"))),
            flow_node("n6", "for item in &self.items", Loop, Changed, Some(&t("S2"))),
            flow_node("n7", "item.qty ⟦>⟧→⟦>=⟧ MAX_QTY", Branch, Changed, Some(&t("S2/body/S0"))),
            flow_node("n8", "continue", Statement, Removed, Some(&t("S2/body/S0/then/S0"))),
            flow_node("n9", "return Err(CartError::TooMany)", Exit, Added, Some(&t("S2/body/S0/then/S1"))),
            flow_node("n10", "sum += line_total(item)", Statement, Extracted, Some(&t("S2/body/S1"))),
            flow_node("n11", "to: billing::line_total", Stub, Extracted, Some("shop_core::billing::line_total")),
            flow_node("n12", "return Ok(sum)", Exit, Changed, Some(&t("tail"))),
        ],
        edges: vec![
            flow_edge("n0", "n2", None, Same),
            flow_edge("n1", "n2", None, Same),
            flow_edge("n2", "n3", None, Added),
            flow_edge("n3", "n4", Some("yes"), Added),
            flow_edge("n3", "n5", Some("no"), Added),
            flow_edge("n5", "n6", None, Same),
            flow_edge("n6", "n7", Some("next"), Same),
            flow_edge("n7", "n8", Some("yes"), Removed),
            flow_edge("n8", "n6", None, Removed),
            flow_edge("n7", "n9", Some("yes"), Added),
            flow_edge("n7", "n10", Some("no"), Same),
            flow_edge("n10", "n11", Some("call"), Added),
            flow_edge("n10", "n6", None, Same),
            flow_edge("n6", "n12", Some("done"), Same),
        ],
    };
    let run = FlowGraph {
        function: "shop_cli::run".to_string(),
        breadcrumb: vec!["shop_cli".into(), "run".into()],
        nodes: vec![
            flow_node("n0", "from: main", Stub, Same, Some("shop_cli::main")),
            flow_node("n1", "entry: run", Entry, Same, None),
            flow_node(
                "n2",
                "let cart = load_cart(&path)⟦.unwrap()⟧→⟦?⟧",
                Statement,
                Changed,
                Some("shop_cli::run/S0"),
            ),
            flow_node("n3", "to: load_cart", Stub, Same, Some("shop_cli::load_cart")),
            flow_node("n4", "return Err (from ?)", Exit, Added, Some("shop_cli::run/S0")),
            flow_node("n5", "let total = cart.total()⟦⟧→⟦?⟧", Statement, Changed, Some("shop_cli::run/S1")),
            flow_node("n6", "to: Cart::total", Stub, Changed, Some(TOTAL)),
            flow_node("n7", "return Err (from ?)", Exit, Added, Some("shop_cli::run/S1")),
            flow_node("n8", "… 1 statement unchanged", Summary, Same, Some("shop_cli::run/S2")),
            flow_node("n9", "to: report::summary", Stub, Uncovered, Some("shop_core::report::summary")),
            flow_node("n10", "return Ok(())", Exit, Same, None),
        ],
        edges: vec![
            flow_edge("n0", "n1", None, Same),
            flow_edge("n1", "n2", None, Same),
            flow_edge("n2", "n3", Some("call"), Same),
            flow_edge("n2", "n4", Some("err"), Added),
            flow_edge("n2", "n5", Some("ok"), Same),
            flow_edge("n5", "n6", Some("call"), Changed),
            flow_edge("n5", "n7", Some("err"), Added),
            flow_edge("n5", "n8", Some("ok"), Same),
            flow_edge("n8", "n9", Some("call"), Same),
            flow_edge("n8", "n10", None, Same),
        ],
    };
    vec![total, run]
}

fn pair(before: Option<&str>, after: Option<&str>) -> SourcePair {
    SourcePair {
        before: before.map(str::to_string),
        after: after.map(str::to_string),
    }
}

/// Builds the source text before and after, by anchor text.
#[must_use]
pub fn demo_sources() -> BTreeMap<String, SourcePair> {
    let mut sources = BTreeMap::new();
    let mut add = |key: &str, value: SourcePair| {
        sources.insert(key.to_string(), value);
    };
    add(
        TOTAL,
        pair(
            Some(
                "/// The sum of all line prices.\npub fn sum(&self) -> u32 {\n    let mut sum = 0;\n    for item in &self.items {\n        if item.qty > MAX_QTY {\n            continue;\n        }\n        sum += item.price * item.qty;\n    }\n    sum\n}",
            ),
            Some(
                "/// The sum of all line prices.\npub fn total(&self) -> Result<u32, CartError> {\n    if self.items.is_empty() {\n        return Ok(0);\n    }\n    let mut sum = 0;\n    for item in &self.items {\n        if item.qty >= MAX_QTY {\n            return Err(CartError::TooMany(item.qty));\n        }\n        sum += billing::line_total(item);\n    }\n    Ok(sum)\n}",
            ),
        ),
    );
    add(
        &format!("{TOTAL}/S2/body/S0/cond"),
        pair(Some("item.qty > MAX_QTY"), Some("item.qty >= MAX_QTY")),
    );
    add(
        "shop_core::cart::Cart::len",
        pair(
            Some("pub fn count(&self) -> usize {\n    self.items.len()\n}"),
            Some("pub fn len(&self) -> usize {\n    self.items.len()\n}"),
        ),
    );
    add(
        "shop_core::cart::CartError",
        pair(
            None,
            Some(
                "#[derive(Debug, PartialEq, thiserror::Error)]\npub enum CartError {\n    #[error(\"quantity {0} is over the limit\")]\n    TooMany(u32),\n}",
            ),
        ),
    );
    add(
        "shop_core::cart::tests::empty_cart_total",
        pair(
            None,
            Some("#[test]\nfn empty_cart_total() {\n    assert_eq!(Cart::default().total(), Ok(0));\n}"),
        ),
    );
    let len_test = "#[test]\nfn len_counts_items() {\n    let cart = Cart::with_items(vec![Item::new(10, 2)]);\n    assert_eq!(cart.len(), 1);\n}";
    add("shop_core::cart::tests::len_counts_items", pair(Some(len_test), Some(len_test)));
    add(
        "shop_core::billing::line_total",
        pair(
            None,
            Some(
                "pub fn line_total(item: &Item) -> u32 {\n    let base = item.price * item.qty;\n    if item.discount != 0.0 {\n        base - item.discount\n    } else {\n        base\n    }\n}",
            ),
        ),
    );
    add(
        "shop_core::report::summary",
        pair(
            Some("pub fn summary(cart: &Cart) -> String {\n    let total = cart.total();\n    format_line(\"total\", total)\n}"),
            Some("pub fn summary(cart: &Cart) -> String {\n    let total = cart.total().unwrap_or(0);\n    format_line(\"total\", total)\n}"),
        ),
    );
    add(
        "shop_core::report::legacy_total",
        pair(
            Some("pub fn legacy_total(cart: &Cart) -> u32 {\n    cart.total().checked_add(0).expect(\"total\")\n}"),
            None,
        ),
    );
    let format_line = "fn format_line(name: &str, value: u32) -> String {\n    let bytes = format!(\"{name}: {value}\").into_bytes();\n    // SAFETY: format! gives valid UTF-8.\n    unsafe { String::from_utf8_unchecked(bytes) }\n}";
    add("shop_core::report::format_line", pair(Some(format_line), Some(format_line)));
    let main = "fn main() {\n    let path = std::env::args().nth(1).unwrap_or_else(|| \"cart.json\".into());\n    if let Err(error) = run(&path) {\n        eprintln!(\"error: {error}\");\n        std::process::exit(1);\n    }\n}";
    add("shop_cli::main", pair(Some(main), Some(main)));
    add(
        "shop_cli::run",
        pair(
            Some(
                "fn run(path: &str) -> Result<(), Box<dyn Error>> {\n    let cart = load_cart(&path).unwrap();\n    let total = cart.total();\n    println!(\"{}\", report::summary(&cart));\n    Ok(())\n}",
            ),
            Some(
                "fn run(path: &str) -> Result<(), Box<dyn Error>> {\n    let cart = load_cart(&path)?;\n    let total = cart.total()?;\n    println!(\"{}\", report::summary(&cart));\n    Ok(())\n}",
            ),
        ),
    );
    let load = "fn load_cart(path: &str) -> Result<Cart, Box<dyn Error>> {\n    let text = std::fs::read_to_string(path)?;\n    Ok(serde_json::from_str(&text)?)\n}";
    add("shop_cli::load_cart", pair(Some(load), Some(load)));
    add(
        "shop_core/Cargo.toml",
        pair(
            Some("[dependencies]\nserde = \"1\""),
            Some("[dependencies]\nserde = \"1\"\nthiserror = \"2.0\""),
        ),
    );
    sources
}

/// Builds the full demo data set.
#[must_use]
pub fn demo_data() -> UiData {
    UiData {
        changeset: demo_changeset(),
        report: demo_report(),
        tree: demo_tree(),
        flows: demo_flows(),
        graph: demo_graph(),
        sources: demo_sources(),
        fact_sources: BTreeMap::default(),
    }
}
