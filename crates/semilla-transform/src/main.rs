//! `spike-transform`: an intent file as a list of transformations of the old syntax tree.
//!
//! - `check OLD_DIR NEW_DIR FILE` applies the intent file to the old tree and compares the
//!   result with the new tree. The exit code is 0 only when each statement is true and the
//!   result equals the new tree.
//! - `result OLD_DIR NEW_DIR FILE` prints the text of each result file that differs from the
//!   old file.
//! - `pairs OLD_DIR NEW_DIR FILE` prints the pairs of the list elements of the two trees that
//!   an accepted file gives, and the measure of the mapping.
//! - `review [--flow] [--step N] [--full|--folded] OLD_DIR NEW_DIR FILE` prints each step of an accepted file with
//!   the code that each statement stands for. Each new line prints; removed code above a limit
//!   folds. `--full` prints each removed line too; `--folded` also folds new code above a limit.
//! - `nodes OLD_DIR NEW_DIR FILE` prints the image map of an accepted file: each old node with
//!   its image or the statements that remove it, each new node with its origin, and the line of
//!   its property.
//! - `lines OLD_DIR NEW_DIR FILE` prints the property of the review view of an accepted file:
//!   each changed line that the view does not print exactly one time, and as its last line
//!   `view lines: complete (N old, M new)` or `view lines: missing: …`.
//! - `origins OLD_DIR NEW_DIR FILE` prints the three origin properties of an accepted file
//!   (see "The origin of a token" in `README.md`); its last line starts with `origins: `.
//! - `origin OLD_DIR NEW_DIR FILE PATH:LINE:COLUMN` prints the origin of the token of the new
//!   tree at that place and the fate of the token of the old tree at that place (the column
//!   counts bytes from 1).
//! - `refine [--trials N] OLD_DIR NEW_DIR FILE [OUT]` writes proved finer forms, converted
//!   holes, better forms of quality notes, and moves that close similarity warnings. It writes
//!   to OUT (else to FILE). Each byte outside the rewritten statements stays. It ends
//!   with the result line of `check` on the written file. A file whose result is not the new
//!   tree, or that has a false statement, is not written. The run stops after N applies of the
//!   intent file in all its rounds (default 40; see "The bound of a refine run" in
//!   `README.md`): the written file is the same on each run, and a second run continues. The
//!   last line gives the applies, the written forms by kind, and the candidates not tried.
//!   `check` can prove finer forms for coarse answers; it does not try the converter or
//!   better forms of quality notes and similarity warnings.
//! - `notes OLD_DIR NEW_DIR FILE` prints the quality notes of an accepted file: what a reviewer
//!   of the file does not see (see "Part 39" in `README.md`). `check` prints them after the
//!   measure, with their count at the end of the result line.
//! - `holes OLD_DIR NEW_DIR FILE` prints each hole over a change of a file whose result equals
//!   the new tree (see "A hole is context" in `README.md`), then their count.
//! - `similar OLD_DIR NEW_DIR FILE` prints, for each whole thing that a statement of a file
//!   whose result equals the new tree adds or removes, its best candidate in the other tree in
//!   three classes and the group of its kind (see "The similarity by place" in `README.md`).
//! - `convert [--seconds N] OLD_DIR NEW_DIR FILE OUT` prints the answer of the converter for
//!   each statement with a hole over a change (see "The converter" in `README.md`), runs
//!   `refine` with OUT, and prints the size of the file before and after. The trials of the
//!   converter start for at most N seconds (default 600): at the bound, the proved forms are
//!   written and each other form is "not tried".
//! - `restate OLD_DIR NEW_DIR FILE OUT [KEYS]` prints one line for each pair of similar whole
//!   things above the limit of each class and writes the trial file `OUT/K.intent` with the
//!   restated form of pair K (see "The similarity by place" in `README.md`). With KEYS (a comma
//!   list of pairs), it also writes `OUT/loop.intent` with the forms of those pairs together.
//! - `inventory OLD_DIR NEW_DIR [FILE]` lists the units of the old tree (or of the result of
//!   FILE) and of the new tree that are not equal.
//! - `set LIST [--only ID] [--split open|validation] [--git-dir DIR] [--cache DIR] [--view yes|no] [--timeout SECONDS] [--out FILE] [--measure yes] [--deny-warnings]`
//!   runs each row of a list of real pull requests and prints a header line and one result line
//!   for each row (see `tests/dogfood/README.md`). The exit code is 0 only when each row passes.
//!   The repository `.` of a row is the git folder: `--git-dir`, else `SEMILLA_DOGFOOD_GIT_DIR`,
//!   else `.git`. `--cache` names a folder for the trees of the commits that stays after the run.
//! - `check-intents LIST|FILE.intent` checks the intent admission rules without fetching the registered trees.
//! - `compare BASE NEW [--list-changed]` compares two result files of `set`. The exit code is 0
//!   only when no row loses its accept, no row is lost, and no property gets worse.

use std::num::NonZeroUsize;
use std::path::PathBuf;
use std::process::ExitCode;

use semilla_transform::{
    Carrier, Files, Mapping, Measure, NoteRule, RefineRun, Restated, SetCompare, SetList, SetOptions, Similar, Split, Token, TokenFate, TokenOrigin,
    Verdict, ViewFold, Warnings,
};

/// The command line.
struct Command {
    name: String,
    old: PathBuf,
    new: PathBuf,
    intent: Option<PathBuf>,
    /// The place of the command `origin`: a path, a line, and a byte column, from 1.
    place: Option<(String, usize, usize)>,
    /// The output file of the command `refine`.
    out: Option<PathBuf>,
    review: semilla_transform::ReviewOptions,
    /// The rule whose notes make the command `notes` fail.
    deny: Option<NoteRule>,
    /// The pairs of the loop file of the command `restate`.
    keys: Option<String>,
    /// The bound in seconds of the trials of the converter in `refine` and `convert`.
    seconds: u64,
    /// The bound of one run of `refine`: a count of the applies of the intent file in all its
    /// rounds.
    trials: usize,
}

/// The command `set`: the list, the options of the run, and the result file.
struct SetCommand {
    list: PathBuf,
    options: SetOptions,
    out: Option<PathBuf>,
}

/// The two trees, to print a byte of a file as `PATH:LINE:COLUMN`.
struct Places<'a> {
    old: &'a Files,
    new: &'a Files,
}

impl Command {
    fn parse(args: &[String]) -> Result<Command, String> {
        let usage =
            "usage: spike-transform check [--deny-warnings] OLD_DIR NEW_DIR FILE | spike-transform check|result|pairs|review|nodes|lines|origins|notes|holes|similar OLD_DIR NEW_DIR FILE | spike-transform notes [--deny RULE] OLD_DIR NEW_DIR FILE | spike-transform review [--flow] [--step N] [--full|--folded] OLD_DIR NEW_DIR FILE | spike-transform refine [--trials N] OLD_DIR NEW_DIR FILE [OUT] | spike-transform convert [--seconds N] OLD_DIR NEW_DIR FILE OUT | spike-transform restate OLD_DIR NEW_DIR FILE OUT [KEYS] | spike-transform origin OLD_DIR NEW_DIR FILE PATH:LINE:COLUMN | spike-transform inventory OLD_DIR NEW_DIR [FILE] | spike-transform set LIST [--only ID] [--split open|validation] [--git-dir DIR] [--cache DIR] [--view yes|no] [--timeout SECONDS] [--out FILE] | spike-transform check-intents LIST|FILE.intent | spike-transform compare BASE NEW [--list-changed]"
                .to_string();
        match args {
            [name, old, new, intent]
                if matches!(
                    name.as_str(),
                    "check"
                        | "check-all-files"
                        | "inventory"
                        | "result"
                        | "pairs"
                        | "review"
                        | "nodes"
                        | "lines"
                        | "origins"
                        | "refine"
                        | "notes"
                        | "holes"
                        | "similar"
                ) =>
            {
                Ok(Command::new(name, (old, new), Some(intent)))
            }
            [name, old, new, intent, place] if name == "origin" => {
                let parse = || {
                    let mut parts = place.rsplitn(3, ':');
                    let column = parts.next()?.parse().ok()?;
                    let line = parts.next()?.parse().ok()?;
                    Some((parts.next()?.to_string(), line, column))
                };
                let place = parse().ok_or_else(|| format!("`{place}` is no place: write PATH:LINE:COLUMN"))?;
                Ok(Command {
                    place: Some(place),
                    ..Command::new(name, (old, new), Some(intent))
                })
            }
            [name, flag, old, new, intent] if name == "check" && flag == "--deny-warnings" => {
                Ok(Command::new("check-deny", (old, new), Some(intent)))
            }
            [name, flag, rule, old, new, intent] if name == "notes" && flag == "--deny" => Ok(Command {
                deny: Some(rule.parse()?),
                ..Command::new(name, (old, new), Some(intent))
            }),
            [name, options @ .., old, new, intent] if name == "review" => {
                let mut command = Command::new(name, (old, new), Some(intent));
                command.review_options(options)?;
                Ok(command)
            }
            [name, old, new, intent, out] if name == "refine" || name == "convert" || name == "restate" => Ok(Command {
                out: Some(PathBuf::from(out)),
                ..Command::new(name, (old, new), Some(intent))
            }),
            [name, flag, count, old, new, intent, rest @ ..] if name == "refine" && flag == "--trials" && rest.len() < 2 => Ok(Command {
                out: rest.first().map(PathBuf::from),
                trials: count.parse().map_err(|_| format!("`{count}` is no count of trials"))?,
                ..Command::new(name, (old, new), Some(intent))
            }),
            [name, flag, seconds, old, new, intent, out] if name == "convert" && flag == "--seconds" => Ok(Command {
                out: Some(PathBuf::from(out)),
                seconds: seconds.parse().map_err(|_| format!("`{seconds}` is no count of seconds"))?,
                ..Command::new(name, (old, new), Some(intent))
            }),
            [name, old, new, intent, out, keys] if name == "restate" => Ok(Command {
                out: Some(PathBuf::from(out)),
                keys: Some(keys.clone()),
                ..Command::new(name, (old, new), Some(intent))
            }),
            [name, old, new] if name == "inventory" => Ok(Command::new(name, (old, new), None)),
            _ => Err(usage),
        }
    }

    fn review_options(&mut self, options: &[String]) -> Result<(), String> {
        let mut args = options.iter();
        while let Some(flag) = args.next() {
            self.review_option(flag, &mut args)?;
        }
        Ok(())
    }

    fn review_option(&mut self, flag: &str, args: &mut std::slice::Iter<'_, String>) -> Result<(), String> {
        match flag {
            "--flow" if !self.review.flow => self.review.flow = true,
            "--step" if self.review.step.is_none() => {
                self.review.step = Some(
                    args.next()
                        .and_then(|value| value.parse().ok())
                        .ok_or("--step needs a positive intent step number")?,
                );
            }
            "--full" | "--folded" if self.review.fold == ViewFold::default() => {
                self.review.fold = if flag == "--full" { ViewFold::Carried } else { ViewFold::Large };
            }
            _ => return Err(format!("invalid or conflicting review option {flag}")),
        }
        Ok(())
    }

    fn new(name: &str, (old, new): (&String, &String), intent: Option<&String>) -> Command {
        Command {
            name: name.to_string(),
            old: PathBuf::from(old),
            new: PathBuf::from(new),
            intent: intent.map(PathBuf::from),
            place: None,
            out: None,
            review: semilla_transform::ReviewOptions::default(),
            deny: None,
            keys: None,
            seconds: semilla_transform::TRIAL_SECONDS,
            trials: semilla_transform::NOTE_TRIALS,
        }
    }

    fn run(&self) -> Result<bool, String> {
        let read = |path: &PathBuf| Files::load(path).map_err(|error| format!("{}: {error}", path.display()));
        let (old, new) = (read(&self.old)?, read(&self.new)?);
        let text = match &self.intent {
            Some(path) => std::fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))?,
            None => String::new(),
        };
        let mapping = Mapping {
            old: &old,
            new: &new,
            text: &text,
        };
        match self.name.as_str() {
            "check" => Ok(Command::check(&mapping.check())),
            "check-all-files" => Ok(Command::check(&mapping.check_all_files())),
            "check-deny" => Ok(Command::check(&mapping.check_denying())),
            "review" if self.review.flow || self.review.step.is_some() => {
                let verdict = mapping.check();
                if !verdict.accepted() {
                    print!("{}", verdict.report());
                    return Ok(false);
                }
                print!("{}", verdict.review_selected(self.review)?);
                Ok(true)
            }
            "pairs" | "review" => Ok(self.after_check(&mapping.check())),
            "nodes" => Ok(Command::nodes(&mapping.check())),
            "lines" => Ok(Command::lines(&mapping.check())),
            "origins" => Ok(Command::origins(&mapping.check())),
            "notes" => Ok(self.notes(&mapping.check())),
            "holes" => Ok(Command::holes(&mapping.check())),
            "similar" => Ok(Command::similar(&mapping.check())),
            "restate" => self.restate(&mapping.check(), &text),
            "origin" => Ok(self.origin(&mapping.check(), &Places { old: &old, new: &new })),
            "refine" => self.refine((&old, &new), text),
            "convert" => self.convert((&old, &new), text),
            "result" => {
                mapping.result().iter().for_each(|(path, text)| print!("=== {path}\n{text}\n"));
                Ok(true)
            }
            _ => {
                let side = if self.intent.is_some() { "result" } else { "old" };
                let inventory = mapping.inventory(side);
                print!("{}", inventory.text);
                Ok(inventory.count == 0)
            }
        }
    }

    /// `refine`: the run of [`RefineRun`]; it writes the file at its end, or says why not.
    /// The last line gives the applies of the run, the written forms by kind, and the
    /// candidates that the bound leaves with no trial.
    fn refine(&self, (old, new): (&Files, &Files), text: String) -> Result<bool, String> {
        let until = (self.name == "convert").then(|| std::time::Instant::now() + std::time::Duration::from_secs(self.seconds));
        let run = RefineRun {
            old,
            new,
            bound: self.trials,
            until,
        }
        .run(text);
        run.lines.iter().for_each(|line| println!("{}", line.trim_end()));
        if let Some(text) = &run.text {
            let out = self.out.as_ref().or(self.intent.as_ref()).ok_or("refine needs a file")?;
            std::fs::write(out, text).map_err(|error| format!("{}: {error}", out.display()))?;
            run.answers.iter().for_each(|answer| println!("{answer}"));
            println!("refine: {} rounds; written to {}", run.rounds, out.display());
            println!("{}", run.result);
        }
        println!("{}", run.last_line());
        Ok(run.text.is_some() && run.accepted)
    }

    /// `convert`: `refine` with OUT, with one line for each statement with a hole over a change
    /// in its first round (the rounds of `refine` that its form needs, or why the tool has no
    /// accepted form), then the size of the file before and after.
    fn convert(&self, (old, new): (&Files, &Files), text: String) -> Result<bool, String> {
        let before = Mapping { old, new, text: &text }.intent_size();
        let accepted = self.refine((old, new), text)?;
        let out = self.out.as_ref().ok_or("convert needs OUT")?;
        let after = std::fs::read_to_string(out).unwrap_or_default();
        let after = Mapping { old, new, text: &after }.intent_size();
        println!("convert: size before {before}; after {after}");
        Ok(accepted)
    }

    /// The check, and the measure of a file whose result equals the new tree.
    fn check(verdict: &Verdict) -> bool {
        print!("{}", verdict.report());
        if let Some(map) = verdict.map_count() {
            println!("{}", map.line());
        }
        if let Some(measure) = verdict.measure() {
            print!("{measure}");
        }
        print!("{}", verdict.notes_text());
        verdict.accepted()
    }

    /// `notes`: the quality notes of an accepted file, one for each line, then their count. True
    /// when no note has the denied rule.
    fn notes(&self, verdict: &Verdict) -> bool {
        if !verdict.accepted() {
            print!("{}", verdict.report());
            return false;
        }
        verdict.notes().iter().for_each(|note| println!("{note}"));
        println!("quality notes: {}", verdict.notes().len());
        verdict.notes().iter().all(|note| Some(note.rule) != self.deny)
    }

    /// `holes`: each hole over a change, then the count of the holes, of their statements, and
    /// of their tokens, for a file whose result equals the new tree.
    fn holes(verdict: &Verdict) -> bool {
        if !verdict.equal() {
            print!("{}", verdict.report());
            return false;
        }
        let holes = verdict.holes_over_change();
        for hole in &holes {
            let text: String = hole.text.chars().take(160).collect();
            println!(
                "statement {} {}: {} hole over a change at \"{}\" line {}: {} units, {} changed{}: `{text}`",
                hole.stmt,
                hole.kind,
                if hole.old { "old" } else { "new" },
                hole.at.0,
                hole.at.1,
                hole.tokens,
                hole.changed,
                if hole.comments { ", only comments differ" } else { "" }
            );
        }
        let stmts: std::collections::BTreeSet<usize> = holes.iter().map(|hole| hole.stmt).collect();
        println!(
            "holes over a change: {} in {} statements, {} units",
            holes.len(),
            stmts.len(),
            holes.iter().map(|hole| hole.tokens).sum::<usize>()
        );
        true
    }

    /// `similar`: one line for each whole thing with the share of its tokens in the best run of
    /// each class (`-` for an empty class) and the best candidates, then the count of the
    /// things.
    fn similar(verdict: &Verdict) -> bool {
        if !verdict.equal() {
            print!("{}", verdict.report());
            return false;
        }
        let all = verdict.similar();
        let others = [verdict.similar_by(Measure::All), verdict.similar_by(Measure::Content)];
        for (k, thing) in all.iter().enumerate() {
            let measures: Vec<String> = [others[0].get(k), others[1].get(k), Some(thing)]
                .iter()
                .zip(["m1", "m2", "m3"])
                .map(|(measured, name)| {
                    let apart = measured.and_then(Similar::apart);
                    let same = measured.and_then(|m| m.percent(0)).map_or("-".to_string(), |percent| percent.to_string());
                    let apart = apart.map_or_else(
                        || format!("{name} - {} tokens", measured.map_or(0, |m| m.tokens)),
                        |(_, percent, best)| {
                            let tokens = measured.map_or(0, |m| m.tokens);
                            format!("{name} {percent} {tokens} tokens: {} at \"{}\" line {}", best.label, best.at.0, best.at.1)
                        },
                    );
                    format!("{apart}; same place {same}")
                })
                .collect();
            let percent = |class: usize| thing.percent(class).map_or("-".to_string(), |percent| percent.to_string());
            let best = |class: usize| {
                thing.best[class].as_ref().map_or("-".to_string(), |best| {
                    format!("{} ({} tokens) at \"{}\" line {}", best.label, best.tokens, best.at.0, best.at.1)
                })
            };
            println!(
                "similar: statement {} {} {} {} {} tokens: {} {} {} refused {} | {} at \"{}\" line {} | (i-same) {} | (i-other) {} | (ii) {} || {}",
                thing.stmt,
                if thing.added { "added" } else { "removed" },
                thing.kind,
                thing.group,
                thing.tokens,
                percent(0),
                percent(1),
                percent(2),
                thing.refused_by().map(|refused| if refused { "y" } else { "n" }).concat(),
                thing.label,
                thing.at.0,
                thing.at.1,
                best(0),
                best(1),
                best(2),
                measures.join(" | ")
            );
        }
        println!("similar: {} whole things", all.len());
        true
    }

    /// `restate`: one line for each pair of similar whole things (`restate: K CLASS GROUP KIND
    /// TOKENS P % | OLD | NEW | written` or `not written: WHY`), the trial file of each written
    /// pair, and the loop file of KEYS.
    fn restate(&self, verdict: &Verdict, text: &str) -> Result<bool, String> {
        if !verdict.equal() {
            print!("{}", verdict.report());
            return Ok(false);
        }
        let out = self.out.clone().unwrap_or_default();
        std::fs::create_dir_all(&out).map_err(|error| format!("{}: {error}", out.display()))?;
        let write = |name: String, text: &str| std::fs::write(out.join(&name), text).map_err(|error| format!("{name}: {error}"));
        let all = verdict.restated();
        all.iter().enumerate().try_for_each(|(key, pair)| {
            let how = pair
                .edits
                .as_ref()
                .map_or_else(|why| format!("not written: {why}"), |_| "written".to_string());
            println!(
                "restate: {key} {} {} {} {} tokens {} % | {} | {} | {how}",
                semilla_transform::CLASSES[pair.class],
                pair.group,
                pair.kind,
                pair.tokens,
                pair.percent,
                pair.labels.0,
                pair.labels.1
            );
            pair.edits
                .as_ref()
                .map_or(Ok(()), |_| write(format!("{key}.intent"), &Restated::apply(text, &[pair]).0))
        })?;
        if let Some(keys) = &self.keys {
            let chosen: Vec<&Restated> = keys.split(',').filter_map(|key| all.get(key.parse::<usize>().ok()?)).collect();
            let (text, skipped) = Restated::apply(text, &chosen);
            write("loop.intent".to_string(), &text)?;
            println!("restate: loop of {} pairs, {skipped} left out (their edits overlap)", chosen.len());
        }
        println!("restate: {} pairs", all.len());
        Ok(true)
    }

    /// `nodes`: the image map and its property, for a file whose result equals the new tree.
    fn nodes(verdict: &Verdict) -> bool {
        let Some(map) = verdict.node_map() else {
            print!("{}", verdict.report());
            return false;
        };
        map.old.iter().for_each(|(node, fate)| println!("old {node:?} -> {fate:?}"));
        map.new.iter().for_each(|(node, origin)| println!("new {node:?} <- {origin:?}"));
        let property = map.one_to_one();
        println!(
            "image map: {} old nodes, {} new nodes; one to one: {}",
            map.old.len(),
            map.new.len(),
            property.as_ref().map_or_else(|error| format!("no: {error}"), |()| "yes".to_string())
        );
        property.is_ok()
    }

    /// `lines`: the property of the review view, for an accepted file.
    fn lines(verdict: &Verdict) -> bool {
        let Some(lines) = verdict.view_lines().filter(|_| verdict.accepted()) else {
            print!("{}", verdict.report());
            return false;
        };
        print!("{}", lines.text());
        if let Some(places) = verdict.view_places() {
            print!("{}", places.text());
            return lines.complete() && places.complete();
        }
        lines.complete()
    }

    /// `origins`: the three origin properties, for a file whose result equals the new tree.
    fn origins(verdict: &Verdict) -> bool {
        let Some(properties) = verdict.origin_properties() else {
            print!("{}", verdict.report());
            return false;
        };
        println!("{}", properties.line());
        properties.one_answer.is_ok() && properties.two_ways.is_ok() && properties.node_images.is_ok()
    }

    /// `origin`: the origin of the new token and the fate of the old token at one place.
    fn origin(&self, verdict: &Verdict, places: &Places) -> bool {
        if verdict.node_map().is_none() {
            print!("{}", verdict.report());
            return false;
        }
        let Some((path, line, column)) = &self.place else {
            return false;
        };
        let new = places
            .byte(false, path, (*line, *column))
            .and_then(|byte| verdict.token_origin(path, byte));
        let old = places.byte(true, path, (*line, *column)).and_then(|byte| verdict.token_fate(path, byte));
        match &new {
            Some((token, origin)) => println!("new {}: {}", places.token(false, token), places.origin(origin)),
            None => println!("new {path}:{line}:{column}: no token of the new tree"),
        }
        match &old {
            Some((token, fate)) => println!("old {}: {}", places.token(true, token), places.fate(fate)),
            None => println!("old {path}:{line}:{column}: no token of the old tree"),
        }
        new.is_some() || old.is_some()
    }

    /// `pairs` and `review`: for each file whose result equals the new file. When a file
    /// differs, the check, then the pairs or the view of the equal files, with the files that
    /// it leaves out.
    fn after_check(&self, verdict: &Verdict) -> bool {
        let shown = if self.name == "pairs" {
            verdict.pairs_text().zip(verdict.measure()).map(|(pairs, measure)| pairs + &measure)
        } else {
            verdict.review_with(self.review.fold)
        };
        let Some(shown) = shown else {
            print!("{}", verdict.report());
            let part = if self.name == "pairs" {
                verdict.part_pairs_text()
            } else {
                verdict.part_review_with(self.review.fold)
            };
            if let Some((text, left)) = part {
                let names: Vec<String> = left.iter().map(|path| format!("\"{path}\"")).collect();
                println!(
                    "the {} of the files whose result equals the new file; left out: {}",
                    self.name,
                    names.join(", ")
                );
                print!("{text}");
            }
            return false;
        };
        if !verdict.accepted() {
            println!("note: the file has a coarse statement; `check` shows it");
        }
        print!("{shown}");
        verdict.accepted()
    }
}

impl SetCommand {
    fn parse(args: &[String]) -> Result<SetCommand, String> {
        let usage = "usage: spike-transform set LIST [--only ID] [--split open|validation] [--git-dir DIR] [--cache DIR] [--view yes|no] [--timeout SECONDS] [--out FILE] [--measure yes] [--deny-warnings]";
        let [list, flags @ ..] = args else {
            return Err(usage.to_string());
        };
        let deny_warnings = flags.iter().any(|flag| flag == "--deny-warnings");
        let flags: Vec<String> = flags.iter().filter(|flag| *flag != "--deny-warnings").cloned().collect();
        let git_dir = std::env::var_os("SEMILLA_DOGFOOD_GIT_DIR").map_or_else(|| PathBuf::from(".git"), PathBuf::from);
        let start = SetCommand {
            list: PathBuf::from(list),
            options: SetOptions {
                git_dir,
                required: true,
                cache: None,
                only: None,
                split: None,
                view: true,
                timeout: SetOptions::DEFAULT_TIMEOUT,
                threads: NonZeroUsize::MIN,
                warnings: if deny_warnings { Warnings::Deny } else { Warnings::Allow },
                measure: false,
            },
            out: None,
        };
        flags
            .chunks(2)
            .try_fold(start, |command, flag| command.with(flag).ok_or_else(|| usage.to_string()))
    }

    /// The command with one flag and its value.
    fn with(self, flag: &[String]) -> Option<SetCommand> {
        let [name, value] = flag else {
            return None;
        };
        let mut command = self;
        match (name.as_str(), value.as_str()) {
            ("--only", id) => command.options.only = Some(id.to_string()),
            ("--split", "open") => command.options.split = Some(Split::Open),
            ("--split", "validation") => command.options.split = Some(Split::Validation),
            ("--git-dir", dir) => command.options.git_dir = PathBuf::from(dir),
            ("--cache", dir) => command.options.cache = Some(PathBuf::from(dir)),
            ("--view", "yes") => command.options.view = true,
            ("--view", "no") => command.options.view = false,
            ("--measure", "yes") => command.options.measure = true,
            ("--timeout", seconds) => command.options.timeout = seconds.parse().ok()?,
            ("--out", file) => command.out = Some(PathBuf::from(file)),
            _ => return None,
        }
        Some(command)
    }

    /// Runs the rows. The header line and each result line go to the standard output (and to
    /// the result file); the reason of a failure of an `open` row goes to the standard error. A
    /// panic of a row prints no panic message: its row gets the word `PANIC`.
    fn run(&self) -> Result<bool, String> {
        let list = SetList::read(&self.list)?;
        std::panic::set_hook(Box::new(|_| {}));
        let header = list.header();
        println!("{header}");
        let results = list.run(&self.options, |result| {
            println!("{}", result.line);
            if !result.reason.is_empty() {
                eprintln!("{}", result.reason);
            }
        });
        if let Some(out) = &self.out {
            let lines = std::iter::once(header.as_str()).chain(results.iter().map(|result| result.line.as_str()));
            let text: String = lines.flat_map(|line| [line, "\n"]).collect();
            std::fs::write(out, text).map_err(|error| format!("{}: {error}", out.display()))?;
        }
        Ok(results.iter().all(|result| result.passed))
    }

    fn check_intents(args: &[String]) -> Result<bool, String> {
        let [list] = args else {
            return Err("usage: spike-transform check-intents LIST|FILE.intent".to_string());
        };
        if list.ends_with(".intent") {
            SetList::check_intent(list.as_ref())?;
        } else {
            SetList::read(list.as_ref())?.check_file_explanations()?;
        }
        Ok(true)
    }

    /// `compare BASE NEW [--list-changed]`: the report of the two result files.
    fn compare(args: &[String]) -> Result<bool, String> {
        let (base, new, list_changed) = match args {
            [base, new] => (base, new, false),
            [base, new, flag] if flag == "--list-changed" => (base, new, true),
            _ => return Err("usage: spike-transform compare BASE NEW [--list-changed]".to_string()),
        };
        let read = |path: &String| std::fs::read_to_string(path).map_err(|error| format!("{path}: {error}"));
        let compared = SetCompare {
            base: &read(base)?,
            new: &read(new)?,
            list_changed,
        }
        .compare()?;
        print!("{}", compared.text);
        Ok(compared.same_or_better)
    }
}

impl Places<'_> {
    fn text(&self, old: bool, path: &str) -> Option<std::borrow::Cow<'_, str>> {
        let files = if old { self.old } else { self.new };
        files.text(path)
    }

    /// The byte of a line and a byte column (from 1) of a file of one side.
    fn byte(&self, old: bool, path: &str, (line, column): (usize, usize)) -> Option<usize> {
        let text = self.text(old, path)?;
        let start = text.split_inclusive('\n').take(line.checked_sub(1)?).map(str::len).sum::<usize>();
        start.checked_add(column.checked_sub(1)?).filter(|byte| *byte < text.len())
    }

    /// A token as `PATH:LINE:COLUMN` and its text.
    fn token(&self, old: bool, token: &Token) -> String {
        let text = self.text(old, &token.file).unwrap_or_default();
        let before = &text[..token.bytes.0];
        let line = before.matches('\n').count() + 1;
        let column = before.len() - before.rfind('\n').map_or(0, |at| at + 1) + 1;
        let shown: String = text[token.bytes.0..token.bytes.1].chars().take(60).collect();
        format!("{}:{line}:{column} `{}`", token.file, shown.replace('\n', "\\n"))
    }

    fn carrier(carrier: Carrier, file_move: Option<usize>) -> String {
        let how = match carrier {
            Carrier::Kept => "kept".to_string(),
            Carrier::Moved(stmt) => format!("moved by statement {stmt}"),
            Carrier::Copied(stmt) => format!("copied by statement {stmt}"),
        };
        file_move.map_or(how.clone(), |stmt| format!("{how}; its file gets a new path by statement {stmt}"))
    }

    fn origin(&self, origin: &TokenOrigin) -> String {
        match origin {
            TokenOrigin::Old { token, carrier, file_move } => {
                format!("from old {} ({})", self.token(true, token), Places::carrier(*carrier, *file_move))
            }
            TokenOrigin::Made(stmt) => format!("statement {stmt} writes it"),
            TokenOrigin::Free => "a trailing `,` that the result does not have".to_string(),
        }
    }

    fn fate(&self, fate: &TokenFate) -> String {
        match fate {
            TokenFate::New { token, carrier, file_move } => {
                format!("becomes new {} ({})", self.token(false, token), Places::carrier(*carrier, *file_move))
            }
            TokenFate::Removed(stmt) => format!("statement {stmt} removes it"),
            TokenFate::Free => "a trailing `,` of the old tree with no image and no statement".to_string(),
        }
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let outcome = match args.split_first() {
        Some((name, rest)) if name == "set" => SetCommand::parse(rest).and_then(|command| command.run()),
        Some((name, rest)) if name == "check-intents" => SetCommand::check_intents(rest),
        Some((name, rest)) if name == "compare" => SetCommand::compare(rest),
        _ => Command::parse(&args).and_then(|command| command.run()),
    };
    match outcome {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(error) => {
            eprintln!("{error}");
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
#[path = "tests_review_flags.rs"]
mod tests_review_flags;
