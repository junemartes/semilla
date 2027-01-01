//! The HTTP API (design section 11.10) and the static files.
//!
//! Node IDs contain `::` and `/`. The routes accept them URL-encoded (`%2F`) and also plain,
//! because the node routes take the rest of the path.

use std::fmt::Write as _;
use std::sync::Arc;

use axum::Router;
use axum::extract::{Path, Query, State};
use axum::http::{StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use serde::Deserialize;
use serde_json::{Value, json};

use semilla_core::view::TreeNode;

use crate::ctx::{Ctx, item_of};
use crate::summary::ChangeSetSummary;
use crate::{assets, graph, search};

type Shared = Arc<Ctx>;

/// A JSON response (batch 5k, A2). The JSON escape is sufficient for a control character. The
/// response also gives each other hidden character (a bidirectional control, a zero-width
/// character) as a `\uXXXX` escape of JSON, so the data has no raw hidden character. The UI
/// escapes each text again at output.
struct Json<T>(T);

impl<T: serde::Serialize> IntoResponse for Json<T> {
    fn into_response(self) -> Response {
        match serde_json::to_string(&self.0) {
            Ok(body) => ([(header::CONTENT_TYPE, "application/json")], json_hidden(&body)).into_response(),
            Err(error) => (StatusCode::INTERNAL_SERVER_ERROR, error.to_string()).into_response(),
        }
    }
}

/// A hidden character is legal only in a string of JSON: there, `\uXXXX` has the same value.
fn json_hidden(body: &str) -> String {
    let mut out = String::with_capacity(body.len());
    for c in body.chars() {
        if semilla_core::text::is_hidden(c) && c != '\n' {
            let _ = write!(out, "\\u{:04x}", c as u32);
        } else {
            out.push(c);
        }
    }
    out
}

/// An API error: a status code and a JSON body `{"error": "..."}`.
struct ApiError(StatusCode, String);

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.0, Json(json!({ "error": self.1 }))).into_response()
    }
}

fn not_found(what: impl std::fmt::Display) -> ApiError {
    ApiError(StatusCode::NOT_FOUND, format!("not found: {what}"))
}

type ApiResult = Result<Json<Value>, ApiError>;

pub(crate) fn router(ctx: Ctx) -> Router {
    Router::new()
        .route("/api/changeset", get(changeset))
        .route("/api/search", get(search_handler))
        .route("/api/node/{*rest}", get(node))
        .route("/api/path", get(path))
        .route("/api/source/{*id}", get(source))
        .route("/api/tree", get(tree))
        .fallback(static_file)
        .with_state(Arc::new(ctx))
}

async fn changeset(State(ctx): State<Shared>) -> ApiResult {
    Ok(Json(serde_json::to_value(ChangeSetSummary::of(&ctx)).unwrap_or(Value::Null)))
}

#[derive(Deserialize)]
struct SearchParams {
    #[serde(default)]
    q: String,
}

async fn search_handler(State(ctx): State<Shared>, Query(params): Query<SearchParams>) -> ApiResult {
    Ok(Json(serde_json::to_value(search::search(&ctx, &params.q)).unwrap_or(Value::Null)))
}

/// A tree node without its children, with the number of children.
fn shallow(node: &TreeNode) -> Value {
    json!({
        "id": node.id,
        "label": node.label,
        "status": node.status,
        "marker": node.status.marker(),
        "summary": node.summary,
        "child_count": node.children.len(),
    })
}

async fn node(State(ctx): State<Shared>, Path(rest): Path<String>) -> ApiResult {
    let rest = rest.trim_start_matches('/');
    if let Some(id) = rest.strip_suffix("/children") {
        return node_children(&ctx, id);
    }
    if let Some(id) = rest.strip_suffix("/neighbors") {
        return node_neighbors(&ctx, id);
    }
    node_info(&ctx, rest)
}

fn node_info(ctx: &Ctx, id: &str) -> ApiResult {
    let graph_node = ctx.graph_node(id);
    let tree_node = ctx.tree_node(id);
    let source = ctx.data.sources.get(id);
    if graph_node.is_none() && tree_node.is_none() && source.is_none() {
        return Err(not_found(format!("node {id}")));
    }
    let (source_key, pair) = ctx.source(id).map_or((None, None), |(key, pair)| (Some(key.to_string()), Some(pair)));
    let label = graph_node
        .map(|node| node.label.clone())
        .or_else(|| tree_node.map(|node| node.label.clone()))
        .unwrap_or_else(|| crate::ctx::last_segment(id).to_string());
    let kind = graph_node
        .and_then(|node| serde_json::to_value(node.kind).ok())
        .unwrap_or_else(|| Value::String(if id.contains('/') { "statement" } else { "item" }.to_string()));
    let parent = graph_node
        .and_then(|node| node.parent.clone())
        .or_else(|| ctx.tree_parent(id).map(|node| node.id.clone()))
        .or_else(|| id.rsplit_once('/').map(|(parent, _)| parent.to_string()));
    Ok(Json(json!({
        "id": id,
        "label": label,
        "kind": kind,
        "status": graph_node.map(|node| node.status).or(tree_node.map(|node| node.status)),
        "graph": graph_node,
        "tree": tree_node.map(shallow),
        "source": {
            "key": source_key,
            "before": pair.is_some_and(|pair| pair.before.is_some()),
            "after": pair.is_some_and(|pair| pair.after.is_some()),
        },
        "parent": parent,
        "breadcrumb": ctx.graph_ancestors(item_of(id)),
        "module": ctx.module_of(item_of(id)),
        "file": ctx.item_file(item_of(id)),
    })))
}

fn node_children(ctx: &Ctx, id: &str) -> ApiResult {
    let tree_node = ctx.tree_node(id);
    let graph_children: Vec<_> = ctx.data.graph.nodes.iter().filter(|node| node.parent.as_deref() == Some(id)).collect();
    if tree_node.is_none() && ctx.graph_node(id).is_none() {
        return Err(not_found(format!("node {id}")));
    }
    Ok(Json(json!({
        "id": id,
        "tree": tree_node.map_or_default(|node| node.children.iter().map(shallow).collect::<Vec<_>>()),
        "graph": graph_children,
    })))
}

fn node_neighbors(ctx: &Ctx, id: &str) -> ApiResult {
    let Some(node) = ctx.graph_node(id) else {
        return Err(not_found(format!("graph node {id}")));
    };
    let lite = |ids: &[String]| -> Vec<Value> {
        ids.iter()
            .map(|other| match ctx.graph_node(other) {
                Some(node) => json!({ "id": node.id, "label": node.label, "kind": node.kind, "status": node.status, "test": node.test }),
                None => json!({ "id": other, "label": crate::ctx::last_segment(other) }),
            })
            .collect()
    };
    let callers = ctx.callers.get(id).cloned().unwrap_or_default();
    let callee_list = ctx.callees.get(id).cloned().unwrap_or_default();
    let depends: Vec<String> = ctx
        .data
        .graph
        .edges
        .iter()
        .filter(|edge| edge.kind == semilla_core::view::GraphEdgeKind::Depends && edge.from == id)
        .map(|edge| edge.to.clone())
        .collect();
    let dependents: Vec<String> = ctx
        .data
        .graph
        .edges
        .iter()
        .filter(|edge| edge.kind == semilla_core::view::GraphEdgeKind::Depends && edge.to == id)
        .map(|edge| edge.from.clone())
        .collect();
    let children: Vec<String> = ctx
        .data
        .graph
        .nodes
        .iter()
        .filter(|other| other.parent.as_deref() == Some(id))
        .map(|other| other.id.clone())
        .collect();
    let edges: Vec<_> = ctx.data.graph.edges.iter().filter(|edge| edge.from == id || edge.to == id).collect();
    let impact: Vec<String> = graph::transitive_callers(ctx, id).into_iter().collect();
    Ok(Json(json!({
        "id": id,
        "node": node,
        "parent": node.parent,
        "callers": lite(&callers),
        "callees": lite(&callee_list),
        "depends_on": lite(&depends),
        "dependents": lite(&dependents),
        "children": lite(&children),
        "impact": impact,
        "edges": edges,
    })))
}

#[derive(Deserialize)]
struct PathParams {
    #[serde(default)]
    from: Option<String>,
    to: Option<String>,
    #[serde(default)]
    tests: Option<String>,
}

async fn path(State(ctx): State<Shared>, Query(params): Query<PathParams>) -> ApiResult {
    let ctx = &*ctx;
    let Some(to_text) = params.to.filter(|to| !to.trim().is_empty()) else {
        return Err(ApiError(StatusCode::BAD_REQUEST, "the parameter `to` is necessary".to_string()));
    };
    let to = graph::resolve(ctx, &to_text).ok_or_else(|| not_found(format!("symbol {to_text}")))?;
    let tests = params.tests.as_deref().is_some_and(|value| matches!(value, "1" | "true" | "yes"));
    let sources = match params.from.filter(|from| !from.trim().is_empty()) {
        Some(from_text) => vec![graph::resolve(ctx, &from_text).ok_or_else(|| not_found(format!("symbol {from_text}")))?],
        None => graph::entry_points(ctx, tests),
    };
    let mut paths = Vec::new();
    let mut truncated = false;
    for from in &sources {
        let (found, cut) = graph::call_paths(ctx, from, &to);
        truncated |= cut;
        paths.extend(found);
        if paths.len() >= graph::MAX_PATHS {
            paths.truncate(graph::MAX_PATHS);
            truncated = true;
            break;
        }
    }
    Ok(Json(json!({ "from": sources, "to": to, "paths": paths, "truncated": truncated })))
}

#[derive(Deserialize)]
struct SourceParams {
    #[serde(default)]
    v: Option<String>,
}

async fn source(State(ctx): State<Shared>, Path(id): Path<String>, Query(params): Query<SourceParams>) -> ApiResult {
    let id = id.trim_start_matches('/');
    let version = params.v.unwrap_or_else(|| "after".to_string());
    if version != "before" && version != "after" {
        return Err(ApiError(
            StatusCode::BAD_REQUEST,
            format!("v must be `before` or `after`, not `{version}`"),
        ));
    }
    let pick = |before: Option<&String>, after: Option<&String>| if version == "before" { before.cloned() } else { after.cloned() };
    // 1. The exact anchor in the sources.
    if let Some(pair) = ctx.data.sources.get(id) {
        let text = pick(pair.before.as_ref(), pair.after.as_ref());
        return Ok(Json(json!({ "id": id, "version": version, "key": id, "from": "sources", "text": text })));
    }
    // 2. The item of the anchor.
    if let Some((key, pair)) = ctx.source(id) {
        let text = pick(pair.before.as_ref(), pair.after.as_ref());
        return Ok(Json(json!({ "id": id, "version": version, "key": key, "from": "item", "text": text })));
    }
    Err(not_found(format!("source of {id}")))
}

async fn tree(State(ctx): State<Shared>) -> ApiResult {
    Ok(Json(serde_json::to_value(&ctx.data.tree).unwrap_or(Value::Null)))
}

async fn static_file(uri: Uri) -> Response {
    let path = uri.path();
    if path.starts_with("/api/") {
        return not_found(format!("API route {path}")).into_response();
    }
    match assets::find(path) {
        Some(asset) => (
            [(header::CONTENT_TYPE, asset.content_type), (header::CACHE_CONTROL, "no-cache")],
            asset.bytes,
        )
            .into_response(),
        None => (StatusCode::NOT_FOUND, [(header::CONTENT_TYPE, "text/plain; charset=utf-8")], "not found").into_response(),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_json_response_has_no_raw_hidden_character() {
        // Batch 5k, A2: serde gives a control character as an escape. The response gives each
        // other hidden character as an escape too. The value of the string does not change.
        let value = serde_json::json!({ "intent": "a\nb\u{1b}[8m \u{202e}c\u{200b}\u{2028}\u{feff} é" });
        let body = super::json_hidden(&serde_json::to_string(&value).unwrap());
        assert_eq!(body, r#"{"intent":"a\nb\u001b[8m \u202ec\u200b\u2028\ufeff é"}"#);
        assert_eq!(serde_json::from_str::<serde_json::Value>(&body).unwrap(), value);
    }
}
