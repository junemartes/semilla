//! The type check of a step, for the languages that cargo does not build.
//!
//! Each command that records a step runs the compiler or the type checker of each language that has a
//! changed file (see [`semilla_tools::check`]). A step that makes an error is not stored. A program
//! that is missing is no cause for a reject: the step is stored with a marked line. So a repository
//! needs a program only for the check of its own language.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs::File;
use std::time::Instant;

use anyhow::{Context, Result};
use semilla_core::{TypeCheck, TypeResult};
use semilla_syntax::load::FileEntry;
use semilla_tools::check::{Checker, Comparison, GoList, Step, Tree, Tsc, Ty};

use crate::app::App;

/// The results of the type checks of a step.
#[derive(Default)]
pub(crate) struct TypeChecks {
    pub(crate) records: Vec<TypeCheck>,
    /// The lines of the step output.
    pub(crate) text: String,
    /// True when the step makes an error.
    pub(crate) fails: bool,
}

/// The two trees of a step.
struct Trees<'a> {
    app: &'a App,
    before: Tree,
    after: Tree,
    /// The paths that are different in the two trees.
    changed: BTreeSet<String>,
}

impl App {
    /// The type checks of a step, one after the other: they use one copy of a tree.
    pub(crate) fn type_checks(&self, before: &str, after: &str) -> Result<TypeChecks> {
        let (old, new) = (self.repo.tree_entries(before)?, self.repo.tree_entries(after)?);
        let paths = old.keys().chain(new.keys());
        let changed = paths.filter(|path| old.get(*path) != new.get(*path)).cloned().collect();
        let folder = self.check_folder().join("types");
        let tree = |hash: &str, files: BTreeMap<String, FileEntry>| Tree {
            hash: hash.to_string(),
            copy: folder.join("tree"),
            files: files.into_keys().collect(),
            author: self.repo.root.clone(),
            work: folder.join("work"),
        };
        let trees = Trees {
            app: self,
            before: tree(before, old),
            after: tree(after, new),
            changed,
        };
        Ok(TypeChecks::default().add::<Tsc>(&trees).add::<Ty>(&trees).add::<GoList>(&trees))
    }
}

impl Trees<'_> {
    /// Locks the folder of the checks. One copy of a tree serves one check at a time, also across
    /// processes.
    fn lock(&self) -> Result<File> {
        let folder = self.app.check_folder();
        let file = std::fs::create_dir_all(&folder).and_then(|()| File::create(folder.join("lock")));
        let lock = file.with_context(|| format!("cannot write the folder {}", folder.display()))?;
        lock.lock()?;
        Ok(lock)
    }

    fn compare<C: Checker>(&self) -> Result<Option<Comparison>> {
        let _lock = self.lock()?;
        let _span = semilla_core::tasks::span("the type check");
        Comparison::of::<C>(&Step {
            before: &self.before,
            after: &self.after,
            changed: &self.changed,
            write: |tree: &Tree| {
                let written = self.app.repo.checkout_build(&tree.copy, &tree.hash);
                written.with_context(|| format!("cannot write the tree to the folder {}", tree.copy.display()))
            },
        })
    }
}

impl TypeChecks {
    /// The count of the errors that a message shows.
    const SHOWN: usize = 5;

    /// Adds the result of one program. The program has none for a step that changes none of its files.
    fn add<C: Checker>(mut self, trees: &Trees<'_>) -> TypeChecks {
        let started = Instant::now();
        let found = trees.compare::<C>();
        let time = format!("{:.1} s", started.elapsed().as_secs_f64());
        match found {
            Ok(None) => return self,
            Ok(Some(found)) => self.put(found, &time),
            Err(error) => self.record(
                TypeCheck {
                    program: C::NAME.to_string(),
                    result: TypeResult::NotRun,
                    limits: vec![semilla_core::text::inline(format!("{error:#}").trim_end())],
                },
                "",
            ),
        }
        self
    }

    fn put(&mut self, found: Comparison, time: &str) {
        let Comparison { program, made, limits } = found;
        // The limits have texts of the tree.
        let limits: Vec<String> = limits.iter().map(|limit| semilla_core::text::inline(limit)).collect();
        if made.is_empty() {
            let result = if limits.is_empty() { TypeResult::Passes } else { TypeResult::NoNewError };
            self.record(TypeCheck { program, result, limits }, &format!(" ({time})"));
        } else {
            self.fail(&program, &made, time);
            self.limit(&limits);
        }
        if let Some(missing) = semilla_normal::sandbox::missing() {
            self.limit(&[format!("the program ran with fewer limits: {}", missing.state())]);
        }
    }

    fn record(&mut self, check: TypeCheck, time: &str) {
        let _ = writeln!(self.text, "type check with {}: {}{time}", check.program, check.result.text());
        self.limit(&check.limits);
        self.records.push(check);
    }

    fn limit(&mut self, limits: &[String]) {
        let lines = limits.iter().map(|limit| format!("  ! type check: {limit}\n"));
        self.text.extend(lines);
    }

    /// The text of a check that fails: the result line, and then the first errors.
    fn fail(&mut self, program: &str, made: &[String], time: &str) {
        self.fails = true;
        let count = if made.len() == 1 {
            "1 error".to_string()
        } else {
            format!("{} errors", made.len())
        };
        let _ = writeln!(self.text, "  ✗ type check with {program}: fails ({time}): the step makes {count}\n");
        let shown = made.iter().take(TypeChecks::SHOWN);
        let blocks = shown.map(|error| format!("    {}\n", semilla_core::text::block_indent(error, "    ")));
        self.text.extend(blocks);
        if made.len() > TypeChecks::SHOWN {
            let _ = writeln!(self.text, "    ({} more errors)", made.len() - TypeChecks::SHOWN);
        }
        self.text.push('\n');
    }
}
