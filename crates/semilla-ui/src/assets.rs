//! The web page and its scripts. The binary contains all of them, so the UI works offline.
//!
//! The pages load no library. The HTML report ([`crate::export`]) contains Mermaid 11.16.1 (MIT)
//! from `assets/vendor`.

/// One embedded file.
pub struct Asset {
    /// The URL path, for example `/app.js`.
    pub path: &'static str,
    pub content_type: &'static str,
    pub bytes: &'static [u8],
}

const JS: &str = "text/javascript; charset=utf-8";

macro_rules! asset {
    ($path:literal, $type:expr, $file:literal) => {
        Asset {
            path: $path,
            content_type: $type,
            bytes: include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/", $file)),
        }
    };
}

/// All the embedded files.
pub static ASSETS: &[Asset] = &[
    asset!("/", "text/html; charset=utf-8", "index.html"),
    asset!("/index.html", "text/html; charset=utf-8", "index.html"),
    asset!("/report/", "text/html; charset=utf-8", "index.html"),
    asset!("/app.js", JS, "app.js"),
    asset!("/source-text.js", JS, "source-text.js"),
    asset!("/review-places.js", JS, "review-places.js"),
    asset!("/app.css", "text/css; charset=utf-8", "app.css"),
    asset!("/favicon.svg", "image/svg+xml", "favicon.svg"),
];

/// Finds an embedded file by its URL path.
#[must_use]
pub fn find(path: &str) -> Option<&'static Asset> {
    ASSETS.iter().find(|asset| asset.path == path)
}

/// How the graph page loads one of its files.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AssetKind {
    /// The page itself.
    Page,
    Style,
    Script,
}

/// One file of the graph page. The page loads each file from its own folder.
#[derive(Debug)]
pub struct GraphAsset {
    pub kind: AssetKind,
    /// The file name, as a tag of the page gives it.
    pub name: &'static str,
    pub text: &'static str,
}

impl GraphAsset {
    #[must_use]
    pub fn content_type(&self) -> &'static str {
        match self.kind {
            AssetKind::Page => "text/html; charset=utf-8",
            AssetKind::Style => "text/css; charset=utf-8",
            AssetKind::Script => JS,
        }
    }
}

macro_rules! graph_asset {
    ($kind:ident, $file:literal) => {
        GraphAsset {
            kind: AssetKind::$kind,
            name: $file,
            text: include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/graph/", $file)),
        }
    };
}

/// The graph page.
pub static GRAPH_PAGE: GraphAsset = graph_asset!(Page, "index.html");

/// The files that the graph page loads, in the order of its tags.
pub static GRAPH_ASSETS: &[GraphAsset] = &[
    graph_asset!(Style, "base.css"),
    graph_asset!(Style, "map.css"),
    graph_asset!(Style, "card.css"),
    graph_asset!(Style, "code.css"),
    graph_asset!(Style, "flow.css"),
    graph_asset!(Style, "notes.css"),
    graph_asset!(Style, "items.css"),
    graph_asset!(Style, "dialog.css"),
    graph_asset!(Style, "bars.css"),
    graph_asset!(Script, "text.js"),
    graph_asset!(Script, "lexer.js"),
    graph_asset!(Script, "inline.js"),
    graph_asset!(Script, "markdown.js"),
    graph_asset!(Script, "data.js"),
    graph_asset!(Script, "rows.js"),
    graph_asset!(Script, "project.js"),
    graph_asset!(Script, "signs.js"),
    graph_asset!(Script, "brackets.js"),
    graph_asset!(Script, "icons.js"),
    graph_asset!(Script, "notes.js"),
    graph_asset!(Script, "show.js"),
    graph_asset!(Script, "lines.js"),
    graph_asset!(Script, "cases.js"),
    graph_asset!(Script, "state.js"),
    graph_asset!(Script, "moves.js"),
    graph_asset!(Script, "flow.js"),
    graph_asset!(Script, "shape.js"),
    graph_asset!(Script, "body.js"),
    graph_asset!(Script, "card.js"),
    graph_asset!(Script, "neighbours.js"),
    graph_asset!(Script, "plan.js"),
    graph_asset!(Script, "groups.js"),
    graph_asset!(Script, "map.js"),
    graph_asset!(Script, "dialog.js"),
    graph_asset!(Script, "camera.js"),
    graph_asset!(Script, "scroll.js"),
    graph_asset!(Script, "gestures.js"),
    graph_asset!(Script, "arrows.js"),
    graph_asset!(Script, "names.js"),
    graph_asset!(Script, "focus.js"),
    graph_asset!(Script, "search.js"),
    graph_asset!(Script, "route.js"),
    graph_asset!(Script, "bars.js"),
    graph_asset!(Script, "actions.js"),
    graph_asset!(Script, "main.js"),
];
