//! The graph view over HTTP.

use std::sync::Arc;

use axum::Router;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use tokio::sync::watch;

use super::PackedGraph;
use crate::assets::{GRAPH_ASSETS, GRAPH_PAGE, GraphAsset};

/// The page runs only its own scripts and reads only from its own server.
const POLICY: &str = "default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; connect-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'";

/// The versions of the data that the server has. The producer sends the full data when the
/// facts are ready; the first data stays for the pages that show it.
#[derive(Clone, Debug)]
pub struct GraphFeed {
    first: Arc<PackedGraph>,
    latest: watch::Receiver<Arc<PackedGraph>>,
}

impl GraphFeed {
    /// The feed that starts with `first`, and the sender for the next version.
    #[must_use]
    pub fn new(first: PackedGraph) -> (Self, watch::Sender<Arc<PackedGraph>>) {
        let first = Arc::new(first);
        let (sender, latest) = watch::channel(Arc::clone(&first));
        (Self { first, latest }, sender)
    }

    fn version(&self, folder: &str) -> Option<Arc<PackedGraph>> {
        let latest = Arc::clone(&self.latest.borrow());
        [latest, Arc::clone(&self.first)]
            .into_iter()
            .find(|graph| graph.state.data.name() == folder)
    }
}

/// The routes of the page and of its data. The router has no fallback, so a server can join it
/// with the routes of a different page.
pub fn router(feed: GraphFeed) -> Router {
    GRAPH_ASSETS
        .iter()
        .fold(Router::new(), |routes, asset| {
            routes.route(&format!("/{}", asset.name), get(move || async { asset.response() }))
        })
        .route("/", get(|| async { GRAPH_PAGE.response() }))
        .route("/graph/state.json", get(state))
        .route("/graph/{data}/{step}/{name}", get(file))
        .with_state(feed)
}

fn headers(kind: &'static str, cache: &'static str) -> [(HeaderName, HeaderValue); 5] {
    [
        (header::CONTENT_TYPE, HeaderValue::from_static(kind)),
        (header::CACHE_CONTROL, HeaderValue::from_static(cache)),
        (header::CONTENT_SECURITY_POLICY, HeaderValue::from_static(POLICY)),
        (header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff")),
        (header::REFERRER_POLICY, HeaderValue::from_static("no-referrer")),
    ]
}

const JSON: &str = "application/json";

impl GraphAsset {
    fn response(&self) -> Response {
        (headers(self.content_type(), "no-cache"), self.text).into_response()
    }
}

async fn state(State(feed): State<GraphFeed>) -> Response {
    let state = serde_json::to_string(&feed.latest.borrow().state);
    match state {
        Ok(text) => (headers(JSON, "no-store"), text).into_response(),
        Err(error) => (StatusCode::INTERNAL_SERVER_ERROR, error.to_string()).into_response(),
    }
}

async fn file(State(feed): State<GraphFeed>, Path((data, step, name)): Path<(String, String, String)>, wanted: HeaderMap) -> Response {
    let packs = wanted
        .get(header::ACCEPT_ENCODING)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.contains("gzip"));
    let found = feed.version(&data).and_then(|graph| graph.files.get(&format!("{step}/{name}")).cloned());
    match found {
        None => (StatusCode::NOT_FOUND, "not found").into_response(),
        Some(bytes) if packs => (headers(JSON, "no-store"), [(header::CONTENT_ENCODING, "gzip")], bytes).into_response(),
        Some(bytes) => match PackedGraph::unpacked(&bytes) {
            Ok(text) => (headers(JSON, "no-store"), text).into_response(),
            Err(error) => (StatusCode::INTERNAL_SERVER_ERROR, error.to_string()).into_response(),
        },
    }
}

impl PackedGraph {
    fn unpacked(bytes: &[u8]) -> std::io::Result<String> {
        std::io::read_to_string(flate2::read::GzDecoder::new(bytes))
    }
}
