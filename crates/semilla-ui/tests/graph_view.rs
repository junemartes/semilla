//! The graph page over HTTP, as one file, and as a folder.

use std::collections::BTreeMap;
use std::io::Read as _;
use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::http::{HeaderMap, Request, StatusCode, header};
use base64::Engine as _;
use http_body_util::BodyExt;
use tower::ServiceExt;

use semilla_ui::assets::{self, GRAPH_ASSETS, GRAPH_PAGE};
use semilla_ui::graphview::{DataFolder, FactsState, GraphData, GraphFeed, PageLink, PageState, StepTitle, router};

const HOSTILE: &str = "</script><script>alert(1)</script>";

fn data(folder: DataFolder, text: &str) -> GraphData {
    GraphData {
        state: PageState {
            title: HOSTILE.into(),
            key: "abc".into(),
            steps: vec![StepTitle {
                step: 1,
                title: "one".into(),
            }],
            facts: if folder == DataFolder::Full {
                FactsState::Ready
            } else {
                FactsState::Working
            },
            data: folder,
            note: None,
            links: vec![PageLink {
                label: "Report".into(),
                href: "report/".into(),
            }],
        },
        files: BTreeMap::from([("1/index.json".to_string(), serde_json::json!({ "text": text }).to_string())]),
    }
}

struct Reply {
    status: StatusCode,
    headers: HeaderMap,
    body: Vec<u8>,
}

impl Reply {
    async fn of(app: &Router, uri: &str, packs: bool) -> Self {
        let request = Request::builder().uri(uri);
        let request = if packs {
            request.header(header::ACCEPT_ENCODING, "gzip, br")
        } else {
            request
        };
        let response = app.clone().oneshot(request.body(Body::empty()).unwrap()).await.unwrap();
        let (status, headers) = (response.status(), response.headers().clone());
        let body = response.into_body().collect().await.unwrap().to_bytes().to_vec();
        Self { status, headers, body }
    }

    fn json(&self) -> serde_json::Value {
        serde_json::from_slice(&self.body).unwrap()
    }
}

fn unzip(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    flate2::read::GzDecoder::new(bytes).read_to_end(&mut out).unwrap();
    out
}

#[tokio::test]
async fn the_first_data_stays_when_the_full_data_comes() {
    let (feed, sender) = GraphFeed::new(data(DataFolder::First, "short").packed().unwrap());
    let app = router(feed);
    let state = Reply::of(&app, "/graph/state.json", false).await.json();
    assert_eq!((&state["facts"], &state["data"]), (&"working".into(), &"first".into()));
    assert_eq!(Reply::of(&app, "/graph/full/1/index.json", false).await.status, StatusCode::NOT_FOUND);

    sender.send(Arc::new(data(DataFolder::Full, "long").packed().unwrap())).unwrap();
    let state = Reply::of(&app, "/graph/state.json", false).await.json();
    assert_eq!((&state["facts"], &state["data"]), (&"ready".into(), &"full".into()));
    assert_eq!(Reply::of(&app, "/graph/first/1/index.json", false).await.json()["text"], "short");
    assert_eq!(Reply::of(&app, "/graph/full/1/index.json", false).await.json()["text"], "long");
}

#[tokio::test]
async fn a_browser_gets_the_packed_file_and_the_policy() {
    let (feed, _sender) = GraphFeed::new(data(DataFolder::First, "é").packed().unwrap());
    let app = router(feed);
    let plain = Reply::of(&app, "/graph/first/1/index.json", false).await;
    let packed = Reply::of(&app, "/graph/first/1/index.json", true).await;
    assert_eq!(packed.headers[header::CONTENT_ENCODING], "gzip");
    assert_eq!(unzip(&packed.body), plain.body);
    let page = Reply::of(&app, "/", false).await;
    let policy = page.headers[header::CONTENT_SECURITY_POLICY].to_str().unwrap();
    assert!(policy.starts_with("default-src 'none'; script-src 'self';"), "{policy}");
    assert_eq!(
        Reply::of(&app, "/graph/first/../../etc/passwd", false).await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(Reply::of(&app, "/no-such-file.js", false).await.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn the_server_has_each_file_of_the_page() {
    let (feed, _sender) = GraphFeed::new(data(DataFolder::First, "").packed().unwrap());
    let app = router(feed);
    for asset in GRAPH_ASSETS {
        let reply = Reply::of(&app, &format!("/{}", asset.name), false).await;
        assert_eq!(
            (reply.status, reply.body.as_slice()),
            (StatusCode::OK, asset.text.as_bytes()),
            "{}",
            asset.name
        );
    }
}

/// One server gives the two pages, so the graph page cannot use the name of a report file.
#[test]
fn no_file_of_the_graph_page_hides_a_file_of_the_report() {
    let hidden: Vec<&str> = GRAPH_ASSETS
        .iter()
        .map(|asset| asset.name)
        .filter(|name| assets::find(&format!("/{name}")).is_some())
        .collect();
    assert!(hidden.is_empty(), "{hidden:?}");
}

#[tokio::test]
async fn the_graph_page_and_the_report_share_one_server() {
    let (feed, _sender) = GraphFeed::new(data(DataFolder::First, "").packed().unwrap());
    let review = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("graph-review-{}.json", std::process::id()));
    let app = semilla_ui::router(semilla_ui::fixture::demo_data(), review).merge(router(feed));
    let page = GRAPH_PAGE.text.as_bytes();
    assert_eq!(Reply::of(&app, "/", false).await.body, page);
    let report = Reply::of(&app, "/report/", false).await;
    assert!(report.status.is_success() && report.body != page);
    for path in ["/app.js", "/app.css", "/api/changeset"] {
        assert!(Reply::of(&app, path, false).await.status.is_success(), "{path}");
    }
}

#[test]
fn the_offline_file_has_the_page_and_all_data() {
    let html = data(DataFolder::Full, HOSTILE).offline_html().unwrap();
    assert!(!html.contains("alert(1)"), "the text of the project is only in the packed data");
    assert!(
        !html.contains(" src=\"") && !html.contains("rel=\"stylesheet\""),
        "the file loads no other file"
    );
    let (_, rest) = html.split_once("id=\"graph-data\">").unwrap();
    let (text, _) = rest.split_once("</script>").unwrap();
    let all: serde_json::Value = serde_json::from_slice(&unzip(&base64::engine::general_purpose::STANDARD.decode(text).unwrap())).unwrap();
    assert_eq!(all["state.json"]["title"], HOSTILE);
    assert_eq!(all["1/index.json"]["text"], HOSTILE);
}

#[test]
fn a_folder_has_the_page_and_the_packed_data() {
    let root = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("graph-folder-{}", std::process::id()));
    let graph = data(DataFolder::Full, "long").packed().unwrap();
    graph.write_folder(&root).unwrap();
    assert!(graph.write_folder(&root).is_err(), "a folder of a different review stays");
    let state: serde_json::Value = serde_json::from_slice(&std::fs::read(root.join("graph/state.json")).unwrap()).unwrap();
    assert_eq!(state["data"], "full");
    let text = unzip(&std::fs::read(root.join("graph/full/1/index.json.gz")).unwrap());
    assert_eq!(serde_json::from_slice::<serde_json::Value>(&text).unwrap()["text"], "long");
    assert!(root.join("index.html").is_file());
    std::fs::remove_dir_all(root).unwrap();
}
