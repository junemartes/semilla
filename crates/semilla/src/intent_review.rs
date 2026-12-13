//! Review two source trees without opening a session or running a build.

use std::io::Write as _;
use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::{Context, Result};
use clap::Subcommand;
use semilla_core::treeform::TreeForm;
use semilla_transform::{Files, Mapping, ReviewOptions, ViewFold};
use semilla_ui::statements::StatementView;

use crate::app::treereview::StoredReview;

#[derive(Subcommand)]
pub(crate) enum IntentAction {
    /// [R137-4] The guide of the tree intent file (`.semilla/intent/step.intent`, a list of
    /// transformations of the old syntax tree, design 137). Plain text: no network and no
    /// browser.
    Doc,
    /// Read Rust from stdin and emit its full syntax tree with UTF-8 byte ranges.
    Syntax,
    /// Review the checked diff of an intent file against two source directories.
    Review {
        /// Show changed Rust decisions and exits. With --html, open in method graph mode.
        #[arg(long)]
        flow: bool,
        /// Show only this intent step, numbered from 1 in file order.
        #[arg(long)]
        step: Option<usize>,
        /// Write an interactive offline report. The file contains all steps.
        /// --flow and --step set the initial view.
        #[arg(long, value_name = "FILE")]
        html: Option<PathBuf>,
        /// Show removed lines in full.
        #[arg(long, conflicts_with = "folded")]
        full: bool,
        /// Fold large changes.
        #[arg(long)]
        folded: bool,
        old: PathBuf,
        new: PathBuf,
        intent: PathBuf,
    },
}

/// A preorder stream permits lazy expansion without nesting the JSON
/// as deeply as the source. A token has a range and no children.
#[derive(serde::Serialize)]
struct SyntaxEntry {
    parent: Option<usize>,
    kind: String,
    start: usize,
    end: usize,
    token: bool,
}

impl IntentAction {
    fn syntax(text: &str) -> Vec<SyntaxEntry> {
        use semilla_syntax::rs::{Edition, WalkEvent, ast};
        let root = ast::SourceFile::parse(text, Edition::Edition2021).syntax_node();
        let mut path = Vec::new();
        let mut entries = Vec::new();
        root.preorder_with_tokens().for_each(|event| match event {
            WalkEvent::Enter(node) => {
                let parent = path.last().copied();
                path.push(entries.len());
                entries.push(SyntaxEntry {
                    parent,
                    kind: format!("{:?}", node.kind()),
                    start: usize::from(node.text_range().start()),
                    end: usize::from(node.text_range().end()),
                    token: node.as_token().is_some(),
                });
            }
            WalkEvent::Leave(_) => {
                path.pop();
            }
        });
        entries
    }

    pub(crate) fn run(&self) -> Result<ExitCode> {
        if matches!(self, Self::Syntax) {
            let text = std::io::read_to_string(std::io::stdin().lock())?;
            serde_json::to_writer(std::io::stdout().lock(), &Self::syntax(&text))?;
            return Ok(ExitCode::SUCCESS);
        }
        let Self::Review {
            flow,
            step,
            full,
            folded,
            html,
            old,
            new,
            intent,
        } = self
        else {
            print!("{}", semilla_transform::GUIDE);
            return Ok(ExitCode::SUCCESS);
        };
        let load = |path: &PathBuf| Files::load(path).map_err(|error| anyhow::anyhow!("{}: {error}", path.display()));
        let (old, new) = (load(old)?, load(new)?);
        let text = std::fs::read_to_string(intent).map_err(|error| anyhow::anyhow!("{}: {error}", intent.display()))?;
        let verdict = Mapping {
            old: &old,
            new: &new,
            text: &text,
        }
        .check();
        if !verdict.accepted() {
            print!("{}", verdict.report());
            return Ok(ExitCode::FAILURE);
        }
        let fold = match (full, folded) {
            (true, _) => ViewFold::Carried,
            (_, true) => ViewFold::Large,
            _ => ViewFold::default(),
        };
        let options = ReviewOptions {
            flow: *flow,
            step: *step,
            fold,
        };
        if let Some(path) = html {
            let review = StoredReview { verdict: &verdict };
            let data = review.fold(fold).map_err(anyhow::Error::msg)?;
            let (notes, notes_line) = review.notes();
            let (method_graphs, mut project) = verdict.review_graphs().unwrap_or_default();
            old.index_project(&new, &mut project);
            let form = TreeForm {
                method_graphs,
                project,
                control_flow: verdict.control_flow().unwrap_or_default(),
                notes,
                notes_line,
                ..TreeForm::default()
            };
            let page = StatementView::intent_html(&form, &data, *flow, *step)?;
            let mut file = std::fs::File::create_new(path).with_context(|| format!("create {}", path.display()))?;
            file.write_all(page.as_bytes())?;
            println!("{}", path.display());
        } else {
            print!("{}", verdict.review_selected(options).map_err(anyhow::Error::msg)?);
        }
        Ok(ExitCode::SUCCESS)
    }
}

#[cfg(test)]
mod tests {
    use std::process::{Command, Stdio};

    use semilla_core::methodflow::ProjectFlow;
    use semilla_transform::{Files, Mapping};

    #[test]
    fn syntax_ranges_recover_all_tokens_including_unicode_and_trivia() {
        let text = "trait Run { fn run(&self); } // café\n";
        let entries = super::IntentAction::syntax(text);
        assert!(entries[0].parent.is_none());
        assert!(entries.iter().skip(1).all(|entry| entry.parent.is_some()));
        assert!(entries.iter().any(|entry| entry.kind == "TRAIT"));
        assert_eq!(
            entries.iter().filter(|e| e.token).map(|e| &text[e.start..e.end]).collect::<String>(),
            text
        );
    }

    /// The same body can occur as a new method or an unchanged neighbor.
    /// Both readers must agree on every label, parent and successor.
    #[test]
    fn deferred_graphs_match_the_checked_graph_and_reopen_from_cache() {
        let code = r"
            fn run() {
                let Some(x) = read() else { return };
                'outer: while a && b {
                    loop { if done { break 'outer; } continue 'outer; }
                }
                let y = if ready()? && x { start(); run() } else if busy { wait() } else { skip() };
                match y { Some(t) if ok(t) => work(t)?, _ => fallback() }
                for job in queue()? { if skip(job) { continue } save(job); }
                while has_job()? { process(); }
                let result = valid() || ready();
                { start(); 'scope: { if stop { break 'scope; } run(); } end(); }
                let f = || { if valid() { return 1; } 2 };
                let g = async { save()?; finish() };
                done()
            }
        ";
        let old = Files::default();
        let new = Files::from_texts([("lib.rs".to_string(), code.to_string())].into());
        let verdict = Mapping {
            old: &old,
            new: &new,
            text: r#"add file "lib.rs""#,
        }
        .check();
        let expected = verdict.method_graphs().unwrap();
        let mut project = ProjectFlow::default();
        new.index_project(&new, &mut project);
        let source = serde_json::to_string(&project).unwrap();
        assert_eq!(project, serde_json::from_str(&source).unwrap());
        assert!(!source.contains("\"nodes\"") && !source.contains("\"edges\""));
        let test = r"
            const check = require('node:assert/strict');
            global.window = global;
            require(process.argv[1]);
            const [sources, graphs] = JSON.parse(require('fs').readFileSync(0, 'utf8'));
            check.equal(sources.length, 3);
            check.equal(sources.length, graphs.length);
            const routes = g => g.edges.map(e => [e.from, e.to, e.new]).sort();
            sources.forEach((source, i) => {
              const actual = contextGraph(source), expected = graphs[i];
              check.strictEqual(contextGraph(source), actual);
              check.notStrictEqual(contextGraph(JSON.parse(JSON.stringify(source))), actual);
              check.deepEqual(actual.new, expected.new);
              check.deepEqual(actual.nodes.map(n => n.new), expected.nodes.map(n => n.new));
              check.deepEqual(routes(actual), routes(expected));
              check.ok(actual.nodes.every(n => n.status === 'same' && !n.statements.length));
            });
        ";
        let script = concat!(env!("CARGO_MANIFEST_DIR"), "/../semilla-ui/assets/context-flow.js");
        let mut command = Command::new("node");
        command.args(["-e", test, script]).stdin(Stdio::piped()).stderr(Stdio::piped());
        let mut child = match command.spawn() {
            Ok(child) => child,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                eprintln!("skip JS comparison because Node is unavailable");
                return;
            }
            Err(error) => panic!("{error}"),
        };
        serde_json::to_writer(child.stdin.take().unwrap(), &(&project.context, &expected)).unwrap();
        let result = child.wait_with_output().unwrap();
        assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
    }
}
