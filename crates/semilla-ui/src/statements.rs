//! Embed a prepared review and its local assets into a self-contained page.

pub use semilla_view::{StatementView, StepNotes};

/// Render every step, preserving the initial filter and display mode.
///
/// # Errors
/// Returns an error if the embedded data cannot be encoded.
pub fn intent_html(mut data: semilla_view::OfflineReview) -> anyhow::Result<String> {
    data.view = data.view.for_report();
    // A '<' in repository text must never close the script element.
    let json = serde_json::to_string(&data)?.replace('<', "\\u003c");
    let css = include_str!("../assets/app.css");
    let script = include_str!("../assets/app.js");
    let source_text = include_str!("../assets/source-text.js");
    let review_places = include_str!("../assets/review-places.js");
    Ok(format!(
        r#"<!doctype html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<title>Semilla · Intent review</title><style>{css}</style></head>
<body><main><div class="view" id="intent-review">
<h1>Intent review</h1>
<noscript>Enable JavaScript to filter this review.</noscript></div></main>
<script type="application/json" id="intent-data">{json}</script>
<script>{source_text}</script>
<script>{review_places}</script>
<script>{script}</script></body></html>"#
    ))
}
