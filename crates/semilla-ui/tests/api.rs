//! Integration tests: build the router with the demo data and call every endpoint.

use std::fmt::Write as _;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use serde_json::Value;
use tower::ServiceExt;

use semilla_ui::fixture::demo_data;
use semilla_ui::{UiData, router};

const TOTAL: &str = "shop_core::cart::Cart::total";

fn enc(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(byte as char),
            other => {
                let _ = write!(out, "%{other:02X}");
            }
        }
    }
    out
}

fn app() -> Router {
    router(demo_data())
}

struct Reply {
    status: StatusCode,
    content_type: String,
    body: Vec<u8>,
}

impl Reply {
    fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap_or_else(|error| panic!("bad JSON ({error}): {}", String::from_utf8_lossy(&self.body)))
    }
}

async fn call(app: &Router, uri: &str) -> Reply {
    let request = Request::builder().uri(uri).body(Body::empty()).unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let content_type = response
        .headers()
        .get(header::CONTENT_TYPE)
        .map_or_default(|value| value.to_str().unwrap().to_string());
    let body = response.into_body().collect().await.unwrap().to_bytes().to_vec();
    Reply { status, content_type, body }
}

async fn get(app: &Router, uri: &str) -> Value {
    let reply = call(app, uri).await;
    assert_eq!(reply.status, StatusCode::OK, "GET {uri}: {}", String::from_utf8_lossy(&reply.body));
    assert!(reply.content_type.starts_with("application/json"), "GET {uri}: {}", reply.content_type);
    reply.json()
}

fn ids(values: &Value) -> Vec<String> {
    values
        .as_array()
        .unwrap()
        .iter()
        .map(|value| value["id"].as_str().unwrap().to_string())
        .collect()
}

// ------------------------------------------------------------------ change set

#[tokio::test]
async fn the_change_set_has_its_result_its_counts_and_its_problems() {
    let cs = get(&app(), "/api/changeset").await;
    assert_eq!((&cs["accepted"], &cs["not_complete"]), (&Value::Bool(false), &Value::Bool(false)));
    assert_eq!((&cs["step_count"], &cs["statement_count"]), (&Value::from(7), &Value::from(0)));
    assert_eq!(
        cs["warnings"],
        serde_json::json!(["the item `shop_core::report::summary` has a new default"])
    );
    assert_eq!(cs["organization"], serde_json::json!([]));
}

#[tokio::test]
async fn the_groups_have_the_order_of_their_first_step() {
    let cs = get(&app(), "/api/changeset").await;
    // The change set has the list G1, G2, G3. G3 has the steps 4 and 5, and G2 has 6 and 7.
    assert_eq!(ids(&cs["groups"]), ["G1", "G3", "G2"]);
    let g3 = &cs["groups"][1];
    assert_eq!(
        (&g3["title"], &g3["synthetic"]),
        (&"Extract pricing into billing module".into(), &Value::Bool(false))
    );
    assert_eq!(
        g3["steps"],
        serde_json::json!([
            { "index": 4, "intent": "Extract the price of a line", "errors": [] },
            {
                "index": 5,
                "intent": "Move line_total to the billing module",
                "errors": ["the intent file does not make the tree of the step: `shop_core/src/billing.rs` differs"]
            }
        ])
    );
}

#[tokio::test]
async fn the_order_of_the_groups_is_the_order_of_the_numbers() {
    let mut data = demo_data();
    // The IDs G1, G10, G3 have a different order as text.
    data.changeset.groups[1].id = "G10".into();
    data.changeset.groups[1].steps = vec![10];
    let cs = get(&router(data), "/api/changeset").await;
    assert_eq!(ids(&cs["groups"]), ["G1", "G3", "ungrouped", "G10"]);
}

#[tokio::test]
async fn a_step_with_no_group_is_in_a_group_of_semilla() {
    let mut data = demo_data();
    data.changeset.groups.retain(|group| group.id != "G3");
    let cs = get(&router(data), "/api/changeset").await;
    let loose = &cs["groups"][1];
    assert_eq!((&loose["id"], &loose["synthetic"]), (&"ungrouped".into(), &Value::Bool(true)));
    let steps: Vec<&Value> = loose["steps"].as_array().unwrap().iter().map(|step| &step["index"]).collect();
    assert_eq!(steps, [4, 5]);
    // Negative: with each step in a group, Semilla makes no group.
    let whole = get(&app(), "/api/changeset").await;
    assert!(whole["groups"].as_array().unwrap().iter().all(|group| group["synthetic"] == false));
}

// ------------------------------------------------------------------ nodes, paths, sources

#[tokio::test]
async fn an_item_with_no_node_in_the_graph_has_the_module_of_its_path() {
    let mut data = demo_data();
    data.graph.nodes.retain(|node| node.id != TOTAL);
    let node = get(&router(data), &format!("/api/node/{}", enc(TOTAL))).await;
    assert_eq!(node["module"], "shop_core::cart");
}

#[tokio::test]
async fn node_endpoints_accept_encoded_ids() {
    let app = app();
    let node = get(&app, &format!("/api/node/{}", enc(TOTAL))).await;
    assert_eq!(node["id"], TOTAL);
    assert_eq!(node["kind"], "function");
    assert_eq!(node["status"], "changed");
    assert_eq!(node["tree"]["child_count"], 5);
    assert_eq!(node["breadcrumb"], serde_json::json!(["shop_core", "shop_core::cart", TOTAL]));

    // A statement anchor, encoded and plain.
    let statement = format!("{TOTAL}/S2/body/S0/cond");
    let encoded = get(&app, &format!("/api/node/{}", enc(&statement))).await;
    let plain = get(&app, &format!("/api/node/{statement}")).await;
    assert_eq!(encoded["id"], statement);
    assert_eq!(encoded, plain);
    assert_eq!(encoded["kind"], "statement");
    assert_eq!(encoded["file"], "shop_core/src/cart.rs");
    assert_eq!(encoded["parent"], format!("{TOTAL}/S2/body/S0"));

    let children = get(&app, &format!("/api/node/{}/children", enc(TOTAL))).await;
    assert_eq!(children["tree"].as_array().unwrap().len(), 5);
    assert_eq!(children["tree"][1]["marker"], "+");
    let module = get(&app, "/api/node/shop_core%3A%3Acart/children").await;
    assert!(ids(&module["graph"]).contains(&TOTAL.to_string()));

    let neighbors = get(&app, &format!("/api/node/{}/neighbors", enc(TOTAL))).await;
    let callers = ids(&neighbors["callers"]);
    assert!(callers.contains(&"shop_cli::run".to_string()));
    assert!(callers.contains(&"shop_core::report::summary".to_string()));
    assert_eq!(ids(&neighbors["callees"]), ["shop_core::billing::line_total"]);
    // The impact: all the functions that can reach Cart::total.
    let impact: Vec<&str> = neighbors["impact"].as_array().unwrap().iter().map(|id| id.as_str().unwrap()).collect();
    assert!(impact.contains(&"shop_cli::main"));
    assert!(impact.contains(&"shop_cli::run"));
    let crate_neighbors = get(&app, "/api/node/shop_cli/neighbors").await;
    assert_eq!(ids(&crate_neighbors["depends_on"]), ["shop_core"]);

    assert_eq!(call(&app, "/api/node/nope%3A%3Anothing").await.status, StatusCode::NOT_FOUND);
    assert_eq!(call(&app, "/api/node/nope/neighbors").await.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn path_endpoint() {
    let app = app();
    let paths = get(&app, &format!("/api/path?from=main&to={}", enc("Cart::total"))).await;
    assert_eq!(paths["to"], TOTAL);
    let list = paths["paths"].as_array().unwrap();
    assert!(list.contains(&serde_json::json!(["shop_cli::main", "shop_cli::run", TOTAL])));
    assert!(list.contains(&serde_json::json!([
        "shop_cli::main",
        "shop_cli::run",
        "shop_core::report::summary",
        TOTAL
    ])));
    // Without `from`, the paths start at the entry points. The test layer is off by default.
    let all = get(&app, &format!("/api/path?to={}", enc(TOTAL))).await;
    let starts: Vec<&str> = all["paths"].as_array().unwrap().iter().map(|path| path[0].as_str().unwrap()).collect();
    assert!(starts.contains(&"shop_cli::main"));
    assert!(!starts.contains(&"shop_core::cart::tests::empty_cart_total"));
    let with_tests = get(&app, &format!("/api/path?tests=1&to={}", enc(TOTAL))).await;
    assert!(
        with_tests["paths"]
            .as_array()
            .unwrap()
            .iter()
            .any(|path| path[0] == "shop_core::cart::tests::empty_cart_total")
    );
    assert_eq!(call(&app, "/api/path?from=main").await.status, StatusCode::BAD_REQUEST);
    assert_eq!(call(&app, "/api/path?to=nothing_here").await.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn source_endpoint() {
    let app = app();
    let before = get(&app, &format!("/api/source/{}?v=before", enc(TOTAL))).await;
    let after = get(&app, &format!("/api/source/{}?v=after", enc(TOTAL))).await;
    assert!(before["text"].as_str().unwrap().contains("pub fn sum(&self) -> u32"));
    assert!(after["text"].as_str().unwrap().contains("pub fn total(&self) -> Result<u32, CartError>"));
    assert_eq!(after["from"], "sources");
    // The default version is "after".
    assert_eq!(get(&app, &format!("/api/source/{}", enc(TOTAL))).await["text"], after["text"]);
    // A new item has no before version.
    let new = get(&app, "/api/source/shop_core%3A%3Abilling%3A%3Aline_total?v=before").await;
    assert!(new["text"].is_null());
    // An exact statement key.
    let cond = get(&app, &format!("/api/source/{}?v=after", enc(&format!("{TOTAL}/S2/body/S0/cond")))).await;
    assert_eq!(cond["text"], "item.qty >= MAX_QTY");
    // A statement with no source of its own has the source of its item.
    let item = get(&app, "/api/source/shop_cli%3A%3Arun%2FS2?v=after").await;
    assert_eq!(item["from"], "item");
    assert_eq!(item["key"], "shop_cli::run");
    assert_eq!(
        call(&app, &format!("/api/source/{}?v=middle", enc(TOTAL))).await.status,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(call(&app, "/api/source/nothing?v=after").await.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn tree_endpoint() {
    let app = app();
    let tree = get(&app, "/api/tree").await;
    let data = demo_data();
    assert_eq!(serde_json::from_value::<semilla_core::view::TreeNode>(tree).unwrap(), data.tree);
}

// ------------------------------------------------------------------ search

async fn search(app: &Router, query: &str) -> Value {
    get(app, &format!("/api/search?q={}", enc(query))).await
}

fn hit_ids(result: &Value) -> Vec<String> {
    ids(&result["results"])
}

#[tokio::test]
async fn search_fuzzy_and_text() {
    let app = app();
    let result = search(&app, "total").await;
    assert_eq!(hit_ids(&result)[0], TOTAL);
    let result = search(&app, "Cart::total").await;
    assert_eq!(hit_ids(&result)[0], TOTAL);
    // A subsequence finds the function too.
    assert!(hit_ids(&search(&app, "lntot").await).contains(&"shop_core::billing::line_total".to_string()));
    // Text search on labels and sources.
    let result = search(&app, "\"qty >= max\"").await;
    let found = hit_ids(&result);
    assert!(found.contains(&TOTAL.to_string()), "{found:?}");
    assert!(found.contains(&format!("{TOTAL}/S2/body/S0/cond")));
    let total_hit = result["results"].as_array().unwrap().iter().find(|hit| hit["id"] == TOTAL).unwrap();
    assert!(total_hit["matched"].as_array().unwrap().iter().any(|m| m == "source after"));
    assert_eq!(
        search(&app, "").await["results"].as_array().unwrap().as_slice(),
        [] as [serde_json::Value; 0]
    );
}

#[tokio::test]
async fn search_filters() {
    let app = app();
    let changed = hit_ids(&search(&app, "changed:fn").await);
    assert!(changed.contains(&"shop_cli::run".to_string()));
    assert!(!changed.contains(&"shop_cli::main".to_string()));
    assert!(!changed.contains(&"shop_core::cart".to_string()));

    // Fuzzy and a filter together.
    let combined = hit_ids(&search(&app, "line changed:fn").await);
    assert_eq!(combined[0], "shop_core::billing::line_total");
}

#[tokio::test]
async fn search_site_kinds() {
    let app = app();
    let panic = hit_ids(&search(&app, "kind:panic").await);
    assert!(panic.contains(&"shop_core::report::legacy_total".to_string()), "{panic:?}");
    assert!(!panic.contains(&"shop_cli::main".to_string()), "unwrap_or_else is not a panic site");
    let unsafe_sites = hit_ids(&search(&app, "kind:unsafe").await);
    assert!(unsafe_sites.contains(&"shop_core::report::format_line".to_string()));
    assert!(!unsafe_sites.contains(&TOTAL.to_string()));
    let err = hit_ids(&search(&app, "kind:err").await);
    for id in ["shop_cli::load_cart", "shop_cli::run", TOTAL, "std::fs::read_to_string"] {
        assert!(err.contains(&id.to_string()), "{id} is missing in {err:?}");
    }
    assert!(!err.contains(&"shop_core::report::summary".to_string()));
}

#[tokio::test]
async fn search_graph_terms() {
    let app = app();
    let mut callers = hit_ids(&search(&app, "callers:Cart::total").await);
    callers.sort();
    assert_eq!(
        callers,
        [
            "shop_cli::run",
            "shop_core::cart::tests::empty_cart_total",
            "shop_core::report::legacy_total",
            "shop_core::report::summary"
        ]
    );
    let mut callee_ids = hit_ids(&search(&app, "callees:shop_cli::run").await);
    callee_ids.sort();
    assert_eq!(callee_ids, ["shop_cli::load_cart", TOTAL, "shop_core::report::summary"]);
    // Graph terms and other filters together.
    assert_eq!(hit_ids(&search(&app, "callers:Cart::total kind:err").await), ["shop_cli::run"]);

    let paths = search(&app, "path:main -> Cart::total").await;
    assert_eq!(paths["results"].as_array().unwrap().as_slice(), [] as [serde_json::Value; 0]);
    assert!(
        paths["paths"]
            .as_array()
            .unwrap()
            .contains(&serde_json::json!(["shop_cli::main", "shop_cli::run", TOTAL]))
    );
}

#[tokio::test]
async fn search_errors() {
    let app = app();
    for query in ["kind:leak", "path:main", "callers:no_such_fn", "\"open quote"] {
        let result = search(&app, query).await;
        assert!(!result["query"]["errors"].as_array().unwrap().is_empty(), "no error for {query}");
    }
    assert_eq!(hit_ids(&search(&app, "callers:no_such_fn").await), [] as [std::string::String; 0]);
}

// ------------------------------------------------------------------ static files

#[tokio::test]
async fn page_and_assets() {
    let app = app();
    let cases = [
        ("/", "text/html"),
        ("/index.html", "text/html"),
        ("/app.js", "text/javascript"),
        ("/source-text.js", "text/javascript"),
        ("/review-places.js", "text/javascript"),
        ("/app.css", "text/css"),
        ("/favicon.svg", "image/svg+xml"),
    ];
    for (path, kind) in cases {
        let reply = call(&app, path).await;
        assert_eq!(reply.status, StatusCode::OK, "{path}");
        assert!(reply.content_type.starts_with(kind), "{path}: {}", reply.content_type);
        assert!(!reply.body.is_empty(), "{path}");
    }
    let missing = call(&app, "/nothing.js").await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);
    let api_missing = call(&app, "/api/nothing").await;
    assert_eq!(api_missing.status, StatusCode::NOT_FOUND);
    assert!(api_missing.json()["error"].is_string());
}

#[tokio::test]
async fn page_works_offline() {
    let app = app();
    let html = String::from_utf8(call(&app, "/").await.body).unwrap();
    for script in ["/source-text.js", "/review-places.js", "/app.js"] {
        assert!(html.contains(&format!("src=\"{script}\"")), "{script}");
    }
    let js = String::from_utf8(call(&app, "/app.js").await.body).unwrap();
    let css = String::from_utf8(call(&app, "/app.css").await.body).unwrap();
    for (name, text) in [("index.html", &html), ("app.js", &js), ("app.css", &css)] {
        assert!(!text.contains("http://") && !text.contains("https://"), "{name} refers to a remote URL");
    }
    assert!(css.contains("prefers-color-scheme: dark"));
}

#[test]
fn page_script_has_no_syntax_errors() {
    let has_node = std::process::Command::new("node")
        .arg("--version")
        .output()
        .is_ok_and(|output| output.status.success());
    if !has_node {
        eprintln!("skip: node is not on this machine");
        return;
    }
    let assets = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
    for name in ["app.js", "source-text.js", "review-places.js"] {
        let output = std::process::Command::new("node").arg("--check").arg(assets.join(name)).output().unwrap();
        assert!(
            output.status.success(),
            "node --check {name}\n{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[test]
fn the_page_has_each_element_that_its_script_reads() {
    let page = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/index.html"));
    let script = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/app.js"));
    // The offline report by statement has its own page with these two elements.
    let offline = ["intent-data", "intent-review"];
    let mut count = 0;
    for name in script
        .split("$('#")
        .skip(1)
        .filter_map(|rest| rest.split_once('\''))
        .map(|(name, _)| name)
    {
        // The rest of the name comes from a list of the script: the page has an element for it.
        let known = if name.ends_with('-') {
            format!("id=\"{name}")
        } else {
            format!("id=\"{name}\"")
        };
        assert!(offline.contains(&name) || page.contains(&known), "the page has no element `{name}`");
        count += 1;
    }
    assert!(count > 10, "the test finds the elements of the script");
}

#[test]
fn ui_data_json_round_trip() {
    let data = demo_data();
    let text = serde_json::to_string(&data).unwrap();
    let back: UiData = serde_json::from_str(&text).unwrap();
    assert_eq!(back, data);
    // The CLI can leave out the optional parts.
    let minimal = serde_json::json!({
        "changeset": { "base_tree": "a", "head_tree": "b" },
        "report": { "steps": [], "organization": [], "warnings": [], "score": 1.0, "accepted": true },
        "tree": { "id": "w", "label": "workspace", "status": "same" },
    });
    let data: UiData = serde_json::from_value(minimal).unwrap();
    assert!(data.sources.is_empty());
}

#[tokio::test]
async fn empty_data_works() {
    let data: UiData = serde_json::from_value(serde_json::json!({
        "changeset": { "base_tree": "a", "head_tree": "b" },
        "report": { "steps": [], "organization": [], "warnings": [], "score": 1.0, "accepted": true },
        "tree": { "id": "w", "label": "workspace", "status": "same" },
    }))
    .unwrap();
    let app = router(data);
    let cs = get(&app, "/api/changeset").await;
    assert_eq!(cs["groups"], serde_json::json!([]));
    assert_eq!(cs["accepted"], true);
    assert_eq!(
        search(&app, "total").await["results"].as_array().unwrap().as_slice(),
        [] as [serde_json::Value; 0]
    );
}
