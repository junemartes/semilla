//! `spike-transform`: an intent file as a list of transformations of the old syntax tree.
//!
//! - `check OLD_DIR NEW_DIR FILE` applies the intent file to the old tree and compares the
//!   result with the new tree. The exit code is 0 only when each statement is true and the
//!   result equals the new tree.
//! - `result OLD_DIR NEW_DIR FILE` prints the text of each result file that differs from the
//!   old file.
//! - `pairs OLD_DIR NEW_DIR FILE` prints the pairs of the list elements of the two trees that
//!   an accepted file gives, and the measure of the mapping.
//! - `review OLD_DIR NEW_DIR FILE` prints each step of an accepted file with the code that
//!   each statement stands for.
//! - `nodes OLD_DIR NEW_DIR FILE` prints the image map of an accepted file: each old node with
//!   its image or the statements that remove it, each new node with its origin, and the line of
//!   its property.
//! - `lines OLD_DIR NEW_DIR FILE` prints the property of the review view of an accepted file:
//!   each changed line that the view does not print exactly one time, and as its last line
//!   `view lines: complete (N old, M new)` or `view lines: missing: …`.
//! - `inventory OLD_DIR NEW_DIR [FILE]` lists the units of the old tree (or of the result of
//!   FILE) and of the new tree that are not equal.

use std::path::PathBuf;
use std::process::ExitCode;

use semilla_transform::{Files, Mapping, Verdict};

/// The command line.
struct Command {
    name: String,
    old: PathBuf,
    new: PathBuf,
    intent: Option<PathBuf>,
}

impl Command {
    fn parse(args: &[String]) -> Result<Command, String> {
        let usage =
            "usage: spike-transform check|result|pairs|review|nodes|lines OLD_DIR NEW_DIR FILE | spike-transform inventory OLD_DIR NEW_DIR [FILE]"
                .to_string();
        match args {
            [name, old, new, intent]
                if matches!(
                    name.as_str(),
                    "check" | "check-all-files" | "inventory" | "result" | "pairs" | "review" | "nodes" | "lines"
                ) =>
            {
                Ok(Command::new(name, (old, new), Some(intent)))
            }
            [name, old, new] if name == "inventory" => Ok(Command::new(name, (old, new), None)),
            _ => Err(usage),
        }
    }

    fn new(name: &str, (old, new): (&String, &String), intent: Option<&String>) -> Command {
        Command {
            name: name.to_string(),
            old: PathBuf::from(old),
            new: PathBuf::from(new),
            intent: intent.map(PathBuf::from),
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
            "pairs" | "review" => Ok(self.after_check(&mapping.check())),
            "nodes" => Ok(Command::nodes(&mapping.check())),
            "lines" => Ok(Command::lines(&mapping.check())),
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

    /// The check, and the measure of a file whose result equals the new tree.
    fn check(verdict: &Verdict) -> bool {
        print!("{}", verdict.report());
        if let Some(measure) = verdict.measure() {
            print!("{measure}");
        }
        verdict.accepted()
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
        lines.complete()
    }

    /// `pairs` and `review`: for each file whose result equals the new file. When a file
    /// differs, the check, then the pairs or the view of the equal files, with the files that
    /// it leaves out.
    fn after_check(&self, verdict: &Verdict) -> bool {
        let shown = if self.name == "pairs" {
            verdict.pairs_text().zip(verdict.measure()).map(|(pairs, measure)| pairs + &measure)
        } else {
            verdict.review()
        };
        let Some(shown) = shown else {
            print!("{}", verdict.report());
            let part = if self.name == "pairs" {
                verdict.part_pairs_text()
            } else {
                verdict.part_review()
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

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match Command::parse(&args).and_then(|command| command.run()) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(error) => {
            eprintln!("{error}");
            ExitCode::from(2)
        }
    }
}
