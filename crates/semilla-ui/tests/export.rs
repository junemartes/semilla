//! Tests of the standalone report: render the demo data to HTML and Markdown and check the
//! contents.

use std::path::PathBuf;

use semilla_core::view::{Status, TreeNode};
use semilla_core::{ChangeSet, Report};
use semilla_ui::UiData;
use semilla_ui::export::{render_html, render_markdown};
use semilla_ui::fixture::demo_data;

/// A new folder for the outputs, in the target folder of the tests.
fn out_dir() -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("semilla-ui-export");
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn empty_data() -> UiData {
    UiData {
        changeset: ChangeSet::default(),
        report: Report::default(),
        tree: TreeNode {
            id: String::new(),
            label: String::new(),
            status: Status::Same,
            category: None,
            compare: None,
            build_code: None,
            claims: Vec::new(),
            diff: None,
            steps: Vec::new(),
            summary: None,
            children: Vec::new(),
        },
        graph: semilla_core::view::WorkspaceGraph::default(),
        sources: std::collections::BTreeMap::default(),
    }
}

#[test]
fn both_formats_show_all_parts() {
    let data = demo_data();
    let html = render_html(&data);
    let markdown = render_markdown(&data, true);
    let dir = out_dir();
    std::fs::write(dir.join("demo.html"), &html).unwrap();
    std::fs::write(dir.join("demo.md"), &markdown).unwrap();

    assert_eq!(data.changeset.groups.len(), 3);
    for group in &data.changeset.groups {
        for text in [&group.id, &group.title, &group.why] {
            assert!(html.contains(&html_text(text)), "HTML: no group text {text}");
            assert!(markdown.contains(&md_text(text)), "Markdown: no group text {text}");
        }
    }
    for step in &data.report.steps {
        for text in step.errors.iter().chain([&step.intent]) {
            assert!(html.contains(&html_text(text)), "HTML: no text {text}");
            assert!(markdown.contains(text) || markdown.contains(&md_text(text)), "Markdown: no text {text}");
        }
    }

    // The change tree and the summary.
    let tree_line = data.tree.render().lines().nth(1).unwrap().to_string();
    assert!(markdown.contains(&tree_line));
    assert!(html.contains(&html_text(&tree_line)));
    for text in ["rejected", " · 7 steps · 0 statements", "Warnings", "Phase"] {
        assert!(html.contains(text), "HTML: no {text}");
        assert!(markdown.contains(text), "Markdown: no {text}");
    }
    assert!(html.contains(&html_text(&data.report.warnings[0])));

    // The source diffs: only the smallest changed parts, and no unchanged source.
    let md_sources = &markdown[markdown.find("## Sources").unwrap()..];
    let html_sources = &html[html.find("<h2 id=\"sources\">").unwrap()..];
    assert!(md_sources.contains("### `shop_core::cart::Cart::total/S2/body/S0/cond`"));
    assert!(md_sources.contains("- item.qty > MAX_QTY\n+ item.qty >= MAX_QTY"));
    assert!(html_sources.contains("<span class=\"add\">+ item.qty &gt;= MAX_QTY\n</span>"));
    // `Cart::total` contains the changed part `Cart::total/S2/body/S0/cond`, so it does not appear.
    assert!(!md_sources.contains("### `shop_core::cart::Cart::total`\n"));
    assert!(!html_sources.contains("data-source=\"shop_core::cart::Cart::total\""));
    assert!(md_sources.contains("+     let total = cart.total().unwrap_or(0);"));
    assert!(!md_sources.contains("### `shop_cli::load_cart`"));
    assert!(!html_sources.contains("data-source=\"shop_cli::load_cart\""));
}

#[test]
fn the_short_report_does_not_repeat_the_title_of_a_group_as_its_step() {
    let mut data = demo_data();
    data.changeset.groups[0].steps = vec![2];
    let line = "- step 2: \"Return 0 for an empty cart\"";
    assert_eq!(data.changeset.groups[0].title, "Return 0 for an empty cart");
    assert!(!render_markdown(&data, false).contains(line));
    assert!(render_markdown(&data, true).contains(line), "the full report has each step");
    // Negative: a step with an error stays in the short report.
    data.report.steps[1].errors = vec!["the build fails".into()];
    assert!(render_markdown(&data, false).contains(&format!("{line}\n  - error: the build fails")));
}

#[test]
fn html_has_no_remote_urls() {
    let html = render_html(&demo_data());
    for pattern in ["http://", "https://", " src=", "<link", "@import", "url("] {
        assert!(!html.contains(pattern), "the page loads a resource: {pattern}");
    }
}

#[test]
fn text_from_the_data_is_escaped() {
    let mut data = demo_data();
    let evil = "<script>alert('x')</script> & \"q\" *b* `t` [l](u)";
    data.changeset.groups[0].title = format!("Title {evil}");
    data.report.steps[0].errors = vec![format!("Error {evil}")];

    let html = render_html(&data);
    assert!(!html.contains("<script>alert"), "a script tag from the data is not escaped");
    assert!(html.contains("&lt;script&gt;alert(&#39;x&#39;)&lt;/script&gt; &amp; &quot;q&quot;"));
    // The demo sources have Rust generics and references.
    assert!(html.contains("Result&lt;(), Box&lt;dyn Error&gt;&gt;"));
    assert!(!html.contains("Result<(), Box<dyn Error>>"));
    // The report has no script.
    assert!(!html.contains("<script"));

    let markdown = render_markdown(&data, true);
    assert!(!markdown.contains("<script>"), "Markdown: raw HTML from the data");
    // The title is the text of the agent: it is in quote marks, and its quote marks have an escape.
    assert!(
        markdown.contains("\"Title &lt;script&gt;alert('x')&lt;/script&gt; &amp; \\\\\"q\\\\\" \\*b\\* \\`t\\` \\[l\\](u)\""),
        "{markdown}"
    );
}

#[test]
fn empty_data_renders() {
    let data = empty_data();
    let html = render_html(&data);
    let markdown = render_markdown(&data, true);
    assert!(html.contains("No groups."));
    assert!(markdown.contains("No groups."));
}

#[test]
fn a_report_of_the_syntax_phase_says_so() {
    let notice = "Phase 1 only: each compare result is pending.";
    let mut data = demo_data();
    assert!(!render_html(&data).contains(notice) && !render_markdown(&data, true).contains(notice));
    data.report.phase = "syntax".into();
    assert!(render_html(&data).contains(notice) && render_markdown(&data, true).contains(notice));
}

fn html_text(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn md_text(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        match c {
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '&' => out.push_str("&amp;"),
            '\\' | '`' | '*' | '_' | '[' | ']' | '#' | '|' | '~' | '!' | '$' => {
                out.push('\\');
                out.push(c);
            }
            c => out.push(c),
        }
    }
    out
}

#[test]
fn markdown_lists_keep_code_spans() {
    let mut data = semilla_ui::fixture::demo_data();
    data.report.warnings.push("the item `a::b_c` changed".into());
    let text = semilla_ui::export::render_markdown(&data, true);
    assert!(text.contains("the item `a::b_c` changed"), "the code span stays");
}
