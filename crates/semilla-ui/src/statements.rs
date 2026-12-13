//! Embed a prepared review and its local assets into a self-contained page.

pub use semilla_view::{StatementView, StepNotes};

/// Render every step, preserving the initial filter and display mode.
///
/// # Errors
/// Returns an error if the embedded data cannot be encoded.
pub fn intent_html(data: &semilla_view::OfflineReview) -> anyhow::Result<String> {
    // A '<' in repository text must never close the script element.
    let json = serde_json::to_string(data)?.replace('<', "\\u003c");
    let css = include_str!("../assets/app.css");
    let script = include_str!("../assets/app.js");
    let graph_viewport = include_str!("../assets/graph-viewport.js");
    let structure_flow = include_str!("../assets/structure-flow.js");
    let syntax_tree = include_str!("../assets/syntax-tree.js");
    let symbols = include_str!("../assets/symbols.js");
    let flow_detail = include_str!("../assets/flow-detail.js");
    let flow_code = include_str!("../assets/flow-code.js");
    let review_places = include_str!("../assets/review-places.js");
    let review_map = include_str!("../assets/review-map.js");
    let method_context = include_str!("../assets/method-context.js");
    let graph = include_str!("../assets/method-flow.js");
    let context = include_str!("../assets/context-flow.js");
    let project = include_str!("../assets/project-flow.js");
    let elk = if data.view.has_methods() {
        include_str!("../assets/vendor/elkjs/elk.bundled.js")
    } else {
        ""
    };
    Ok(format!(
        r#"<!doctype html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<title>Semilla · Intent review</title><style>{css}</style></head>
<body><main><div class="view" id="intent-review">
<h1>Intent review</h1>
<noscript>Enable JavaScript to filter this review.</noscript></div></main>
<script type="application/json" id="intent-data">{json}</script>
<script>{elk}</script>
<script>{graph_viewport}</script>
<script>{structure_flow}</script>
<script>{syntax_tree}</script>
<script>{symbols}</script>
<script>{flow_detail}</script>
<script>{flow_code}</script>
<script>{review_places}</script>
<script>{review_map}</script>
<script>{method_context}</script>
<script>{graph}</script>
<script>{context}</script>
<script>{project}</script>
<script>{script}</script></body></html>"#
    ))
}
