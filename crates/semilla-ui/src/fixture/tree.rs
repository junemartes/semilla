//! The change tree of the demo data set.

use semilla_core::view::{Status, TreeNode};
use semilla_core::{Category, Compare};

use super::TOTAL;

fn tree(id: &str, label: &str, status: Status) -> TreeNode {
    TreeNode {
        id: id.to_string(),
        label: label.to_string(),
        status,
        category: None,
        compare: None,
        build_code: None,
        claims: Vec::new(),
        diff: None,
        steps: Vec::new(),
        summary: None,
        children: Vec::new(),
    }
}

trait TreeExt {
    fn mark(self, category: Category, compare: Compare) -> Self;
    fn claims(self, claims: &[&str]) -> Self;
    fn diff(self, diff: &str) -> Self;
    fn summary(self, summary: &str) -> Self;
    fn children(self, children: Vec<TreeNode>) -> Self;
}

impl TreeExt for TreeNode {
    fn mark(mut self, category: Category, compare: Compare) -> Self {
        (self.category, self.compare) = (Some(category), Some(compare));
        self
    }
    fn claims(mut self, claims: &[&str]) -> Self {
        self.claims = claims.iter().map(std::string::ToString::to_string).collect();
        self
    }
    fn diff(mut self, diff: &str) -> Self {
        self.diff = Some(diff.to_string());
        self
    }
    fn summary(mut self, summary: &str) -> Self {
        self.summary = Some(summary.to_string());
        self
    }
    fn children(mut self, children: Vec<TreeNode>) -> Self {
        self.children = children;
        self
    }
}

/// Builds the change tree of the whole change set (design section 11.4).
#[must_use]
pub fn demo_tree() -> TreeNode {
    tree("shop", "workspace shop", Status::Changed).children(vec![core_tree(), cli_tree()])
}

/// The tree of `Cart::total`.
fn total_tree() -> TreeNode {
    let t = |path: &str| format!("{TOTAL}/{path}");
    tree(TOTAL, "fn Cart::sum → Cart::total", Status::Changed)
        .claims(&["c1"])
        .summary("8 semantics · 1 extract · 1 rename")
        .children(vec![
            tree(&t("signature"), "signature", Status::Changed)
                .mark(Category::Semantics, Compare::CodeDifferent)
                .claims(&["c10"])
                .diff("⟦-> u32⟧→⟦-> Result<u32, CartError>⟧"),
            tree(&t("S0"), "if self.items.is_empty() { return Ok(0) }", Status::Added)
                .mark(Category::Semantics, Compare::CodeDifferent)
                .claims(&["c3", "c12"]),
            tree(&t("S1"), "let mut sum = 0;", Status::Same),
            tree(&t("S2"), "for item in &self.items", Status::Changed)
                .summary("3 semantics · 1 extract")
                .children(vec![
                    tree(&t("S2/body/S0"), "if item.qty >= MAX_QTY …", Status::Changed)
                        .mark(Category::Semantics, Compare::CodeDifferent)
                        .children(vec![
                            tree(&t("S2/body/S0/cond"), "cond", Status::Changed)
                                .mark(Category::Semantics, Compare::CodeDifferent)
                                .claims(&["c4"])
                                .diff("item.qty ⟦>⟧→⟦>=⟧ MAX_QTY"),
                            tree(&t("S2/body/S0/then/S0"), "continue;", Status::Removed)
                                .mark(Category::Semantics, Compare::CodeDifferent)
                                .claims(&["c13"]),
                            tree(&t("S2/body/S0/then/S1"), "return Err(CartError::TooMany(item.qty));", Status::Added)
                                .mark(Category::Semantics, Compare::CodeDifferent)
                                .claims(&["c14"]),
                        ]),
                    tree(&t("S2/body/S1"), "sum += item.price * item.qty  →  line_total(item)", Status::Extracted)
                        .mark(Category::Semantics, Compare::CodeEqual)
                        .claims(&["c6"]),
                ]),
            tree(&t("tail"), "tail", Status::Changed)
                .mark(Category::Semantics, Compare::CodeDifferent)
                .claims(&["c11"])
                .diff("⟦sum⟧→⟦Ok(sum)⟧"),
        ])
}

/// The tree of the module `cart`.
fn cart_tree() -> TreeNode {
    tree("shop_core::cart", "mod cart", Status::Changed)
        .summary("10 code different · 3 code equal")
        .children(vec![
            total_tree(),
            tree("shop_core::cart::Cart::len", "fn Cart::count → Cart::len", Status::Moved)
                .mark(Category::Rename, Compare::CodeEqual)
                .claims(&["c2"]),
            tree("shop_core::cart::CartError", "enum CartError", Status::Added)
                .mark(Category::Semantics, Compare::CodeDifferent)
                .claims(&["c9"]),
            tree("shop_core::cart::tests", "mod tests", Status::Changed)
                .summary("1 new test")
                .children(vec![
                    tree("shop_core::cart::tests::empty_cart_total", "fn empty_cart_total", Status::Added)
                        .mark(Category::Semantics, Compare::CodeDifferent)
                        .claims(&["c5"]),
                    tree("shop_core::cart::tests::len_counts_items", "fn len_counts_items", Status::Same),
                ]),
            tree("shop_core::cart::Cart", "struct Cart", Status::Same),
            tree("shop_core::cart::MAX_QTY", "const MAX_QTY", Status::Same),
        ])
}

/// The tree of the module `billing`.
fn billing_tree() -> TreeNode {
    tree("shop_core::billing", "mod billing", Status::Added).children(vec![
        tree("shop_core::billing::line_total", "fn line_total   ⤴ from Cart::total", Status::Extracted)
            .mark(Category::Move, Compare::CodeEqual)
            .claims(&["c7"])
            .summary("1 other")
            .children(vec![
                tree("shop_core::billing::line_total/S0", "if item.discount …", Status::Changed)
                    .claims(&["c8"])
                    .diff("if ⟦item.discount == 0.0⟧→⟦item.discount != 0.0⟧, branches swapped"),
            ]),
    ])
}

/// The tree of the module `report`.
fn report_tree() -> TreeNode {
    tree("shop_core::report", "mod report", Status::Changed)
        .summary("1 uncovered · 1 semantics")
        .children(vec![
            tree("shop_core::report::summary", "fn summary", Status::Uncovered).children(vec![
                tree("shop_core::report::summary/S0", "let total = …", Status::Uncovered).diff("⟦cart.total()⟧→⟦cart.total().unwrap_or(0)⟧"),
            ]),
            tree("shop_core::report::legacy_total", "fn legacy_total", Status::Removed)
                .mark(Category::Semantics, Compare::CodeDifferent)
                .claims(&["c18"]),
            tree("shop_core::report::format_line", "fn format_line", Status::Same),
        ])
}

/// The tree of the crate `shop_core`.
fn core_tree() -> TreeNode {
    tree("shop_core", "crate shop_core", Status::Changed)
        .summary("11 code different · 3 code equal · 1 no code · 1 uncovered")
        .children(vec![
            cart_tree(),
            billing_tree(),
            report_tree(),
            tree("shop_core/Cargo.toml", "Cargo.toml", Status::Changed)
                .mark(Category::Manifest, Compare::NoCode)
                .claims(&["c15"])
                .diff("⟦⟧→⟦thiserror = \"2.0\"⟧"),
        ])
}

/// The tree of the crate `shop_cli`.
fn cli_tree() -> TreeNode {
    tree("shop_cli", "crate shop_cli", Status::Changed).summary("2 semantics").children(vec![
        tree("shop_cli::run", "fn run", Status::Changed).summary("2 semantics").children(vec![
            tree("shop_cli::run/S0", "let cart = …", Status::Changed)
                .mark(Category::Semantics, Compare::CodeDifferent)
                .claims(&["c17"])
                .diff("load_cart(&path)⟦.unwrap()⟧→⟦?⟧"),
            tree("shop_cli::run/S1", "let total = …", Status::Changed)
                .mark(Category::Semantics, Compare::CodeDifferent)
                .claims(&["c16"])
                .diff("cart.total()⟦⟧→⟦?⟧"),
            tree("shop_cli::run/S2", "println!(\"{}\", report::summary(&cart))", Status::Same),
        ]),
        tree("shop_cli::main", "fn main", Status::Same),
        tree("shop_cli::load_cart", "fn load_cart", Status::Same),
    ])
}
