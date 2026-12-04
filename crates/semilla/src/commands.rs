//! The run of each command of the command line on an open repository. Each group of commands
//! is one method: it runs a command of its group, or gives the command to the next group.

use std::ops::ControlFlow::{self, Break, Continue};
use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::{Context, Result};
use semilla_core::{GroupKind, Subgroup};

use crate::app::{self, App};
use crate::{Command, IntentAction, PairAction, ReplayAction, StepAction, onestep, phase1_ok, plan, timing};

#[path = "commands_result.rs"]
mod result;

/// The exit code of a command of the group, or the command for the next group.
type Handled = Result<ControlFlow<ExitCode, Command>>;

impl App {
    /// Runs one command and gives its exit code. `semilla mcp` and `semilla intent doc` run
    /// before the app opens.
    pub(crate) fn run_command(&mut self, command: Command) -> Result<ExitCode> {
        let command = match self.replay_command(command)? {
            Break(code) => return Ok(code),
            Continue(command) => command,
        };
        let command = match self.step_command(command)? {
            Break(code) => return Ok(code),
            Continue(command) => command,
        };
        let command = match self.claim_command(command)? {
            Break(code) => return Ok(code),
            Continue(command) => command,
        };
        let command = match self.result_command(command)? {
            Break(code) => return Ok(code),
            Continue(command) => command,
        };
        self.tool_command(command)
    }

    /// The commands `pair` and `replay`.
    fn replay_command(&mut self, command: Command) -> Handled {
        match command {
            Command::Pair {
                action: PairAction::Refuse { old, new, reason },
            } => println!("{}", self.pair_refuse(&old, &new, Some(&reason))?),
            Command::Pair {
                action: PairAction::Unrefuse { old, new },
            } => println!("{}", self.pair_refuse(&old, &new, None)?),
            Command::Replay {
                action: ReplayAction::Begin { commit },
            } => println!("{}", self.replay_begin(commit.as_deref())?),
            Command::Replay {
                action: ReplayAction::Status,
            } => println!("{}", self.replay_status()?),
            Command::Replay {
                action: ReplayAction::Plan { out },
            } => {
                let text = serde_json::to_string_pretty(&self.replay_plan()?)?;
                let file = out.unwrap_or_else(|| self.repo.state_dir().join("plan.json"));
                if file.as_os_str() == "-" {
                    std::println!("{text}");
                } else {
                    std::fs::write(&file, text + "\n")?;
                    println!(
                        "wrote the draft plan to {}; check each step and claim, then run `semilla replay apply`",
                        file.display()
                    );
                }
            }
            Command::Replay {
                action: ReplayAction::Apply { plan, full, .. },
            } => {
                let plan = plan.unwrap_or_else(|| self.repo.state_dir().join("plan.json"));
                let text = std::fs::read_to_string(&plan).with_context(|| format!("read {}", plan.display()))?;
                let plan: plan::Plan = serde_json::from_str(&text).with_context(|| format!("{} is not a valid plan", plan.display()))?;
                let applied = self.replay_apply(&plan, full)?;
                print!("{}", applied.text);
                return Ok(Break(if applied.ok { ExitCode::SUCCESS } else { ExitCode::from(1) }));
            }
            Command::Replay {
                action: ReplayAction::Take { spec },
            } => {
                anyhow::ensure!(!spec.is_empty(), "name what to take: FILE, FILE:LINE, FILE:START-END, or an item path");
                for one in spec {
                    println!("{}", self.replay_take(&one)?);
                }
            }
            Command::Replay { action: ReplayAction::End } => println!("{}", self.replay_end()?),
            Command::Replay { action: ReplayAction::Abort } => println!("{}", self.replay_abort()?),
            other => return Ok(Continue(other)),
        }
        Ok(Break(ExitCode::SUCCESS))
    }

    /// The commands that make or change a step: `step`, `fact`, `remaining`, `undo`, and the
    /// old step commands.
    fn step_command(&mut self, command: Command) -> Handled {
        match command {
            Command::Step {
                intent,
                group,
                claims,
                same,
                change,
                intent_files,
                tag,
                reasons,
                tree,
                fast,
                early_map,
                ..
            } => {
                let intent = intent.context("give the intent: `semilla step \"<intent>\"`")?;
                let request = onestep::StepRequest {
                    intent,
                    group,
                    configurations: self.new_list.clone(),
                    removed: onestep::StepRequest::first_given(&[
                        ("--intent", !intent_files.is_empty()),
                        ("--same", !same.is_empty()),
                        ("--change", !change.is_empty()),
                        ("--claim", !claims.is_empty()),
                        ("--reason", !reasons.is_empty()),
                        ("--tag", !tag.is_empty()),
                        ("--tree", tree),
                        ("--early-map", early_map),
                        ("--fast", fast),
                    ]),
                };
                return self.step_with_clean(&request).map(Break);
            }
            Command::Fact {
                step,
                commit,
                reasons,
                same,
                change,
                tag,
                intent_files,
                again,
            } => {
                let intent_files = self.read_intent_files(&intent_files)?;
                let (text, stored) = match commit {
                    Some(_) if !intent_files.is_empty() || again => anyhow::bail!(
                        "`--intent` and `--again` add to a step of the session; a tagged commit gets its intent files from the step of the session"
                    ),
                    Some(commit) => self.add_to_commit(&commit, step, &same, &change, &tag, &reasons)?,
                    None => self.add_facts(
                        step,
                        &crate::onestep::FactOptions {
                            same: &same,
                            change: &change,
                            tags: &tag,
                            reasons: &reasons,
                            intent: &intent_files,
                        },
                        again,
                    )?,
                };
                print!("{text}");
                if !stored {
                    return Ok(Break(ExitCode::from(1)));
                }
            }
            Command::Remaining {
                step,
                intent_files,
                full,
                json,
            } => {
                let intent_files = self.read_intent_files(&intent_files)?;
                let (text, wrong) = self.remaining(step, &intent_files, full, json)?;
                print!("{text}");
                // [R107.6-1] A false statement of the file gives the exit code 1.
                if wrong {
                    return Ok(Break(ExitCode::from(1)));
                }
            }
            Command::Undo => println!("{}", self.undo()?),
            Command::OldStep {
                action: StepAction::Begin { intent },
            } => println!("{}", self.step_begin(&intent)?),
            Command::OldStep {
                action: StepAction::End { .. },
            } => println!("{}", self.step_end()?),
            Command::OldStep { action: StepAction::Reopen } => println!("{}", self.step_reopen()?),
            Command::OldStep {
                action: StepAction::Edit { intent },
            } => println!("{}", self.step_edit(intent.as_deref())?),
            Command::OldStep { action: StepAction::Drop } => println!("{}", self.step_drop()?),
            other => return Ok(Continue(other)),
        }
        Ok(Break(ExitCode::SUCCESS))
    }

    /// `semilla step`: the step, then the clean of the build code cache.
    fn step_with_clean(&mut self, request: &onestep::StepRequest) -> Result<ExitCode> {
        // [R96.9-1] The output first, then the store write of the result of the change set.
        use std::io::Write as _;
        let (text, stored) = self.step_once(request)?;
        print!("{text}");
        let _ = std::io::stdout().flush();
        self.finish_deferred()?;
        // Design 37.22: the build code cache keeps the entries of the stored steps and the
        // newest other entries. A failure of the clean is not a failure of the step.
        // The build check has its own folder (design 53).
        let started = std::time::Instant::now();
        let clean_span = semilla_core::tasks::span("the clean of the build code cache");
        let _ = self.clean_build_code(app::BUILD_CODE_KEEP);
        drop(clean_span);
        timing("clean the build code cache", started);
        if !stored {
            // A return runs `Drop` in the caller: it removes the temporary cache folder of
            // `--fresh`.
            return Ok(ExitCode::from(1));
        }
        Ok(ExitCode::SUCCESS)
    }

    /// The commands of the claims, the check of a step, and the groups.
    fn claim_command(&mut self, command: Command) -> Handled {
        match command {
            Command::Claim { op, at, args } => {
                let mut map = serde_json::Map::new();
                for arg in args {
                    let (key, value) = arg.split_once('=').with_context(|| format!("`{arg}` is not key=value"))?;
                    let value = serde_json::from_str(value).unwrap_or_else(|_| serde_json::Value::String(value.to_string()));
                    map.insert(key.to_string(), value);
                }
                println!("claim {} added", self.claim(&op, at.as_deref(), map)?);
            }
            Command::Reason { at, text } => println!("{}", self.reason(&at, &text)?),
            Command::Unclaim { id } => {
                self.unclaim(&id)?;
                println!("claim {id} removed");
            }
            Command::Anchor { position, before, up } => {
                let mut parts = position.rsplitn(3, ':').collect::<Vec<_>>();
                parts.reverse();
                let (file, line, column) = match parts.as_slice() {
                    [file, line, column] if line.parse::<usize>().is_ok() => (file.to_string(), line.parse()?, Some(column.parse()?)),
                    [file, line] | [_, file, line] => (file.to_string(), line.parse()?, None),
                    _ => anyhow::bail!("use FILE:LINE or FILE:LINE:COLUMN"),
                };
                println!("{}", self.anchor_up(&file, line, column, before, up)?);
            }
            Command::Check { step, full } => {
                let session = self.load_session()?;
                let last = (session.changeset.steps.len() + usize::from(session.open.is_some()))
                    .checked_sub(1)
                    .context("no step yet")?;
                self.no_bodies = self.no_bodies || !full;
                let result = self.check(Some(step.unwrap_or(last)), false)?;
                println!("{}\n{}", result.text, result.tree.render());
                // Phase 1 passes when nothing is wrong except the pending body proofs.
                let ok = if full { result.report.accepted } else { phase1_ok(&result.report) };
                return Ok(Break(if ok { ExitCode::SUCCESS } else { ExitCode::from(1) }));
            }
            Command::Group { id, kind, title, why, steps } => {
                let kind: GroupKind =
                    serde_json::from_value(serde_json::Value::String(kind.clone())).with_context(|| format!("`{kind}` is not a group kind"))?;
                self.group_set(&id, kind, &title, &why, steps)?;
                println!("group {id} saved");
            }
            Command::Subgroups { group, set } => return self.subgroups_command(&group, set).map(Break),
            other => return Ok(Continue(other)),
        }
        Ok(Break(ExitCode::SUCCESS))
    }

    /// `semilla subgroups`: sets the layout of a file, or shows the saved layout or the
    /// suggestion.
    fn subgroups_command(&mut self, group: &str, set: Option<PathBuf>) -> Result<ExitCode> {
        if let Some(file) = set {
            let layout: Vec<Subgroup> = serde_json::from_str(&std::fs::read_to_string(file)?)?;
            let errors = self.subgroups_set(group, layout)?;
            if errors.is_empty() {
                println!("ok");
            } else {
                println!("rejected:\n{}", errors.join("\n"));
                return Ok(ExitCode::from(1));
            }
        } else {
            let saved = self.subgroups_saved(group)?;
            if saved.is_empty() {
                std::println!(
                    "the engine suggestion (no saved layout):\n{}",
                    serde_json::to_string_pretty(&self.subgroups_suggest(group)?)?
                );
            } else {
                std::println!("the saved layout:\n{}", serde_json::to_string_pretty(&saved)?);
            }
        }
        Ok(ExitCode::SUCCESS)
    }

    /// The other commands: `suggest-claims`, `index`, `intent`, `expand`, `cache`, and `ops`.
    /// The groups before this one run each other command.
    fn tool_command(&mut self, command: Command) -> Result<ExitCode> {
        match command {
            Command::SuggestClaims => {
                println!("suggest-claims is retired: Semilla derives a fact for each change (design 24). Run `semilla step \"<intent>\"`.");
            }
            Command::Index => println!("{}", self.index()?),
            Command::Intent {
                action: IntentAction::Doc { tree },
            } => {
                print!("{}", crate::IntentAction::doc(tree));
            }
            Command::Intent {
                action: IntentAction::Explain { code },
            } => {
                print!("{}", app::intent_explain(&code)?);
            }
            Command::Intent {
                action: IntentAction::Check { files, step, json },
            } => {
                let (text, clean) = self.intent_check(&files, step, json)?;
                print!("{text}");
                if !clean {
                    return Ok(ExitCode::from(1));
                }
            }
            Command::Expand {
                place,
                step,
                commit,
                full,
                before,
                after,
                macros,
            } => {
                if macros {
                    print!("{}", self.expand_macros(step, commit.as_deref())?);
                    return Ok(ExitCode::SUCCESS);
                }
                let sides = if before {
                    semilla_verify::expand::Sides::Before
                } else if after {
                    semilla_verify::expand::Sides::After
                } else {
                    semilla_verify::expand::Sides::Both
                };
                print!("{}", self.expand(place.as_deref(), step, commit.as_deref(), full, sides)?);
            }
            Command::Cache { clean: false } => println!(
                "Run `semilla cache --clean`: it removes each entry of the build code cache that no stored step uses, and the folder of the build check."
            ),
            Command::Cache { clean: true } => self.cache_clean()?,
            Command::Ops { name: None } => {
                println!("The claims that stay (design 24): Semilla derives each other change as a fact.");
                for op in semilla_core::ops::OPS.iter().filter(|op| onestep::CLAIMS.contains(&op.name)) {
                    let args = if op.args.is_empty() {
                        String::new()
                    } else {
                        format!(" ({})", op.args.join(", "))
                    };
                    println!("{:<26} {:<10} {}{args}", op.name, format!("{:?}", op.level).to_lowercase(), op.summary);
                }
            }
            Command::Ops { name: Some(name) } => op_text(&name)?,
            // `semilla mcp` runs before the app opens, and the groups before this one run each
            // other command.
            _ => unreachable!(),
        }
        Ok(ExitCode::SUCCESS)
    }

    /// `semilla cache --clean`.
    fn cache_clean(&mut self) -> Result<()> {
        // A background check can build in an entry now. The clean waits for its end.
        let lock = std::fs::File::create(self.repo.cache_dir().join("worker.lock"))?;
        lock.lock()?;
        let (count, size) = self.clean_build_code(0)?;
        lock.unlock()?;
        let entries = if count == 1 { "entry" } else { "entries" };
        println!(
            "removed {count} {entries} of the build code cache that no stored step uses: {} freed",
            app::size_text(size)
        );
        // Design 53.2: the folder of the build check. The next build check is cold.
        // A cache with no such folder has no line.
        if let Some(size) = self.clean_build_check()? {
            println!(
                "removed the folder of the build check: {} freed (the next build check builds each dependency again)",
                app::size_text(size)
            );
        }
        // [R89.4-2] The entries of the database that no folder of the cache can use. The
        // output of the command does not change.
        // [R91.4-1] Also each stored result of a pair of trees that no stored step has.
        let live = self.store_live();
        let _ = crate::recstore::clean_database(&self.repo.cache_dir(), &live);
        Ok(())
    }
}

/// `semilla ops NAME`: the text of one operation.
fn op_text(name: &str) -> Result<()> {
    let op = semilla_core::ops::op(name).with_context(|| format!("unknown operation `{name}`"))?;
    println!("{}: {}", op.name, op.summary);
    println!(
        "  level: {}   kind: {}   category: {}   role: {}",
        format!("{:?}", op.level).to_lowercase(),
        format!("{:?}", op.kind).to_lowercase(),
        op.category.map_or("none", semilla_core::Category::name),
        serde_json::to_value(op.role).unwrap().as_str().unwrap()
    );
    println!(
        "  needs: {}",
        if op.args.is_empty() {
            "an anchor only".to_string()
        } else {
            format!("an anchor, and {}", op.args.join(", "))
        }
    );
    let optional: Vec<&str> = app::optional_args(op.name).into_iter().filter(|arg| !op.args.contains(arg)).collect();
    println!("  optional: {}", optional.join(", "));
    let example_args: Vec<String> = op.args.iter().map(|a| format!("{a}=…")).collect();
    // A claim that is gone has no example: the message names the option to use.
    match onestep::retired_claim(op.name) {
        Some(message) => println!("  {message}"),
        None => println!(
            "  example: semilla step \"<intent>\" --claim '{} <anchor> {}'",
            op.name,
            example_args.join(" ")
        ),
    }
    Ok(())
}
