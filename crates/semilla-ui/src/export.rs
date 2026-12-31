//! The standalone review report (design sections 11 and 19).
//!
//! `semilla review` writes the report for humans when the reviewer does not use the local UI.
//! There are two formats with the same content:
//!
//! - [`render_html`]: one HTML file. All styles are inline and it has no script, so the file
//!   works offline.
//! - [`render_markdown`]: Markdown for a pull request or a terminal.
//!
//! The groups and their order come from [`ChangeSetSummary::of`], as in the UI.
//!
//! All text in the data comes from source code. The HTML renderer escapes all of it. The
//! Markdown renderer escapes inline text and puts code into code spans and code blocks.

use std::fmt::Write as _;

use semilla_core::{Report, text};

use crate::ctx::{Ctx, contains, item_of};
use crate::summary::{ChangeSetSummary, GroupSummary, StepLine};
use crate::{SourcePair, UiData};

mod md_review;

use md_review::MdReview;

const CSS: &str = r#"
:root {
  color-scheme: light dark;
  --bg: #fbfaf7; --fg: #1f2328; --muted: #646d76; --panel: #ffffff; --panel-2: #f3f1ec;
  --border: #d9d5cc; --accent: #4d7a1f; --code-bg: #f1efe9;
  --added: #1f883d; --added-bg: #dcf5e1; --removed: #c62828; --removed-bg: #fde2e1;
  --changed: #b06d00; --changed-bg: #fff1c9;
  --mono: ui-monospace, SFMono-Regular, Menlo, Consolas, "Liberation Mono", monospace;
  --sans: system-ui, -apple-system, "Segoe UI", Roboto, "Helvetica Neue", Arial, sans-serif;
}
@media (prefers-color-scheme: dark) {
  :root {
    --bg: #14171a; --fg: #e4e6e8; --muted: #9aa3ab; --panel: #1c2024; --panel-2: #23282d;
    --border: #353c43; --accent: #8fc24e; --code-bg: #23282d;
    --added: #56d364; --added-bg: #1d3a24; --removed: #ff7b72; --removed-bg: #47201f;
    --changed: #e3b341; --changed-bg: #3d3115;
  }
}
* { box-sizing: border-box; }
html { -webkit-text-size-adjust: 100%; }
body { margin: 0; background: var(--bg); color: var(--fg); font: 15px/1.5 var(--sans); }
main { max-width: 980px; margin: 0 auto; padding: 16px; }
h1 { font-size: 1.5rem; margin: 0.5rem 0; }
h2 { font-size: 1.25rem; margin: 2rem 0 0.75rem; padding-bottom: 0.25rem; border-bottom: 1px solid var(--border); }
h3 { font-size: 1.05rem; margin: 0; }
a { color: var(--accent); }
code, pre { font-family: var(--mono); font-size: 0.86rem; }
code { background: var(--code-bg); padding: 0 0.25em; border-radius: 4px; overflow-wrap: anywhere; }
pre { background: var(--code-bg); padding: 0.6rem 0.75rem; border-radius: 6px; overflow-x: auto; margin: 0.5rem 0; }
pre code { background: none; padding: 0; }
nav.toc { display: flex; flex-wrap: wrap; gap: 0.25rem 1rem; font-size: 0.9rem; }
.muted { color: var(--muted); }
.chip { display: inline-block; padding: 0 0.5em; border-radius: 999px; border: 1px solid var(--border); font-size: 0.8rem; white-space: nowrap; }
.chip.ok { color: var(--added); border-color: var(--added); }
.chip.bad { color: var(--removed); border-color: var(--removed); }
.chip.warn { color: var(--changed); border-color: var(--changed); }
.verdict { font-size: 1rem; font-weight: 600; }
.notice { background: var(--changed-bg); border-left: 4px solid var(--changed); padding: 0.4rem 0.75rem; border-radius: 4px; margin: 0.5rem 0; }
.notice.bad { background: var(--removed-bg); border-color: var(--removed); }
dl.facts { display: grid; grid-template-columns: repeat(auto-fill, minmax(150px, 1fr)); gap: 0.5rem; margin: 0.75rem 0; }
dl.facts div { background: var(--panel); border: 1px solid var(--border); border-radius: 6px; padding: 0.4rem 0.6rem; }
dl.facts dt { font-size: 0.75rem; color: var(--muted); }
dl.facts dd { margin: 0; font-weight: 600; overflow-wrap: anywhere; }
section.group { background: var(--panel); border: 1px solid var(--border); border-radius: 8px; padding: 0.75rem; margin: 1rem 0; }
.group-head { display: flex; flex-wrap: wrap; align-items: baseline; gap: 0.25rem 0.6rem; }
.group p { margin: 0.35rem 0; }
ul.steps { margin: 0.35rem 0; padding-left: 1.2rem; font-size: 0.9rem; }
ul.steps li { margin: 0.15rem 0; }
pre.diff span { display: block; }
pre.diff .add { background: var(--added-bg); }
pre.diff .del { background: var(--removed-bg); }
.source > summary { cursor: pointer; overflow-wrap: anywhere; }
@media (max-width: 600px) {
  body { font-size: 14px; }
  main { padding: 12px; }
  section.group { padding: 0.5rem; }
}
"#;

/// Renders the report as one self-contained HTML file. The file loads nothing from the network.
#[must_use]
pub fn render_html(data: &UiData) -> String {
    let model = Model::new(data);
    let mut out = String::with_capacity(64 * 1024);
    out.push_str("<!doctype html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n");
    out.push_str("<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n");
    out.push_str("<meta name=\"color-scheme\" content=\"light dark\">\n");
    let _ = writeln!(out, "<title>{TITLE}</title>");
    let _ = writeln!(out, "<style>{CSS}</style>\n</head>\n<body>\n<main>");
    let _ = writeln!(out, "<h1>{TITLE}</h1>");
    let _ = writeln!(out, "<p class=\"muted\">{}</p>", esc(text::AGENT_TEXT_NOTE));
    let statements = if MdReview::any(&model) {
        "<a href=\"#statements\">Review by statement</a>"
    } else {
        ""
    };
    let _ = writeln!(
        out,
        "<nav class=\"toc\"><a href=\"#summary\">Summary</a>{statements}<a href=\"#groups\">Groups</a>\
         <a href=\"#tree\">Change tree</a><a href=\"#sources\">Sources</a></nav>"
    );
    html_summary(&mut out, &model);
    // [R152-4] The review of each statement with its lines comes before the groups.
    MdReview::all_html(&mut out, &model);
    html_groups(&mut out, &model);
    out.push_str("<h2 id=\"tree\">Change tree</h2>\n");
    let _ = writeln!(out, "<pre class=\"tree\">{}</pre>", esc_block(data.tree.render().trim_end()));
    html_sources(&mut out, &model);
    out.push_str("</main>\n");
    out.push_str("</body>\n</html>\n");
    out
}

/// Renders the report as Markdown.
///
/// The default report is short: the summary table, the review of each statement, and the groups.
/// The full report (`full`) has the same content as [`render_html`]: it adds the change tree and
/// all sources.
#[must_use]
pub fn render_markdown(data: &UiData, full: bool) -> String {
    let model = Model::new(data);
    let mut out = String::new();
    let _ = writeln!(out, "# {}\n", md(TITLE));
    let _ = writeln!(out, "{}\n", md(text::AGENT_TEXT_NOTE));
    md_summary(&mut out, &model);
    // [R152-4] The review of each statement with its lines comes before the groups.
    MdReview::all(&mut out, &model);
    md_groups(&mut out, &model, full);
    if full {
        out.push_str("## Change tree\n\n");
        out.push_str(&fence("text", data.tree.render().trim_end(), ""));
        out.push('\n');
        md_sources(&mut out, &model);
    } else {
        out.push_str("The change tree and all sources: `semilla review --md FILE --full`.\n");
    }
    out
}

// ---------------------------------------------------------------------------------------------
// The model: the data in the review order.

const TITLE: &str = "Semilla review report";

struct Model<'a> {
    data: &'a UiData,
    summary: ChangeSetSummary,
    /// The anchors in `data.sources` with a changed text. A source that contains a smaller
    /// changed part of the same item is not in the list.
    sources: Vec<&'a str>,
}

impl<'a> Model<'a> {
    fn new(data: &'a UiData) -> Model<'a> {
        let changed: Vec<&str> = data
            .sources
            .iter()
            .filter(|(_, pair)| pair.before != pair.after)
            .map(|(key, _)| key.as_str())
            .collect();
        // Only the smallest changed parts: a source goes out when a changed part of the same
        // item is inside it (for example `f/S0/cond` is inside `f`).
        let inner = |key: &str| {
            changed
                .iter()
                .any(|other| *other != key && item_of(other) == item_of(key) && contains(key, other))
        };
        let sources = changed.iter().copied().filter(|key| !inner(key)).collect();
        Model {
            data,
            summary: ChangeSetSummary::of(&Ctx::new(data.clone())),
            sources,
        }
    }

    fn report(&self) -> &Report {
        &self.data.report
    }

    /// True if a notice has the scope of the compare results: the notice with the list of the
    /// checked configurations says it.
    fn scope_shown(&self) -> bool {
        self.report()
            .notices
            .iter()
            .any(|notice| notice.contains(semilla_core::report::CONFIG_SCOPE))
    }

    /// A notice for a phase 1 report.
    fn phase_notice(&self) -> Option<&'static str> {
        (self.report().phase == "syntax").then_some("Phase 1 only: each compare result is pending.")
    }

    fn phase_label(&self) -> &str {
        match self.report().phase.as_str() {
            "" => "unknown",
            "syntax" => "1 (syntax)",
            "full" => "2 (full)",
            other => other,
        }
    }

    /// The rows of the summary table as `(label, value)`.
    fn rows(&self) -> Vec<(&'static str, String)> {
        let summary = &self.summary;
        vec![
            ("Result", summary.result_word().to_string()),
            ("Phase", self.phase_label().to_string()),
            ("Groups", summary.groups.len().to_string()),
            ("Steps", summary.step_count.to_string()),
            ("Statements", summary.statement_count.to_string()),
            ("Base tree", short_hash(&summary.base_tree)),
            ("Head tree", short_hash(&summary.head_tree)),
        ]
    }

    /// The problems of the change set, each list with its title.
    fn problems(&self) -> [(&'static str, &[String]); 2] {
        [
            ("Organization errors", &self.report().organization),
            ("Warnings", &self.report().warnings),
        ]
    }

    /// The text of the result line after the result word: the count of the steps and of the
    /// statements, as in the result line of `semilla tag`.
    fn counts_text(&self) -> String {
        let count = |count: usize, noun: &str| format!("{count} {noun}{}", if count == 1 { "" } else { "s" });
        format!(
            "{} · {}",
            count(self.summary.step_count, "step"),
            count(self.summary.statement_count, "statement")
        )
    }

    fn source(&self, key: &str) -> &SourcePair {
        &self.data.sources[key]
    }
}

impl GroupSummary {
    /// The steps of the group for its title, for example `steps 4–5` or `step 2`.
    fn steps_label(&self) -> String {
        let mut sorted: Vec<usize> = self.steps.iter().map(|step| step.index).collect();
        sorted.sort_unstable();
        match sorted.as_slice() {
            [] => "no steps".to_string(),
            [one] => format!("step {one}"),
            [first, .., last] if last - first + 1 == sorted.len() => format!("steps {first}–{last}"),
            all => format!("steps {}", all.iter().map(usize::to_string).collect::<Vec<_>>().join(", ")),
        }
    }

    /// The title or the `why` of the group: the words of the agent, in quote marks (batch 5k,
    /// A3). A group that the report makes (the steps with no group) has text of Semilla.
    fn agent_text(&self, words: &str) -> String {
        if self.synthetic { words.to_string() } else { text::quoted(words) }
    }

    /// True if the one step of the group says only the title of the group again.
    fn repeats_title(&self) -> bool {
        matches!(self.steps.as_slice(), [step] if step.intent == self.title && step.errors.is_empty())
    }
}

impl StepLine {
    /// The step with its errors as one item of an HTML list.
    fn html(&self, out: &mut String) {
        let _ = write!(out, "<li data-step=\"{0}\">step {0}: {1}", self.index, esc(&text::quoted(&self.intent)));
        for error in &self.errors {
            let _ = write!(out, "<div class=\"notice bad\">error: {}</div>", esc(error));
        }
        out.push_str("</li>\n");
    }

    /// The step with its errors as one item of a Markdown list.
    fn markdown(&self, out: &mut String) {
        let _ = writeln!(out, "- step {}: {}", self.index, md(&text::quoted(&self.intent)));
        md_list(out, "  - error: ", &self.errors);
    }
}

fn short_hash(hash: &str) -> String {
    if hash.is_empty() {
        "—".to_string()
    } else {
        hash.chars().take(12).collect()
    }
}

// ---------------------------------------------------------------------------------------------
// The line diff.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Line {
    Same,
    Del,
    Add,
}

/// A simple line diff (longest common subsequence). Large inputs fall back to "all removed,
/// then all added" for the middle part.
fn line_diff<'t>(before: &'t str, after: &'t str) -> Vec<(Line, &'t str)> {
    let a: Vec<&str> = if before.is_empty() { Vec::new() } else { before.lines().collect() };
    let b: Vec<&str> = if after.is_empty() { Vec::new() } else { after.lines().collect() };
    let prefix = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let suffix = a[prefix..].iter().rev().zip(b[prefix..].iter().rev()).take_while(|(x, y)| x == y).count();
    let (mid_a, mid_b) = (&a[prefix..a.len() - suffix], &b[prefix..b.len() - suffix]);
    let mut out: Vec<(Line, &str)> = a[..prefix].iter().map(|line| (Line::Same, *line)).collect();
    let (len_a, len_b) = (mid_a.len(), mid_b.len());
    if len_a * len_b > 4_000_000 {
        out.extend(mid_a.iter().map(|line| (Line::Del, *line)));
        out.extend(mid_b.iter().map(|line| (Line::Add, *line)));
    } else {
        // lcs[i][j] = the length of the LCS of mid_a[i..] and mid_b[j..].
        let mut lcs = vec![vec![0u32; len_b + 1]; len_a + 1];
        for i in (0..len_a).rev() {
            for j in (0..len_b).rev() {
                lcs[i][j] = if mid_a[i] == mid_b[j] {
                    lcs[i + 1][j + 1] + 1
                } else {
                    lcs[i + 1][j].max(lcs[i][j + 1])
                };
            }
        }
        let (mut i, mut j) = (0, 0);
        while i < len_a || j < len_b {
            if i < len_a && j < len_b && mid_a[i] == mid_b[j] {
                out.push((Line::Same, mid_a[i]));
                i += 1;
                j += 1;
            } else if i < len_a && (j == len_b || lcs[i + 1][j] >= lcs[i][j + 1]) {
                // At a tie, the removed line comes before the added line.
                out.push((Line::Del, mid_a[i]));
                i += 1;
            } else {
                out.push((Line::Add, mid_b[j]));
                j += 1;
            }
        }
    }
    out.extend(a[a.len() - suffix..].iter().map(|line| (Line::Same, *line)));
    out
}

/// The diff as text lines with ` `, `-`, and `+` marks.
fn diff_text(before: &str, after: &str) -> String {
    let mut out = String::new();
    for (kind, line) in line_diff(before, after) {
        out.push(match kind {
            Line::Same => ' ',
            Line::Del => '-',
            Line::Add => '+',
        });
        out.push(' ');
        out.push_str(line);
        out.push('\n');
    }
    out.trim_end_matches('\n').to_string()
}

/// The source pair as a diff, with headers as in a unified diff.
fn source_diff(key: &str, pair: &SourcePair) -> String {
    let before = if pair.before.is_some() {
        format!("--- before: {key}")
    } else {
        "--- (does not exist before)".to_string()
    };
    let after = if pair.after.is_some() {
        format!("+++ after: {key}")
    } else {
        "+++ (does not exist after)".to_string()
    };
    let body = diff_text(pair.before.as_deref().unwrap_or(""), pair.after.as_deref().unwrap_or(""));
    format!("{before}\n{after}\n{body}")
}

// ---------------------------------------------------------------------------------------------
// HTML.

/// Escapes inline text for HTML element content and attribute values. Each hidden character
/// (a control character, a bidirectional control, a line break) shows as an escape (5k, A2).
fn esc(text: &str) -> String {
    html_escape(&text::inline(text))
}

/// Escapes the text of a block (a `pre` element): the line breaks stay.
fn esc_block(text: &str) -> String {
    html_escape(&text::block(text))
}

fn html_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

fn html_list(out: &mut String, class: &str, items: &[String]) {
    let _ = writeln!(out, "<ul class=\"{class}\">");
    for item in items {
        let _ = writeln!(out, "<li>{}</li>", esc(item));
    }
    out.push_str("</ul>\n");
}

fn html_diff(out: &mut String, before: &str, after: &str, header: Option<(&str, &str)>) {
    out.push_str("<pre class=\"diff\">");
    if let Some((old, new)) = header {
        let _ = write!(
            out,
            "<span class=\"muted\">{}\n</span><span class=\"muted\">{}\n</span>",
            esc(old),
            esc(new)
        );
    }
    for (kind, line) in line_diff(before, after) {
        let (class, mark) = match kind {
            Line::Same => ("ctx", ' '),
            Line::Del => ("del", '-'),
            Line::Add => ("add", '+'),
        };
        // Each line ends with a line break, so a copy of the text keeps the lines.
        let _ = write!(out, "<span class=\"{class}\">{mark} {}\n</span>", esc(line));
    }
    out.push_str("</pre>\n");
}

fn html_summary(out: &mut String, model: &Model) {
    for notice in &model.report().notices {
        let _ = writeln!(out, "<p class=\"notice\">{}</p>", esc(notice));
    }
    out.push_str("<h2 id=\"summary\">Summary</h2>\n");
    let verdict = model.summary.result_word();
    let class = match verdict {
        "accepted" => "ok",
        "not complete" => "warn",
        _ => "bad",
    };
    let _ = writeln!(
        out,
        "<p class=\"verdict\">result: <span class=\"chip {class}\">{verdict}</span> · {}</p>",
        esc(&model.counts_text())
    );
    if let Some(notice) = model.phase_notice() {
        let _ = writeln!(out, "<p class=\"notice\">{}</p>", esc(notice));
    }
    if !model.scope_shown() {
        let _ = writeln!(out, "<p class=\"note\">{}</p>", esc(semilla_core::report::CONFIG_SCOPE));
    }
    out.push_str("<dl class=\"facts\">\n");
    for (label, value) in model.rows() {
        let _ = writeln!(out, "<div><dt>{}</dt><dd>{}</dd></div>", esc(label), esc(&value));
    }
    out.push_str("</dl>\n");
    for (title, items) in model.problems().iter().filter(|(_, items)| !items.is_empty()) {
        let _ = writeln!(out, "<h3>{title}</h3>");
        html_list(out, &title.to_lowercase().replace(' ', "-"), items);
    }
}

fn html_groups(out: &mut String, model: &Model) {
    out.push_str("<h2 id=\"groups\">Groups</h2>\n");
    if model.summary.groups.is_empty() {
        out.push_str("<p class=\"muted\">No groups.</p>\n");
    }
    for group in &model.summary.groups {
        let _ = writeln!(
            out,
            "<section class=\"group\" id=\"group-{0}\" data-group=\"{0}\">\n<div class=\"group-head\"><code>{0}</code> <span class=\"muted\">{1}</span><h3>{2}</h3></div>",
            esc(&group.id),
            esc(&group.steps_label()),
            esc(&group.agent_text(&group.title)),
        );
        if !group.why.is_empty() {
            let _ = writeln!(out, "<p>{}</p>", esc(&group.agent_text(&group.why)));
        }
        html_steps(out, group);
        out.push_str("</section>\n");
    }
}

fn html_steps(out: &mut String, group: &GroupSummary) {
    if group.steps.is_empty() {
        return;
    }
    out.push_str("<ul class=\"steps\">\n");
    group.steps.iter().for_each(|step| step.html(out));
    out.push_str("</ul>\n");
}

fn html_sources(out: &mut String, model: &Model) {
    out.push_str("<h2 id=\"sources\">Sources</h2>\n");
    if model.sources.is_empty() {
        out.push_str("<p class=\"muted\">No changed sources.</p>\n");
    }
    for (index, key) in model.sources.iter().enumerate() {
        let pair = model.source(key);
        let _ = writeln!(out, "<details class=\"source\" id=\"source-{index}\" data-source=\"{}\" open>", esc(key));
        let _ = writeln!(out, "<summary><code>{}</code></summary>", esc(key));
        let old = if pair.before.is_some() {
            format!("--- before: {key}")
        } else {
            "--- (does not exist before)".to_string()
        };
        let new = if pair.after.is_some() {
            format!("+++ after: {key}")
        } else {
            "+++ (does not exist after)".to_string()
        };
        html_diff(
            out,
            pair.before.as_deref().unwrap_or(""),
            pair.after.as_deref().unwrap_or(""),
            Some((&old, &new)),
        );
        out.push_str("</details>\n");
    }
}

// ---------------------------------------------------------------------------------------------
// Markdown.

/// Like [`md`], but text between backticks becomes a code span. The verifier messages use
/// backticks for code.
fn md_with_code(text: &str) -> String {
    let parts: Vec<&str> = text.split('`').collect();
    if parts.len() % 2 == 0 {
        // The backticks are not in pairs: escape all of them.
        return md(text);
    }
    // A code part has no backtick and no line break: it cannot close its span.
    let last = parts.len() - 1;
    parts
        .iter()
        .enumerate()
        .map(|(index, part)| {
            if index % 2 == 1 {
                format!("`{}`", text::inline(part))
            } else {
                md_part(part, index == 0, index == last)
            }
        })
        .collect()
}

/// Escapes inline Markdown text (5k, A2). Each hidden character shows as an escape, also a
/// line break. The text cannot start or close a block: a heading, a quote, a fence, a table,
/// a list, or HTML.
fn md(text: &str) -> String {
    md_part(text, true, true)
}

/// A part of an inline text. `first`: the part can be at the start of a line, so a mark that
/// starts a list, a heading line, or a code block there gets an escape.
fn md_part(text: &str, first: bool, last: bool) -> String {
    let text = text::inline(text);
    // White space at the start of a line can start a code block.
    let text = if first { text.trim_start_matches(' ') } else { text.as_str() };
    let mut out = String::with_capacity(text.len());
    // The digits at the start: `1.` and `1)` start a list.
    let digits = if first {
        text.chars().take_while(char::is_ascii_digit).count()
    } else {
        0
    };
    for (index, c) in text.chars().enumerate() {
        match c {
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '&' => out.push_str("&amp;"),
            '\\' | '`' | '*' | '_' | '[' | ']' | '#' | '|' | '~' | '!' | '$' => {
                out.push('\\');
                out.push(c);
            }
            '-' | '+' | '=' if first && index == 0 => {
                out.push('\\');
                out.push(c);
            }
            '.' | ')' if digits > 0 && index == digits => {
                out.push('\\');
                out.push(c);
            }
            c => out.push(c),
        }
    }
    // Two spaces at the end of a line are a line break.
    if last {
        out.truncate(out.trim_end_matches(' ').len());
    }
    out
}

/// An inline code span. It uses a backtick run longer than any run in the text.
fn code(text: &str) -> String {
    let text = text::inline(text);
    let ticks = "`".repeat(longest_run(&text, '`') + 1);
    let pad = if text.starts_with('`') || text.ends_with('`') || text.starts_with(' ') {
        " "
    } else {
        ""
    };
    format!("{ticks}{pad}{text}{pad}{ticks}")
}

/// A fenced code block. Each line has the indent, so the block can be part of a list item.
fn fence(lang: &str, body: &str, indent: &str) -> String {
    let body = &text::block(body);
    let ticks = "`".repeat(longest_run(body, '`').max(2) + 1);
    let mut out = format!("{indent}{ticks}{lang}\n");
    for line in body.lines() {
        out.push_str(indent);
        out.push_str(line);
        out.push('\n');
    }
    let _ = writeln!(out, "{indent}{ticks}");
    out
}

fn longest_run(text: &str, c: char) -> usize {
    let (mut best, mut run) = (0, 0);
    for ch in text.chars() {
        run = if ch == c { run + 1 } else { 0 };
        best = best.max(run);
    }
    best
}

/// Each item on its own line after `mark`.
fn md_list(out: &mut String, mark: &str, items: &[String]) {
    for item in items {
        let _ = writeln!(out, "{mark}{}", md_with_code(item));
    }
}

fn md_summary(out: &mut String, model: &Model) {
    // The base commit and its Semilla check come first (design 25.2).
    for notice in &model.report().notices {
        let _ = writeln!(out, "> {}\n", md_with_code(notice));
    }
    let _ = writeln!(
        out,
        "## Summary\n\nresult: **{}** · {}\n",
        model.summary.result_word(),
        md(&model.counts_text())
    );
    if let Some(notice) = model.phase_notice() {
        let _ = writeln!(out, "> **{}**\n", md(notice));
    }
    if !model.scope_shown() {
        let _ = writeln!(out, "{}\n", md(semilla_core::report::CONFIG_SCOPE));
    }
    out.push_str("| Part | Value |\n|---|---|\n");
    for (label, value) in model.rows() {
        let _ = writeln!(out, "| {} | {} |", md(label), md(&value));
    }
    out.push('\n');
    for (title, items) in model.problems().iter().filter(|(_, items)| !items.is_empty()) {
        let _ = writeln!(out, "### {title}\n");
        md_list(out, "- ", items);
        out.push('\n');
    }
}

fn md_groups(out: &mut String, model: &Model, full: bool) {
    out.push_str("## Groups\n\n");
    if model.summary.groups.is_empty() {
        out.push_str("No groups.\n\n");
    }
    for group in &model.summary.groups {
        let _ = writeln!(
            out,
            "### {} · {} · {}\n",
            code(&group.id),
            md(&group.steps_label()),
            md(&group.agent_text(&group.title))
        );
        if !group.why.is_empty() {
            let _ = writeln!(out, "{}\n", md(&group.agent_text(&group.why)));
        }
        // The short report does not repeat the title of the group as the text of its one step.
        if full || !group.repeats_title() {
            md_steps(out, group);
        }
    }
}

fn md_steps(out: &mut String, group: &GroupSummary) {
    if group.steps.is_empty() {
        return;
    }
    out.push_str("Steps:\n\n");
    group.steps.iter().for_each(|step| step.markdown(out));
    out.push('\n');
}

fn md_sources(out: &mut String, model: &Model) {
    out.push_str("## Sources\n\n");
    if model.sources.is_empty() {
        out.push_str("No changed sources.\n");
    }
    for key in &model.sources {
        let _ = writeln!(out, "### {}\n", code(key));
        out.push_str(&fence("diff", &source_diff(key, model.source(key)), ""));
        out.push('\n');
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diff_marks_lines() {
        let diff = diff_text("a\nb\nc", "a\nx\nc\nd");
        assert_eq!(diff, "  a\n- b\n+ x\n  c\n+ d");
        assert_eq!(diff_text("", "new"), "+ new");
        assert_eq!(diff_text("old", ""), "- old");
    }

    #[test]
    fn markdown_escapes() {
        assert_eq!(md("a <b> *c*"), "a &lt;b&gt; \\*c\\*");
        assert_eq!(code("x`y"), "``x`y``");
        assert_eq!(code("`x"), "`` `x ``");
        assert!(fence("text", "```\nin", "").starts_with("````text\n"));
    }

    #[test]
    fn the_text_of_the_agent_cannot_start_a_block() {
        // Batch 5k, A2: inline text stays on one line and in its block.
        assert_eq!(md("a\nresult: accepted\u{1b}[8m"), "a\\\\nresult: accepted\\\\u{1b}\\[8m");
        for start in [
            "# title",
            "> quote",
            "- item",
            "+ item",
            "* item",
            "1. item",
            "2) item",
            "```",
            "~~~",
            "| a | b |",
            "<details>",
            "=== ",
            "    code",
            "\tcode",
            "---",
        ] {
            let text = md(start);
            let first = text.chars().next().unwrap();
            assert!(first == '\\' || first == '&' || first.is_ascii_alphanumeric(), "{start:?} gives {text:?}");
            assert!(
                !text.contains('\n') && !text.contains('|') || text.contains("\\|"),
                "{start:?} gives {text:?}"
            );
        }
        assert_eq!(md("1. item"), "1\\. item");
        assert_eq!(md("a | b"), "a \\| b");
        assert_eq!(md("\u{202e}x\u{200b}"), "\\\\u{202e}x\\\\u{200b}");
        // A code span and a code fence are longer than each run of backticks in the content. A
        // line break cannot end a code span. A fence keeps its line breaks.
        assert_eq!(code("a\n```\nb"), "````a\\n```\\nb````");
        let block = fence("diff", "+ a\u{1b}[8m\r\n````\n+ b\u{202e}", "");
        assert_eq!(block, "`````diff\n+ a\\u{1b}[8m\\r\n````\n+ b\\u{202e}\n`````\n");
        // The HTML report: the same escapes, then the HTML escape.
        assert_eq!(esc("a\n<b>\u{1b}"), "a\\n&lt;b&gt;\\u{1b}");
        assert_eq!(esc_block("a\n<b>\u{1b}"), "a\n&lt;b&gt;\\u{1b}");
    }
}
