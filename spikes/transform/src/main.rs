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
//! - `inventory OLD_DIR NEW_DIR [FILE]` lists the units of the old tree (or of the result of
//!   FILE) and of the new tree that are not equal.

mod addsite;
mod carried;
mod check;
mod coarse;
mod docs;
mod edits;
mod elems;
mod eval;
mod extract;
mod files;
mod inlet;
mod intent;
mod into;
mod inventory;
mod lex;
mod neighbors;
mod nodes;
mod ops;
mod pairs;
mod pairtext;
mod pattern;
mod place;
mod relocate;
mod renames;
mod review;
mod scope;
mod source;
mod texts;
mod trace;
mod viewflags;
mod viewfold;
mod viewlines;
mod viewmove;
mod viewplan;
mod viewtable;
mod viewtext;
mod viewunit;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_attr;
#[cfg(test)]
mod tests_cover;
#[cfg(test)]
mod tests_docs;
#[cfg(test)]
mod tests_forms;
#[cfg(test)]
mod tests_map;
#[cfg(test)]
mod tests_more;
#[cfg(test)]
mod tests_mutants;
#[cfg(test)]
mod tests_order;
#[cfg(test)]
mod tests_pairs;
#[cfg(test)]
mod tests_part5b;
#[cfg(test)]
mod tests_part5c;
#[cfg(test)]
mod tests_part5d;
#[cfg(test)]
mod tests_part5e;
#[cfg(test)]
mod tests_part5f;
#[cfg(test)]
mod tests_part5g;
#[cfg(test)]
mod tests_part5h;
#[cfg(test)]
mod tests_part5i;
#[cfg(test)]
mod tests_part5j;
#[cfg(test)]
mod tests_part5k;
#[cfg(test)]
mod tests_part5l;
#[cfg(test)]
mod tests_part5m;
#[cfg(test)]
mod tests_part5n;
#[cfg(test)]
mod tests_part7;
#[cfg(test)]
mod tests_place;
#[cfg(test)]
mod tests_relations;
#[cfg(test)]
mod tests_review;
#[cfg(test)]
mod tests_review2;
#[cfg(test)]
mod tests_review3;

use std::path::PathBuf;
use std::process::ExitCode;

use crate::coarse::Checker;
use crate::files::{Files, Outcome};
use crate::intent::Parser;
use crate::inventory::Inventory;
use crate::review::Review;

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
            "usage: spike-transform check|result|pairs|review OLD_DIR NEW_DIR FILE | spike-transform inventory OLD_DIR NEW_DIR [FILE]".to_string();
        match args {
            [name, old, new, intent] if matches!(name.as_str(), "check" | "inventory" | "result" | "pairs" | "review") => {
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
        let checker = Checker {
            old: &old,
            new: &new,
            text: &text,
        };
        match self.name.as_str() {
            "check" => Ok(Command::check(&checker)),
            "pairs" | "review" => Ok(self.after_check(&checker)),
            "result" => {
                let outcome = Outcome::apply(&old, &new, &Parser::parse(&text));
                outcome
                    .files
                    .texts
                    .iter()
                    .filter(|(path, text)| old.texts.get(*path) != Some(*text))
                    .for_each(|(path, text)| print!("=== {path}\n{text}\n"));
                Ok(true)
            }
            _ => {
                let outcome = Outcome::apply(&old, &new, &Parser::parse(&text));
                let side = if self.intent.is_some() { "result" } else { "old" };
                let (text, count) = Inventory {
                    result: &outcome.files,
                    new: &new,
                    side,
                }
                .text();
                print!("{text}");
                Ok(count == 0)
            }
        }
    }

    /// The check, and the measure of a file whose result equals the new tree.
    fn check(checker: &Checker) -> bool {
        let report = checker.run();
        print!("{}", report.text);
        if let Some(pairs) = &report.pairs {
            print!("{}", pairs.measure().text());
        }
        report.accepted
    }

    /// `pairs` and `review`: only for an accepted file; else the check.
    fn after_check(&self, checker: &Checker) -> bool {
        let report = checker.run();
        let Some(pairs) = &report.pairs else {
            print!("{}", report.text);
            return false;
        };
        if !report.accepted {
            println!("note: the file has a coarse statement; `check` shows it");
        }
        if self.name == "pairs" {
            print!("{}{}", pairs.text(), pairs.measure().text());
        } else {
            print!(
                "{}",
                Review {
                    pairs,
                    entries: &report.entries,
                    text: checker.text,
                    old: checker.old,
                    new: checker.new,
                }
                .text()
            );
        }
        report.accepted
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
