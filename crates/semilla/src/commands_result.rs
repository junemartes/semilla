//! The commands of the results: `status`, `review`, `worker`, `verify`, `tag`, `load`, and
//! `ui`.

use std::ops::ControlFlow::{Break, Continue};
use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::{Context as _, Result};

use super::Handled;
use crate::app::{self, App};
use crate::{Command, background};
use semilla_repo::configs;

/// The options of `semilla review`.
struct ReviewOptions {
    target: Option<String>,
    md: Option<PathBuf>,
    html: Option<PathBuf>,
    graph: Option<PathBuf>,
    no_analyzer: bool,
    full: bool,
    /// [R152-9] With a file: also print the review of each statement on the terminal.
    print: bool,
    /// [R152-3] The folds of the review view of each statement.
    fold: semilla_core::treereview::ReviewFold,
    wait: u64,
    port: u16,
}

impl App {
    /// The commands of the results: `status`, `review`, `worker`, `verify`, `tag`, `load`, and
    /// `ui`.
    pub(super) fn result_command(&mut self, command: Command) -> Handled {
        match command {
            Command::Status {
                commit,
                wait,
                no_wait,
                verbose,
                ..
            } => {
                // Batch 5k: a reviewer has no use for a list of pending facts, so `status <commit>`
                // waits for the full check. `status` with no commit shows the present state.
                let wait = match wait {
                    None if commit.is_some() && !no_wait => Some(600),
                    wait => wait,
                };
                let text = self.status(commit.as_deref(), wait, verbose)?;
                println!("{text}");
                // Batch 5y, A3: a result that is rejected or not complete has the exit code 1. For a
                // commit, a result with no phase 2 is not a result. For the session, phase 2 can
                // run in the background: that state keeps the exit code 0.
                if app::result_fails(&text, commit.is_some()) {
                    return Ok(Break(ExitCode::from(1)));
                }
            }
            Command::Review {
                target,
                md,
                html,
                graph,
                no_analyzer,
                full,
                folded,
                print,
                wait,
                port,
                ..
            } => {
                let fold = match (full, folded) {
                    (true, _) => semilla_core::treereview::ReviewFold::Carried,
                    (_, true) => semilla_core::treereview::ReviewFold::Large,
                    _ => semilla_core::treereview::ReviewFold::default(),
                };
                let options = ReviewOptions {
                    target,
                    md,
                    html,
                    graph,
                    no_analyzer,
                    full,
                    print,
                    fold,
                    wait,
                    port,
                };
                return self.review_command(options).map(Break);
            }
            Command::Worker => {
                if !background::run_worker(self, true)? {
                    eprintln!("[worker] another worker runs");
                }
            }
            Command::Verify { commit: Some(commit), .. } => {
                let commit = semilla_core::text::quoted(&commit);
                anyhow::bail!(
                    "`semilla verify` takes no commit ({commit}): it checks the session of this folder. For the result of a commit, use `semilla status HEAD` (or `semilla status <commit>`)"
                );
            }
            Command::Verify { r#final, json, .. } => return self.verify_command(r#final, json).map(Break),
            Command::Tag { commit, .. } => {
                let text = self.tag(commit.as_deref().unwrap_or("HEAD"))?;
                println!("{}", text.trim_end_matches('\n'));
            }
            Command::Load { commit } => {
                let text = self.load(&commit)?;
                println!("{text}");
                if app::result_fails(&text, false) {
                    return Ok(Break(ExitCode::from(1)));
                }
            }
            Command::Ui { port, no_analyzer, .. } => {
                let data = self.ui_data()?;
                self.serve_review("session", data, no_analyzer, port)?;
            }
            other => return Ok(Continue(other)),
        }
        Ok(Break(ExitCode::SUCCESS))
    }

    /// `semilla review`: the review data of the target, the report files, and the review UI.
    fn review_command(&mut self, options: ReviewOptions) -> Result<ExitCode> {
        let ReviewOptions {
            target,
            md,
            html,
            graph,
            no_analyzer,
            full,
            print,
            fold,
            wait,
            port,
        } = options;
        let target = target.unwrap_or_else(|| "session".into());
        let (key, set) = self.review_target(&target)?;
        let hash = background::changeset_hash(&set);
        // Design 37.21: the review data of this change set, if a step, the background
        // check, or a review stored it. Then the command checks nothing again.
        let mut data = match self.stored_ui_data(&key, &set) {
            Some(data) => data,
            // An empty change set has no background check. The trees give the review data
            // now.
            None if set.steps.is_empty() => self.ui_data_for(&set, (key != "session").then_some(key.as_str()))?,
            None => {
                // A result of an older state or of an other mode (design 28) is not the
                // result of this command: the check runs again.
                if matches!(
                    background::state(self, &key, &hash),
                    background::State::Missing | background::State::Stale
                ) {
                    background::enqueue(
                        self,
                        &background::Job {
                            key: key.clone(),
                            hash: hash.clone(),
                            changeset: (key == "session" || configs::override_list().is_some()).then(|| configs::listed(&set)),
                            mode: self.mode,
                        },
                    )?;
                }
                let state = background::wait(self, &key, &hash, std::time::Duration::from_secs(wait))?;
                if state != background::State::Ready {
                    println!("the background check of {key} is not ready ({state:?}); see `semilla status`");
                    return Ok(ExitCode::from(1));
                }
                // The background check of the session stores the review data.
                match self.stored_ui_data(&key, &set) {
                    Some(data) => data,
                    None => self.ui_data_for(&set, (key != "session").then_some(key.as_str()))?,
                }
            }
        };
        // [R152-3] The stored review of each statement with the folds of the command.
        data.report
            .steps
            .iter_mut()
            .filter_map(|step| step.tree.as_mut())
            .for_each(|form| form.show_fold(fold));
        // [R152-9] The review of each statement prints on the terminal with no file option; a
        // file holds it, and the terminal gives the summary lines and the path of the file.
        let files = md.is_some() || html.is_some() || graph.is_some();
        if print || !files {
            print!("{}", semilla_core::treeform::StepsReview { steps: &data.report.steps }.text());
        }
        // R76.1-1: in the review of a commit, each full-text command names the commit.
        let scoped = |text: String| {
            if key == "session" {
                text
            } else {
                semilla_core::budget::with_commit(&text, &key[..key.len().min(12)])
            }
        };
        if let Some(file) = &md {
            std::fs::write(file, scoped(semilla_ui::export::render_markdown(&data, full)))?;
            println!("wrote {}", file.display());
        }
        if let Some(file) = &html {
            std::fs::write(file, scoped(semilla_ui::export::render_html(&data)))?;
            println!("wrote {}", file.display());
        }
        if let Some(file) = &graph {
            let page = self
                .graph_page(&key, &data)?
                .context("the change set has no step with a tree intent file, so it has no graph page")?;
            std::fs::write(file, page.complete(&self.analyzer(no_analyzer))?.offline_html()?)?;
            println!("wrote {}", file.display());
        }
        // The build code line of the result (design 28), also on the terminal.
        if let Some(line) = crate::app::App::build_code_notice(&data.report) {
            println!("{line}");
        }
        // The checked configurations (batch 5s, B1), also on the terminal.
        for line in crate::app::config_lines(&data.report) {
            println!("{line}");
        }
        // Batch 5y, A3: the terminal shows the result line, and a result that is rejected
        // or not complete has the exit code 1. The report file is there in each case.
        let result = app::summary_line(&data.report);
        println!("{}", result.lines().next().unwrap_or_default());
        if files && !data.report.accepted {
            return Ok(ExitCode::from(1));
        }
        if !files {
            self.serve_review(&key, data, no_analyzer, port)?;
        }
        Ok(ExitCode::SUCCESS)
    }

    /// Serves the graph page and the report of a change set until Ctrl-C. When the graph page
    /// has an error, the report is the first page.
    fn serve_review(&self, target: &str, data: semilla_ui::UiData, no_analyzer: bool, port: u16) -> Result<()> {
        let graph = self
            .graph_page(target, &data)
            .and_then(|page| page.map(|page| page.feed(self.analyzer(no_analyzer))).transpose())
            .unwrap_or_else(|error| {
                eprintln!("the graph page is not available, so the server shows the report: {error:#}");
                None
            });
        let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
        println!("semilla review UI: http://{addr}");
        tokio::runtime::Runtime::new()?.block_on(semilla_ui::serve(data, self.review_file(), graph, addr))
    }

    /// `semilla verify` of the session.
    fn verify_command(&mut self, last: bool, json: bool) -> Result<ExitCode> {
        // Batch 5y, A1: the result is accepted only if the session agrees with git. The
        // first line says what the result covers.
        let (cover, result) = self.verify(last)?;
        std::fs::write(self.repo.state_dir().join("report.json"), serde_json::to_string_pretty(&result.report)?)?;
        if json {
            std::println!("{}", serde_json::to_string_pretty(&result.report)?);
        } else {
            // The build code line of the result comes first (design 28.4), then the checked
            // configurations (batch 5s, B1).
            println!("{cover}");
            for line in crate::app::App::build_code_notice(&result.report)
                .into_iter()
                .chain(crate::app::config_lines(&result.report))
            {
                println!("{line}");
            }
            println!("{}\n{}", result.text, result.tree.render());
        }
        Ok(if result.report.accepted { ExitCode::SUCCESS } else { ExitCode::from(1) })
    }
}
