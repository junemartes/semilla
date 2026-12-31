//! The change tree of the demo data set.

use semilla_core::view::{Status, TreeNode};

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
    fn summary(self, summary: &str) -> Self;
    fn children(self, children: Vec<TreeNode>) -> Self;
}

impl TreeExt for TreeNode {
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
        .summary("8 semantics · 1 extract · 1 rename")
        .children(vec![
            tree(&t("signature"), "signature", Status::Changed),
            tree(&t("S0"), "if self.items.is_empty() { return Ok(0) }", Status::Added),
            tree(&t("S1"), "let mut sum = 0;", Status::Same),
            tree(&t("S2"), "for item in &self.items", Status::Changed)
                .summary("3 semantics · 1 extract")
                .children(vec![
                    tree(&t("S2/body/S0"), "if item.qty >= MAX_QTY …", Status::Changed).children(vec![
                        tree(&t("S2/body/S0/cond"), "cond", Status::Changed),
                        tree(&t("S2/body/S0/then/S0"), "continue;", Status::Removed),
                        tree(&t("S2/body/S0/then/S1"), "return Err(CartError::TooMany(item.qty));", Status::Added),
                    ]),
                    tree(&t("S2/body/S1"), "sum += item.price * item.qty  →  line_total(item)", Status::Moved),
                ]),
            tree(&t("tail"), "tail", Status::Changed),
        ])
}

/// The tree of the module `cart`.
fn cart_tree() -> TreeNode {
    tree("shop_core::cart", "mod cart", Status::Changed)
        .summary("10 code different · 3 code equal")
        .children(vec![
            total_tree(),
            tree("shop_core::cart::Cart::len", "fn Cart::count → Cart::len", Status::Moved),
            tree("shop_core::cart::CartError", "enum CartError", Status::Added),
            tree("shop_core::cart::tests", "mod tests", Status::Changed)
                .summary("1 new test")
                .children(vec![
                    tree("shop_core::cart::tests::empty_cart_total", "fn empty_cart_total", Status::Added),
                    tree("shop_core::cart::tests::len_counts_items", "fn len_counts_items", Status::Same),
                ]),
            tree("shop_core::cart::Cart", "struct Cart", Status::Same),
            tree("shop_core::cart::MAX_QTY", "const MAX_QTY", Status::Same),
        ])
}

/// The tree of the module `billing`.
fn billing_tree() -> TreeNode {
    tree("shop_core::billing", "mod billing", Status::Added).children(vec![
        tree("shop_core::billing::line_total", "fn line_total   ⤴ from Cart::total", Status::Moved)
            .summary("1 other")
            .children(vec![tree("shop_core::billing::line_total/S0", "if item.discount …", Status::Changed)]),
    ])
}

/// The tree of the module `report`.
fn report_tree() -> TreeNode {
    tree("shop_core::report", "mod report", Status::Changed)
        .summary("1 removed · 1 changed")
        .children(vec![
            tree("shop_core::report::summary", "fn summary", Status::Changed).children(vec![tree(
                "shop_core::report::summary/S0",
                "let total = …",
                Status::Changed,
            )]),
            tree("shop_core::report::legacy_total", "fn legacy_total", Status::Removed),
            tree("shop_core::report::format_line", "fn format_line", Status::Same),
        ])
}

/// The tree of the crate `shop_core`.
fn core_tree() -> TreeNode {
    tree("shop_core", "crate shop_core", Status::Changed)
        .summary("11 code different · 3 code equal · 1 no code")
        .children(vec![
            cart_tree(),
            billing_tree(),
            report_tree(),
            tree("shop_core/Cargo.toml", "Cargo.toml", Status::Changed),
        ])
}

/// The tree of the crate `shop_cli`.
fn cli_tree() -> TreeNode {
    tree("shop_cli", "crate shop_cli", Status::Changed).summary("2 semantics").children(vec![
        tree("shop_cli::run", "fn run", Status::Changed).summary("2 semantics").children(vec![
            tree("shop_cli::run/S0", "let cart = …", Status::Changed),
            tree("shop_cli::run/S1", "let total = …", Status::Changed),
            tree("shop_cli::run/S2", "println!(\"{}\", report::summary(&cart))", Status::Same),
        ]),
        tree("shop_cli::main", "fn main", Status::Same),
        tree("shop_cli::load_cart", "fn load_cart", Status::Same),
    ])
}
