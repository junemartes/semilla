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

impl IntentAction {
    pub(crate) fn run(&self) -> Result<ExitCode> {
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
            let form = TreeForm {
                method_graphs: verdict.method_graphs().unwrap_or_default(),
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
