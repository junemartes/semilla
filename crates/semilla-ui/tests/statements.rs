//! [R152-4] [R152-5] The review by statement in the data of the UI, in its page script, and in
//! the Markdown report: each statement of a step with a tree intent file with its lines from the
//! view of the library and its judgment.

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::Value;
use tower::ServiceExt;

use semilla_core::methodflow::{Enclosing, MethodGraph, MethodNode, MethodSite, NodeLabel, Part};
use semilla_core::treeform::TreeForm;
use semilla_core::treejudge::{Judgment, StatementJudgment};
use semilla_core::treereview::{FoldReview, Folds, OutlineItem, Review, ReviewNote, ReviewRow, RowKind, RowSide, StatementReview};
use semilla_core::view::{FlowKind, Status};
use semilla_ui::UiData;
use semilla_ui::fixture::demo_data;

/// A line of code of the stored review.
fn code(side: RowSide, file: &str, line: usize, (print, text): (&str, &str), marks: &[usize]) -> ReviewRow {
    ReviewRow {
        kind: RowKind::Code,
        print: print.into(),
        text: text.into(),
        side: Some(side),
        file: file.into(),
        line,
        marks: marks.to_vec(),
        ..ReviewRow::default()
    }
}

fn method_graph() -> MethodGraph {
    let added = |kind, text: &str, enclosing| MethodNode {
        old: None,
        new: Some(NodeLabel {
            chains: Vec::new(),
            edits: Vec::new(),
            line: 1,
            text: text.into(),
            kind,
            enclosing,
        }),
        status: Status::Added,
        statements: vec![2],
    };
    MethodGraph {
        new: Some(MethodSite {
            callback: None,
            item: 1,
            file: "src/b.rs".into(),
            name: "fn f".into(),
            line: 1,
        }),
        statements: vec![2],
        nodes: vec![
            added(FlowKind::Branch, "if ready", None),
            added(FlowKind::Statement, "return 2", Some(Enclosing { parent: 0, part: Part::Then })),
        ],
        ..Default::default()
    }
}

/// A stored review of the library: two statements, a line with the marks of two statements, a
/// `see` line, a new file with its outline, and a quality note.
fn form() -> TreeForm {
    let place = ReviewRow {
        kind: RowKind::Place,
        print: "src/lib.rs:3 -> src/util.rs:4 fn twice".into(),
        text: "src/lib.rs:3 -> src/util.rs:4 fn twice".into(),
        ..ReviewRow::default()
    };
    let first = StatementReview {
        number: 1,
        step: Some("Use load.".into()),
        intent_step: 1,
        head: vec!["rename fetch => load".into()],
        summary: "rename fetch => load".into(),
        counts: "changed -1 +1".into(),
        lines: vec![
            place,
            code(RowSide::Old, "src/lib.rs", 3, ("-    3  fetch(a).unwrap()", "fetch(a).unwrap()"), &[]),
            code(
                RowSide::New,
                "src/util.rs",
                4,
                ("+    4 [1][2]  load(a).expect(\"e\")", "load(a).expect(\"e\")"),
                &[1, 2],
            ),
            code(RowSide::New, "src/util.rs", 5, ("+    5 [1]     [3] + 1", "[3] + 1"), &[1]),
        ],
        ..StatementReview::default()
    };
    let second = StatementReview {
        intent_step: 2,
        number: 2,
        head: vec!["add file \"src/b.rs\"".into()],
        summary: "add file \"src/b.rs\"".into(),
        counts: "new 1".into(),
        outline: vec![OutlineItem {
            kind: "fn".into(),
            name: "f".into(),
            first: 1,
            last: 1,
            doc: None,
        }],
        lines: vec![
            ReviewRow {
                kind: RowKind::See,
                print: "see [1]: src/util.rs:4, old src/lib.rs:3".into(),
                text: "src/util.rs:4, old src/lib.rs:3".into(),
                target: Some(1),
                ..ReviewRow::default()
            },
            code(RowSide::New, "src/b.rs", 1, ("+    1  + 2", "+ 2"), &[]),
        ],
        ..StatementReview::default()
    };
    TreeForm {
        project: semilla_core::methodflow::ProjectFlow {
            statement_files: [(1, ["src/lib.rs".into(), "src/util.rs".into()].into())].into(),
            files: [("src/lib.rs".into(), Status::Same), ("src/b.rs".into(), Status::Added)].into(),
            ..Default::default()
        },
        method_graphs: vec![method_graph()],
        control_flow: [(2, vec!["+ src/b.rs:1  fn f → return 2".into()])].into(),
        frame: "review: 1 files; 2 statements\n\ncontents:\n".into(),
        review: Review::Folds(Box::new(Folds {
            removed: FoldReview {
                head: vec!["review: 1 files; 2 statements".into()],
                statements: vec![first, second],
                ..FoldReview::default()
            },
            ..Folds::default()
        })),
        notes: vec![ReviewNote {
            statement: Some(2),
            text: "note: hidden name: statement 2 (intent line 3): f".into(),
        }],
        notes_line: "quality notes: 1 (a note does not change the result)".into(),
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
    }
}

/// The demo data with the form of a tree intent file on its first step.
fn data() -> UiData {
    let mut data = demo_data();
    data.report.steps[0].tree = Some(form());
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
    assert_eq!(changeset["projects"]["1"]["files"]["src/lib.rs"], "same");
    assert_eq!(
        changeset["projects"]["1"]["statement_files"]["1"],
        serde_json::json!(["src/lib.rs", "src/util.rs"])
    );
    assert_eq!(changeset["statements"][0]["summary"], "rename fetch => load");
    assert_eq!(changeset["statements"][0]["counts"], "changed -1 +1");
    let graph = &changeset["method_graphs"]["1"][0];
    assert_eq!(graph["statements"], serde_json::json!([2]));
    assert_eq!(graph["new"]["name"], "fn f");
    assert_eq!(graph["nodes"][1]["new"]["enclosing"], serde_json::json!({"parent": 0, "part": "then"}));
    let first = &statements[0];
    assert_eq!(
        (first["number"].as_u64(), first["head"].as_str()),
        (Some(1), Some("rename fetch => load"))
    );
    assert_eq!(first["step_text"], "Use load.");
    assert_eq!(first["intent_step"], 1);
    assert_eq!(statements[1]["intent_step"], 2);
    assert!(first.get("control_flow").is_none());
    assert_eq!(statements[1]["control_flow"][0], "+ src/b.rs:1  fn f → return 2");
    assert_eq!(first["judgment"], "1 body: 1 with equal compiled code, 0 with a compiled difference");
    let lines = first["lines"].as_array().cloned().unwrap_or_default();
    let line = |k: usize, key: &str| lines[k][key].clone();
    assert_eq!(
        (line(1, "kind"), line(1, "side"), line(1, "file"), line(1, "line")),
        ("code".into(), "old".into(), "src/lib.rs".into(), 3.into())
    );
    assert_eq!(
        (line(2, "text"), line(2, "file"), line(2, "marks")),
        ("load(a).expect(\"e\")".into(), "src/util.rs".into(), serde_json::json!([1, 2]))
    );
    // [R152-5] A code line whose text starts with `[3]` or with `+ ` keeps its text and has only
    // the marks of the data.
    assert_eq!((line(3, "text"), line(3, "marks")), ("[3] + 1".into(), serde_json::json!([1])));
    assert_eq!(statements[1]["lines"][1]["text"], "+ 2");
    assert_eq!(statements[1]["lines"][1]["marks"], Value::Null);
    // Negative: a place line and a `see` line are no line of code; a statement with no judgment
    // has an empty head of the judgment.
    assert_eq!((line(0, "kind"), line(0, "line")), ("place".into(), 0.into()));
    assert_eq!(
        (&statements[1]["lines"][0]["kind"], &statements[1]["lines"][0]["target"]),
        (&Value::from("see"), &Value::from(1))
    );
    assert_eq!(statements[1]["judgment"], "");
    // [R152-7] [R152-8] The notes and the outline of a new file, folded at the start.
    assert_eq!(
        statements[1]["notes"],
        serde_json::json!(["note: hidden name: statement 2 (intent line 3): f"])
    );
    assert_eq!(
        (&statements[1]["new_file"], &statements[0]["new_file"]),
        (&Value::Bool(true), &Value::Bool(false))
    );
    assert_eq!(statements[1]["outline"][0]["name"], "f");
    assert_eq!(
        changeset["review_notes"],
        serde_json::json!([{
            "step": 1,
            "head": "quality notes: 1 (a note does not change the result)",
            "notes": [{ "statement": 2, "text": "note: hidden name: statement 2 (intent line 3): f" }]
        }])
    );
}

#[test]
fn each_note_of_the_ui_data_has_its_step_and_its_statement() {
    let mut data = data();
    let mut second = form();
    second.notes = vec![ReviewNote {
        statement: None,
        text: "note: step text: step at intent line 1: short".into(),
    }];
    data.report.steps[1].tree = Some(second);
    let notes = semilla_ui::statements::StatementView::notes(&data.report);
    let seen: Vec<(usize, Option<usize>, &str)> = notes
        .iter()
        .flat_map(|step| step.notes.iter().map(move |note| (step.step, note.statement, note.text.as_str())))
        .collect();
    assert_eq!(
        seen,
        [
            (1, Some(2), "note: hidden name: statement 2 (intent line 3): f"),
            (2, None, "note: step text: step at intent line 1: short"),
        ]
    );
    // Negative: a step with no note has no entry.
    data.report.steps[1].tree = Some(TreeForm { notes: Vec::new(), ..form() });
    assert_eq!(semilla_ui::statements::StatementView::notes(&data.report).len(), 1);
}

#[test]
fn the_page_script_shows_the_statements_first_with_their_lines() {
    let js = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/app.js"));
    for field in [
        "cs.statements",
        "cs.review_notes",
        "st.head",
        "st.lines",
        "line.side",
        "line.print",
        "line.file",
        "line.target",
        "st.judgment",
        "st.details",
        "st.step_text",
        "st.scopes",
        "st.outline",
        "st.new_file",
        "st.notes",
    ] {
        assert!(js.contains(field), "the page script does not show `{field}`");
    }
    // The section of the statements comes before the facts and the groups of the change set.
    let at = |text: &str| js.find(text).unwrap_or(usize::MAX);
    assert!(at("renderStatements(cs.statements") < at("for (const group of cs.groups) root.appendChild(renderGroup(group));"));
    assert!(at("renderStatements(cs.statements") < at("root.appendChild(h('h3', {}, 'Derived facts'));"));
    // Negative: the script reads no field of a line from its text.
    assert!(!js.contains("line.sign") && !js.contains("line.text"));
}

#[test]
fn the_markdown_has_each_statement_with_its_lines_in_a_diff_block() {
    let md = semilla_ui::export::render_markdown(&data(), false);
    let review = &md[md.find("## Review by statement").expect("the review part")..];
    for text in [
        "quality notes: 1 (a note does not change the result)\nreview: 1 files; 2 statements",
        "Contents:\n\n- step \"Use load.\"\n  - [`[1] rename fetch => load`](#step-1-statement-1) (changed -1 +1)",
        "<a id=\"step-1-statement-2\"></a>\n\n#### `[2] add file \"src/b.rs\"`",
        "```diff\nsrc/lib.rs:3 -> src/util.rs:4 fn twice\n-    3  fetch(a).unwrap()\n+    4 [1][2]  load(a).expect(\"e\")\n",
        "Judgment: 1 body: 1 with equal compiled code, 0 with a compiled difference",
        "```text\nequal: `shop::twice` (src/util.rs:3): equivalent (proved by equal MIR)\n```",
        "Outline:\n\n- fn f (lines 1-1)",
        "<details>\n<summary>2 lines of the new file</summary>",
        "- note: hidden name: statement 2 (intent line 3): f",
        "map check: 0 compiled difference(s)",
    ] {
        assert!(review.contains(text), "{text}\n{review}");
    }
    // The review of the statements comes before the groups.
    assert!(md.find("## Review by statement") < md.find("## Groups"), "{md}");
    // Negative: data with no tree intent file has no part of the review by statement.
    assert!(!semilla_ui::export::render_markdown(&demo_data(), false).contains("Review by statement"));
}

#[test]
fn the_html_report_has_the_review_by_statement_from_the_same_data() {
    let html = semilla_ui::export::render_html(&data());
    let review = &html[html.find("<h2 id=\"statements\">Review by statement</h2>").expect("the review part")..];
    for text in [
        "<li>step &quot;Use load.&quot;</li>\n<li><a href=\"#step-1-statement-1\"><code>[1] rename fetch =&gt; load</code></a> (changed -1 +1)</li>",
        "<h4 id=\"step-1-statement-1\"><code>[1] rename fetch =&gt; load</code></h4>",
        "<span class=\"del\">-    3  fetch(a).unwrap()\n</span>",
        "<span class=\"add\">+    4 [1][2]  load(a).expect(&quot;e&quot;)\n</span>",
        "<p>Judgment: 1 body: 1 with equal compiled code, 0 with a compiled difference</p>",
        "<li>fn f (lines 1-1)</li>",
        "<details><summary class=\"muted\">2 lines</summary>",
        "<li>note: hidden name: statement 2 (intent line 3): f</li>",
    ] {
        assert!(review.contains(text), "{text}\n{review}");
    }
    assert!(html.contains("<a href=\"#statements\">Review by statement</a>"), "{html}");
    assert!(html.find("Review by statement</h2>") < html.find("id=\"groups\""), "{html}");
    // Negative: data with no tree intent file has no part of the review by statement.
    assert!(!semilla_ui::export::render_html(&demo_data()).contains("Review by statement"));
}

#[test]
fn the_link_to_the_review_shows_only_with_a_part_that_has_content() {
    let mut data = data();
    let mut empty = form();
    empty.review = Review::Folds(Box::default());
    data.report.steps[0].tree = Some(empty);
    let html = semilla_ui::export::render_html(&data);
    assert!(!html.contains("Review by statement"), "{html}");
    // A step of an older version has the line that says to check it again, and the link.
    let mut old = form();
    old.review = Review::Missing;
    data.report.steps[0].tree = Some(old);
    let html = semilla_ui::export::render_html(&data);
    assert!(html.contains("<a href=\"#statements\">Review by statement</a>"), "{html}");
    assert!(html.contains(semilla_core::treereview::MISSING), "{html}");
}

#[test]
fn offline_intent_reviews_embed_all_steps_as_inert_data() {
    use semilla_view::OfflineReview;

    let mut form = form();
    form.control_flow.insert(1, vec!["</script><script>unexpected()</script>".into()]);
    let Review::Folds(folds) = &form.review else { panic!("no statements") };
    let view = OfflineReview::new(form.clone(), &folds.removed, true, Some(2)).unwrap();
    let page = semilla_ui::statements::intent_html(&view).unwrap();
    assert!(!page.contains("<script>unexpected()"));
    let data = page.split_once(r#"id="intent-data">"#).unwrap().1.split_once("</script>").unwrap().0;
    let report: Value = serde_json::from_str(data).unwrap();
    assert_eq!(report["step"], 2);
    assert_eq!(report["flow"], true);
    assert_eq!(report["projects"]["1"]["files"]["src/lib.rs"], "same");
    assert_eq!(
        report["projects"]["1"]["statement_files"]["1"],
        serde_json::json!(["src/lib.rs", "src/util.rs"])
    );
    assert_eq!(report["statements"][0]["summary"], "rename fetch => load");
    assert_eq!(report["statements"][0]["counts"], "changed -1 +1");
    assert!(page.contains("window.projectFlow") && page.contains("window.contextGraph"));
    let graph = &report["method_graphs"]["1"][0];
    assert_eq!(graph["statements"][0], 2);
    assert!(graph["nodes"][0]["new"].get("enclosing").is_none());
    assert_eq!(graph["nodes"][1]["new"]["enclosing"], serde_json::json!({"parent": 0, "part": "then"}));
    assert!(page.contains("window.methodFlow"));
    assert!(!page.contains("<script src="));
    assert_eq!(report["statements"][0]["control_flow"][0], "</script><script>unexpected()</script>");
    assert_eq!(report["statements"][1]["intent_step"], 2);
    assert!(OfflineReview::new(form.clone(), &folds.removed, false, Some(3)).is_err());
}

#[test]
fn graph_view_groups_by_statement_and_combines_only_shared_routes() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/flow.cjs");
    match std::process::Command::new("node").arg(path).output() {
        Ok(result) => assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => eprintln!("skip graph view test because Node is unavailable"),
        Err(error) => panic!("{error}"),
    }
}
