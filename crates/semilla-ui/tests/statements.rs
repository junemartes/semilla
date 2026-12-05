//! [R152-4] [R152-5] The review by statement in the data of the UI, in its page script, and in
//! the Markdown report: each statement of a step with a tree intent file with its lines from the
//! view of the library and its judgment.

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::Value;
use tower::ServiceExt;

use semilla_core::treeform::{TreeForm, ViewBlock};
use semilla_core::treejudge::{Judgment, StatementJudgment};
use semilla_ui::UiData;
use semilla_ui::fixture::demo_data;

/// A review view of the library: two statements, a line with the marks of two statements.
const VIEW: &str = "review: 1 files; 2 statements (rename 1, rewrite 1); lines: new 0, removed 0, changed -2 +2\nflags: none\n\ncontents:\nstep \"Use load.\"\n  [1] rename fetch => load  (changed -1 +1)\n  [2] rewrite { $a.unwrap() } => { $a.expect(\"e\") }  (changed -1 +1)\n\nstep \"Use load.\"\n  [1] rename fetch => load\n      src/lib.rs:3 -> src/util.rs:4 fn twice\n      -    3  fetch(a).unwrap()\n      +    4 [1][2]  load(a).expect(\"e\")\n  [2] rewrite { $a.unwrap() } => { $a.expect(\"e\") }\n      see [1]: src/util.rs:4, old src/lib.rs:3\n";

/// The demo data with the form of a tree intent file on its first step.
fn data() -> UiData {
    let mut data = demo_data();
    let frame = &VIEW[..=VIEW.find("\n\nstep \"Use load.\"\n  [1] rename fetch => load\n      src").unwrap_or(0)];
    let form = TreeForm {
        frame: frame.to_string(),
        view: ViewBlock::cut(VIEW, frame),
        judgment: Some(Judgment {
            statements: vec![StatementJudgment {
                number: 1,
                code: true,
                equal: vec!["`shop::twice` (src/util.rs:3): equivalent (proved by equal MIR)".into()],
                ..StatementJudgment::default()
            }],
            ..Judgment::default()
        }),
        ..TreeForm::default()
    };
    data.report.steps[0].tree = Some(form);
    data
}

#[tokio::test]
async fn the_changeset_data_gives_each_statement_with_its_lines_and_its_judgment() {
    let review = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("statements-{}.json", std::process::id()));
    let app = semilla_ui::router(data(), review);
    let request = Request::builder().uri("/api/changeset").body(Body::empty()).unwrap();
    let response = app.oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let changeset: Value = serde_json::from_slice(&body).unwrap();
    let statements = changeset["statements"].as_array().cloned().unwrap_or_default();
    assert_eq!(statements.len(), 2, "{changeset}");
    let first = &statements[0];
    assert_eq!(
        (first["number"].as_u64(), first["head"].as_str()),
        (Some(1), Some("rename fetch => load"))
    );
    assert_eq!(first["before"], serde_json::json!(["step \"Use load.\""]));
    assert_eq!(first["judgment"], "1 body: 1 with equal compiled code, 0 with a compiled difference");
    let lines = first["lines"].as_array().cloned().unwrap_or_default();
    let line = |k: usize, key: &str| lines[k][key].clone();
    assert_eq!(
        (line(1, "sign"), line(1, "old"), line(1, "file"), line(1, "line")),
        ("-".into(), true.into(), "src/lib.rs".into(), 3.into())
    );
    assert_eq!(
        (line(2, "text"), line(2, "file"), line(2, "marks")),
        (
            "+    4 [1][2]  load(a).expect(\"e\")".into(),
            "src/util.rs".into(),
            serde_json::json!([1, 2])
        )
    );
    // Negative: a place line and a `see` line are no line of code; a statement with no judgment
    // has an empty head of the judgment.
    assert_eq!((line(0, "line"), line(0, "sign")), (0.into(), "".into()));
    assert_eq!(statements[1]["lines"][0]["text"], "see [1]: src/util.rs:4, old src/lib.rs:3");
    assert_eq!(statements[1]["judgment"], "");
}

#[test]
fn the_page_script_shows_the_statements_first_with_their_lines() {
    let js = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/app.js"));
    for field in [
        "cs.statements",
        "st.head",
        "st.lines",
        "line.sign",
        "line.text",
        "st.judgment",
        "st.details",
        "st.before",
    ] {
        assert!(js.contains(field), "the page script does not show `{field}`");
    }
    // The section of the statements comes before the facts and the groups of the change set.
    let at = |text: &str| js.find(text).unwrap_or(usize::MAX);
    assert!(at("renderStatements(cs.statements)") < at("for (const group of cs.groups) root.appendChild(renderGroup(group));"));
    assert!(at("renderStatements(cs.statements)") < at("root.appendChild(h('h3', {}, 'Derived facts'));"));
}

#[test]
fn the_markdown_has_each_statement_with_its_lines_in_a_diff_block() {
    let md = semilla_ui::export::render_markdown(&data(), false);
    let review = &md[md.find("## Review by statement").expect("the review part")..];
    for text in [
        "- [`[1] rename fetch => load`](#step-1-statement-1) (changed -1 +1)",
        "<a id=\"step-1-statement-2\"></a>\n\n#### `[2] rewrite { $a.unwrap() } => { $a.expect(\"e\") }`",
        "```diff\nsrc/lib.rs:3 -> src/util.rs:4 fn twice\n-    3  fetch(a).unwrap()\n+    4 [1][2]  load(a).expect(\"e\")\n```",
        "Judgment: 1 body: 1 with equal compiled code, 0 with a compiled difference",
        "```text\nequal: `shop::twice` (src/util.rs:3): equivalent (proved by equal MIR)\n```",
        "map check: 0 compiled difference(s)",
    ] {
        assert!(review.contains(text), "{text}\n{review}");
    }
    // The review of the statements comes before the groups.
    assert!(md.find("## Review by statement") < md.find("## Groups"), "{md}");
    // Negative: data with no tree intent file has no part of the review by statement.
    assert!(!semilla_ui::export::render_markdown(&demo_data(), false).contains("Review by statement"));
}
