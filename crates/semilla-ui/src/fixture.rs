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
        type_checks: Vec::new(),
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
        graph: demo_graph(),
        sources: demo_sources(),
    }
}
