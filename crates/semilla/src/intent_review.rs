//! Review two source trees without opening a session or running a build.

use std::io::Write as _;
use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::{Context, Result};
use clap::Subcommand;
use semilla_transform::{ReviewOptions, ViewFold};
use semilla_view::{IntentSource, StoredReview, SyntaxEntry};

use crate::graph_page::{Analyzer, GraphPage};

#[derive(Subcommand)]
pub(crate) enum IntentAction {
    /// [R137-4] The guide of the tree intent file (`.semilla/intent/step.intent`, a list of
    /// transformations of the old syntax tree, design 137). Plain text: no network and no
    /// browser.
    Doc,
    /// Read a source file from stdin and emit its full syntax tree with UTF-8 byte ranges.
    Syntax {
        /// The path of the file. Its extension gives the language: Rust, JavaScript,
        /// TypeScript, or Python.
        #[arg(long, value_name = "PATH", default_value = "lib.rs")]
        file: String,
    },
    /// Review the checked diff of an intent file against two source directories.
    Review {
        /// Show changed decisions and exits. With --html, the report shows them at the start.
        #[arg(long)]
        flow: bool,
        /// Show only this intent step, numbered from 1 in file order.
        #[arg(long)]
        step: Option<usize>,
        /// Write an interactive offline report. The file contains all steps.
        /// --flow and --step set the initial view.
        #[arg(long, value_name = "FILE")]
        html: Option<PathBuf>,
        /// Write the graph page to this file, with its names and types. It works with no server.
        #[arg(long, value_name = "FILE", conflicts_with = "html")]
        graph: Option<PathBuf>,
        /// Write the graph page into this new folder, for a server of many reviews.
        #[arg(long, value_name = "FOLDER", conflicts_with_all = ["html", "graph"])]
        graph_folder: Option<PathBuf>,
        /// Start no language server: the graph page has no names and no types.
        #[arg(long)]
        no_analyzer: bool,
        /// Keep the results of the language servers and the built macros in this folder. The next run
        /// is faster.
        #[arg(long, value_name = "FOLDER", conflicts_with = "no_analyzer")]
        analyzer_folder: Option<PathBuf>,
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

impl IntentAction {
    pub(crate) fn run(&self) -> Result<ExitCode> {
        if let Self::Syntax { file } = self {
            let text = std::io::read_to_string(std::io::stdin().lock())?;
            let entries = SyntaxEntry::of(file, &text).with_context(|| format!("no syntax tree for a file with the name `{file}`"))?;
            serde_json::to_writer(std::io::stdout().lock(), &entries)?;
            return Ok(ExitCode::SUCCESS);
        }
        let Self::Review {
            flow,
            step,
            full,
            folded,
            html,
            graph,
            graph_folder,
            no_analyzer,
            analyzer_folder,
            old,
            new,
            intent,
        } = self
        else {
            print!("{}", semilla_transform::GUIDE);
            return Ok(ExitCode::SUCCESS);
        };
        let source = IntentSource::load(old, new, intent).map_err(anyhow::Error::msg)?;
        let verdict = source.check();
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
            let data = review.offline(options).map_err(anyhow::Error::msg)?;
            let page = semilla_ui::statements::intent_html(data)?;
            let mut file = std::fs::File::create_new(path).with_context(|| format!("create {}", path.display()))?;
            file.write_all(page.as_bytes())?;
            println!("{}", path.display());
        } else if graph.is_some() || graph_folder.is_some() {
            let review = StoredReview { verdict: &verdict };
            let view = review.offline(options).map_err(anyhow::Error::msg)?.view;
            let analyzer = if *no_analyzer {
                Analyzer::Off
            } else {
                Analyzer::On {
                    project_code: true,
                    folder: analyzer_folder.clone(),
                    author: None,
                }
            };
            let data = GraphPage::of_folders(old, new, intent, view)?.complete(&analyzer)?;
            if let Some(path) = graph {
                let mut file = std::fs::File::create_new(path).with_context(|| format!("create {}", path.display()))?;
                file.write_all(data.offline_html()?.as_bytes())?;
                println!("{}", path.display());
            }
            if let Some(path) = graph_folder {
                data.packed()?.write_folder(path).with_context(|| format!("write {}", path.display()))?;
                println!("{}", path.display());
            }
        } else {
            print!("{}", verdict.review_selected(options).map_err(anyhow::Error::msg)?);
        }
        Ok(ExitCode::SUCCESS)
    }
}
