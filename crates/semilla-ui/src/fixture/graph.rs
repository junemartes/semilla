//! The workspace graph of the demo data set.

use semilla_core::view::{GraphEdge, GraphEdgeKind, GraphNode, GraphNodeKind, Status, WorkspaceGraph};

use super::TOTAL;

#[allow(clippy::too_many_arguments)]
fn graph_node(
    id: &str,
    label: &str,
    kind: GraphNodeKind,
    parent: Option<&str>,
    status: Status,
    changes: usize,
    entry: bool,
    test: bool,
) -> GraphNode {
    GraphNode {
        file: file_of(id),
        id: id.to_string(),
        label: label.to_string(),
        kind,
        parent: parent.map(str::to_string),
        status,
        changes,
        badges: Vec::new(),
        entry,
        test,
    }
}

/// The file of a workspace item, relative to the workspace root.
fn file_of(id: &str) -> Option<String> {
    let file = if id.starts_with("shop_core::cart") {
        "shop_core/src/cart.rs"
    } else if id.starts_with("shop_core::billing") {
        "shop_core/src/billing.rs"
    } else if id.starts_with("shop_core::report") {
        "shop_core/src/report.rs"
    } else if id == "shop_core" {
        "shop_core/src/lib.rs"
    } else if id.starts_with("shop_cli") {
        "shop_cli/src/main.rs"
    } else {
        return None;
    };
    Some(file.to_string())
}

fn external(id: &str, badges: &[&str]) -> GraphNode {
    let mut node = graph_node(id, id, GraphNodeKind::External, None, Status::Same, 0, false, false);
    node.badges = badges.iter().map(std::string::ToString::to_string).collect();
    node
}

fn edge(from: &str, to: &str, kind: GraphEdgeKind, status: Status) -> GraphEdge {
    GraphEdge {
        from: from.to_string(),
        to: to.to_string(),
        kind,
        status,
    }
}

/// Builds the workspace graph: 2 crates, 5 modules, 13 items, and 3 external functions.
#[must_use]
pub fn demo_graph() -> WorkspaceGraph {
    let nodes = [crate_and_module_nodes(), core_item_nodes(), cli_and_external_nodes()].concat();
    WorkspaceGraph { nodes, edges: graph_edges() }
}

/// The nodes of the crates and the modules.
fn crate_and_module_nodes() -> Vec<GraphNode> {
    use GraphNodeKind::{Crate, Module};
    use Status::{Added, Changed};
    vec![
        graph_node("shop_core", "shop_core", Crate, None, Changed, 16, false, false),
        graph_node("shop_cli", "shop_cli", Crate, None, Changed, 2, false, false),
        graph_node("shop_core::cart", "cart", Module, Some("shop_core"), Changed, 13, false, false),
        graph_node(
            "shop_core::cart::tests",
            "tests",
            Module,
            Some("shop_core::cart"),
            Changed,
            1,
            false,
            true,
        ),
        graph_node("shop_core::billing", "billing", Module, Some("shop_core"), Added, 3, false, false),
        graph_node("shop_core::report", "report", Module, Some("shop_core"), Changed, 2, false, false),
    ]
}

/// The nodes of the items of `shop_core`.
fn core_item_nodes() -> Vec<GraphNode> {
    use GraphNodeKind::{Function, Other, Type};
    use Status::{Added, Changed, Extracted, Moved, Removed, Same, Uncovered};
    vec![
        graph_node("shop_core::cart::Cart", "Cart", Type, Some("shop_core::cart"), Same, 0, true, false),
        graph_node(
            "shop_core::cart::MAX_QTY",
            "MAX_QTY",
            Other,
            Some("shop_core::cart"),
            Same,
            0,
            true,
            false,
        ),
        graph_node(
            "shop_core::cart::CartError",
            "CartError",
            Type,
            Some("shop_core::cart"),
            Added,
            1,
            true,
            false,
        ),
        graph_node(TOTAL, "Cart::total", Function, Some("shop_core::cart"), Changed, 9, true, false),
        graph_node(
            "shop_core::cart::Cart::len",
            "Cart::len",
            Function,
            Some("shop_core::cart"),
            Moved,
            1,
            true,
            false,
        ),
        graph_node(
            "shop_core::cart::tests::empty_cart_total",
            "empty_cart_total",
            Function,
            Some("shop_core::cart::tests"),
            Added,
            1,
            true,
            true,
        ),
        graph_node(
            "shop_core::cart::tests::len_counts_items",
            "len_counts_items",
            Function,
            Some("shop_core::cart::tests"),
            Same,
            0,
            true,
            true,
        ),
        graph_node(
            "shop_core::billing::line_total",
            "line_total",
            Function,
            Some("shop_core::billing"),
            Extracted,
            3,
            true,
            false,
        ),
        graph_node(
            "shop_core::report::summary",
            "summary",
            Function,
            Some("shop_core::report"),
            Uncovered,
            1,
            true,
            false,
        ),
        graph_node(
            "shop_core::report::format_line",
            "format_line",
            Function,
            Some("shop_core::report"),
            Same,
            0,
            false,
            false,
        ),
        graph_node(
            "shop_core::report::legacy_total",
            "legacy_total",
            Function,
            Some("shop_core::report"),
            Removed,
            1,
            true,
            false,
        ),
    ]
}

/// The nodes of the items of `shop_cli` and of the external functions.
fn cli_and_external_nodes() -> Vec<GraphNode> {
    use GraphNodeKind::Function;
    use Status::{Changed, Same};
    vec![
        graph_node("shop_cli::main", "main", Function, Some("shop_cli"), Same, 0, true, false),
        graph_node("shop_cli::run", "run", Function, Some("shop_cli"), Changed, 2, false, false),
        graph_node("shop_cli::load_cart", "load_cart", Function, Some("shop_cli"), Same, 0, false, false),
        external("std::fs::read_to_string", &["err"]),
        external("serde_json::from_str", &["err"]),
        external("std::process::exit", &["never"]),
    ]
}

/// The edges of the workspace graph.
fn graph_edges() -> Vec<GraphEdge> {
    use Status::{Added, Changed, Removed, Same};
    vec![
        edge("shop_cli", "shop_core", GraphEdgeKind::Depends, Same),
        edge("shop_cli::main", "shop_cli::run", GraphEdgeKind::Call, Same),
        edge("shop_cli::main", "std::process::exit", GraphEdgeKind::Call, Same),
        edge("shop_cli::run", "shop_cli::load_cart", GraphEdgeKind::Call, Same),
        edge("shop_cli::run", TOTAL, GraphEdgeKind::Call, Changed),
        edge("shop_cli::run", "shop_core::report::summary", GraphEdgeKind::Call, Same),
        edge("shop_cli::load_cart", "std::fs::read_to_string", GraphEdgeKind::Call, Same),
        edge("shop_cli::load_cart", "serde_json::from_str", GraphEdgeKind::Call, Same),
        edge("shop_core::report::summary", TOTAL, GraphEdgeKind::Call, Changed),
        edge("shop_core::report::summary", "shop_core::report::format_line", GraphEdgeKind::Call, Same),
        edge("shop_core::report::legacy_total", TOTAL, GraphEdgeKind::Call, Removed),
        edge(TOTAL, "shop_core::billing::line_total", GraphEdgeKind::Call, Added),
        edge("shop_core::cart::tests::empty_cart_total", TOTAL, GraphEdgeKind::Call, Added),
        edge(
            "shop_core::cart::tests::len_counts_items",
            "shop_core::cart::Cart::len",
            GraphEdgeKind::Call,
            Same,
        ),
    ]
}
