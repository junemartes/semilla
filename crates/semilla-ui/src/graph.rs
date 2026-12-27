//! Queries on the workspace graph: call paths, impact, and neighbors.

use std::collections::{BTreeSet, VecDeque};

use semilla_core::view::GraphNodeKind;

use crate::ctx::Ctx;

/// The maximum number of paths that a path query returns.
pub const MAX_PATHS: usize = 50;
/// The maximum number of calls in one path.
pub const MAX_PATH_LEN: usize = 16;

/// The call paths from `from` to `to`, as lists of node IDs. The second value is true if the
/// search stopped at a limit.
#[must_use]
pub fn call_paths(ctx: &Ctx, from: &str, to: &str) -> (Vec<Vec<String>>, bool) {
    let mut paths = Vec::new();
    let mut truncated = false;
    let mut stack = vec![from.to_string()];
    walk(ctx, to, &mut stack, &mut paths, &mut truncated);
    (paths, truncated)
}

fn walk(ctx: &Ctx, to: &str, stack: &mut Vec<String>, paths: &mut Vec<Vec<String>>, truncated: &mut bool) {
    let current = stack.last().cloned().unwrap_or_default();
    if current == to {
        paths.push(stack.clone());
        return;
    }
    if stack.len() > MAX_PATH_LEN {
        *truncated = true;
        return;
    }
    for next in ctx.callees.get(&current).into_iter().flatten() {
        if paths.len() >= MAX_PATHS {
            *truncated = true;
            return;
        }
        if stack.contains(next) {
            continue;
        }
        stack.push(next.clone());
        walk(ctx, to, stack, paths, truncated);
        stack.pop();
    }
}

/// The entry points of the graph: `main`, `pub` items, and (only with `tests`) test functions.
#[must_use]
pub fn entry_points(ctx: &Ctx, tests: bool) -> Vec<String> {
    ctx.data
        .graph
        .nodes
        .iter()
        .filter(|node| node.entry && matches!(node.kind, GraphNodeKind::Function) && (tests || !node.test))
        .map(|node| node.id.clone())
        .collect()
}

/// All the functions that can reach `id` through call edges (the impact overlay).
#[must_use]
pub fn transitive_callers(ctx: &Ctx, id: &str) -> BTreeSet<String> {
    let mut seen = BTreeSet::new();
    let mut queue = VecDeque::from([id.to_string()]);
    while let Some(current) = queue.pop_front() {
        for caller in ctx.callers.get(&current).into_iter().flatten() {
            if caller != id && seen.insert(caller.clone()) {
                queue.push_back(caller.clone());
            }
        }
    }
    seen
}

/// Finds a graph node for a symbol that the user typed: the exact ID, then an ID that ends with
/// `::symbol`, then a node with the same label.
#[must_use]
pub fn resolve(ctx: &Ctx, symbol: &str) -> Option<String> {
    let symbol = symbol.trim();
    if ctx.graph_node(symbol).is_some() {
        return Some(symbol.to_string());
    }
    let suffix = format!("::{symbol}");
    let mut found: Vec<&str> = ctx
        .data
        .graph
        .nodes
        .iter()
        .map(|node| node.id.as_str())
        .filter(|id| id.ends_with(&suffix))
        .collect();
    if found.is_empty() {
        found = ctx
            .data
            .graph
            .nodes
            .iter()
            .filter(|node| node.label == symbol)
            .map(|node| node.id.as_str())
            .collect();
    }
    found.sort_by_key(|id| id.len());
    found.first().map(std::string::ToString::to_string)
}
