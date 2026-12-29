//! The errors that a step makes.
//!
//! An error of the new tree is one of these:
//!
//! - It is **known**: the old tree has it too, at any line of any file.
//! - It is **not clear** when it can have a cause outside the step (see [`Doubt`]). The reader sees
//!   it, and it does not reject the step.
//! - The step **makes** it in each other case.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::Result;

use super::store::Stored;
use super::{Checker, Findings, Kind, Problem, Tree};

/// The two trees of a step.
pub struct Step<'s, W> {
    pub before: &'s Tree,
    pub after: &'s Tree,
    /// The paths that are different in the two trees.
    pub changed: &'s BTreeSet<String>,
    /// Makes the copy of a tree.
    pub write: W,
}

/// What a program says about a step.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Comparison {
    /// The name and the version of the program: `tsc 7.1.2`.
    pub program: String,
    /// The errors that the step makes, in the order of the program.
    pub made: Vec<String>,
    /// What the program did not check, and the errors that are not clear: one sentence for each cause.
    pub limits: Vec<String>,
}

/// Why an error of the new tree can have a cause outside the step.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Doubt {
    /// The program gave no answer for the old tree.
    NoBase,
    /// The old tree has an error that hides the other errors of this part.
    Hidden,
    /// The settings of the project have an error.
    Settings,
    /// The file imports something that the program does not know.
    Import,
    /// The program does not know the name in the old tree too, and the new tree uses it more often.
    Repeated,
    /// An error with the same rule is gone from this part. The step can have changed only its text,
    /// for example with a new name.
    Changed,
    /// The project does not use the program.
    Advice,
}

impl Doubt {
    fn cause(self) -> &'static str {
        match self {
            Doubt::NoBase => "the program gave no answer for the tree before the step",
            Doubt::Hidden => "a different error hides the errors of this part of the project before the step",
            Doubt::Settings => "the settings of the project have an error",
            Doubt::Import => "the program does not know each import of the file",
            Doubt::Repeated => "the tree has the same unknown name before the step",
            Doubt::Changed => "a similar error is gone with the step",
            Doubt::Advice => "the project has no settings of the program, and the code can run with it",
        }
    }
}

/// The problems of the old tree and of the new tree.
struct Pairs<'f> {
    /// The new problems that have an old problem with the same key.
    found: Vec<&'f Problem>,
    /// The other problems of each tree.
    new: Vec<&'f Problem>,
    old: Vec<&'f Problem>,
}

impl<'f> Pairs<'f> {
    fn of<K: Ord>(new: Vec<&'f Problem>, old: Vec<&'f Problem>, key: impl Fn(&'f Problem) -> K) -> Pairs<'f> {
        let mut known = old.into_iter().fold(BTreeMap::new(), |mut all: BTreeMap<K, Vec<&Problem>>, problem| {
            all.entry(key(problem)).or_default().push(problem);
            all
        });
        let is_known = |problem: &&'f Problem| known.get_mut(&key(problem)).and_then(Vec::pop).is_some();
        let (found, new) = new.into_iter().partition(is_known);
        Pairs {
            found,
            new,
            old: known.into_values().flatten().collect(),
        }
    }
}

/// Some texts of one kind, for a sentence.
struct Listed(Vec<String>);

impl Listed {
    /// The count of the texts that a sentence shows.
    const SHOWN: usize = 5;

    fn names<'n>(names: impl IntoIterator<Item = &'n str>) -> Listed {
        let names: BTreeSet<&str> = names.into_iter().collect();
        Listed(names.into_iter().map(|name| format!("`{name}`")).collect())
    }

    /// The first line of each problem. The next lines explain it.
    fn problems(problems: &[&Problem]) -> Listed {
        let first = |problem: &&Problem| problem.to_string().lines().next().unwrap_or_default().to_string();
        Listed(problems.iter().map(first).collect())
    }

    /// The sentence that `write` makes from the list, or `None` for an empty list.
    fn sentence(&self, separator: &str, write: impl Fn(&str) -> String) -> Option<String> {
        let shown = &self.0[..self.0.len().min(Listed::SHOWN)];
        let more = self.0.len() - shown.len();
        let end = if more == 0 {
            String::new()
        } else {
            format!("{separator}and {more} more")
        };
        (!shown.is_empty()).then(|| write(&format!("{}{end}", shown.join(separator))))
    }
}

/// Two answers of a program.
struct Answers<'f> {
    /// The answer for the tree before the step, when the program gave one.
    old: Option<&'f Findings>,
    new: &'f Findings,
    /// The files of the new tree that the step changes.
    changed: BTreeSet<&'f str>,
}

impl Answers<'_> {
    /// Why an error that only the new tree has can have a cause outside the step.
    fn doubt(&self, problem: &Problem) -> Option<Doubt> {
        let Some(old) = self.old else { return Some(Doubt::NoBase) };
        let mut others = self.new.problems.iter().filter(|other| other.file == problem.file);
        let mut before = old.problems.iter();
        match &problem.kind {
            _ if old.hidden.contains(&problem.part) => Some(Doubt::Hidden),
            Kind::Misread => Some(Doubt::Settings),
            Kind::Name | Kind::Undefined if before.any(|other| other.rule == problem.rule && other.text == problem.text) => Some(Doubt::Repeated),
            Kind::Error | Kind::Name | Kind::Advice if others.any(|other| matches!(other.kind, Kind::Unknown(_))) => Some(Doubt::Import),
            Kind::Advice => Some(Doubt::Advice),
            Kind::Certain | Kind::Error | Kind::Name | Kind::Undefined | Kind::Unknown(_) => None,
        }
    }

    /// The sentences about the parts of the project that the program did not check.
    fn gaps(&self) -> impl Iterator<Item = String> {
        let unknown = self.new.problems.iter().filter(|problem| self.changed.contains(problem.file.as_str()));
        let unknown = unknown.filter_map(|problem| match &problem.kind {
            Kind::Unknown(name) => Some(name.as_str()),
            _ => None,
        });
        let unread = self
            .changed
            .iter()
            .filter(|path| self.new.files.as_ref().is_some_and(|files| !files.contains(**path)));
        let sentences = [
            Listed::names(unknown).sentence(", ", |names| {
                format!("the program does not know these imports of the changed files, so it did not check the code that uses them: {names}")
            }),
            Listed::names(self.new.hidden.iter().map(String::as_str)).sentence(", ", |parts| {
                format!("an error hides other errors in these parts of the project: {parts}")
            }),
            Listed::names(unread.copied()).sentence(", ", |files| {
                format!("the program did not check these changed files, because no part of the project has them: {files}")
            }),
        ];
        self.new.gaps.iter().cloned().chain(sentences.into_iter().flatten())
    }

    fn compare(&self, program: String) -> Comparison {
        let nothing = Findings::default();
        let old = self.old.unwrap_or(&nothing).problems.iter().collect();
        let same_file = Pairs::of(self.new.problems.iter().collect(), old, |problem| {
            (&problem.file, &problem.rule, &problem.text)
        });
        let same_text = Pairs::of(same_file.new, same_file.old, |problem| (&problem.rule, &problem.text));
        let is_error = |problem: &&Problem| !matches!(problem.kind, Kind::Unknown(_));
        let known = same_file.found.into_iter().chain(same_text.found).filter(is_error).count();
        let known = (known > 0).then(|| match known {
            1 => "the tree has 1 error before the step too".to_string(),
            _ => format!("the tree has {known} errors before the step too"),
        });

        let new = same_text.new.into_iter().filter(is_error).collect();
        let changed = Pairs::of(new, same_text.old, |problem| (&problem.part, &problem.rule));
        let changed_text = changed.found.into_iter().map(|problem| (Some(Doubt::Changed), problem));
        let others = changed.new.into_iter().map(|problem| (self.doubt(problem), problem));
        let mut groups = changed_text
            .chain(others)
            .fold(BTreeMap::new(), |mut all: BTreeMap<Option<Doubt>, Vec<&Problem>>, (doubt, problem)| {
                all.entry(doubt).or_default().push(problem);
                all
            });
        let made = groups.remove(&None).unwrap_or_default();
        let doubts = groups.iter().filter_map(|(doubt, problems)| {
            let (cause, count) = (doubt.as_ref()?.cause(), problems.len());
            let these = if count == 1 {
                "1 error does".to_string()
            } else {
                format!("{count} errors do")
            };
            Listed::problems(problems).sentence("; ", |list| format!("{these} not reject the step, because {cause}: {list}"))
        });
        Comparison {
            program,
            made: made.iter().map(ToString::to_string).collect(),
            limits: self.gaps().chain(known).chain(doubts).collect(),
        }
    }
}

impl Comparison {
    /// Checks the two trees of a step. The old tree gets a check only when the new tree has an error.
    /// The result is `None` for a step that changes no file of the program.
    ///
    /// # Errors
    /// Returns the cause when the program gives no answer for the new tree.
    pub fn of<C: Checker>(step: &Step<'_, impl Fn(&Tree) -> Result<()>>) -> Result<Option<Comparison>> {
        let Step {
            before,
            after,
            changed,
            write,
        } = step;
        if !changed.iter().any(|path| C::is_source(path) || C::is_manifest(path)) {
            return Ok(None);
        }
        let answer = |tree: &Tree| {
            let checker = C::find(tree)?;
            anyhow::Ok((Stored::answer(&checker, tree, write)?, checker.version().to_string()))
        };
        let (new, version) = answer(after)?;
        let old = if new.problems.is_empty() {
            Some(Findings::default())
        } else {
            answer(before).ok().map(|(old, _)| old)
        };
        Stored::clean::<C>([before, after]);
        let sources = changed.iter().filter(|path| C::is_source(path) && after.files.contains(*path));
        let answers = Answers {
            old: old.as_ref(),
            new: &new,
            changed: sources.map(String::as_str).collect(),
        };
        Ok(Some(answers.compare(format!("{} {version}", C::NAME))))
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::super::{Findings, Kind, Problem};
    use super::{Answers, Comparison};

    /// An error of the part `p`: the file, the rule, and the text.
    fn error([file, rule, text]: [&str; 3]) -> Problem {
        Problem {
            part: "p".to_string(),
            file: file.to_string(),
            place: "1:1".to_string(),
            rule: rule.to_string(),
            text: text.to_string(),
            kind: Kind::Error,
        }
    }

    fn findings(errors: &[[&str; 3]]) -> Findings {
        Findings {
            problems: errors.iter().copied().map(error).collect(),
            ..Findings::default()
        }
    }

    fn compare(old: Option<&Findings>, new: &Findings) -> Comparison {
        let answers = Answers {
            old,
            new,
            changed: BTreeSet::from(["a.ts"]),
        };
        answers.compare("tsc 7.1.2".to_string())
    }

    fn wrong() -> [&'static str; 3] {
        ["a.ts", "TS1", "wrong"]
    }

    #[test]
    fn the_step_makes_an_error_that_the_old_tree_does_not_have() {
        let new = findings(&[wrong(), ["b.ts", "TS2", "bad\n  because"]]);
        let result = compare(Some(&findings(&[wrong()])), &new);
        assert_eq!(result.made, ["b.ts:1:1: TS2: bad\n  because"]);
        assert_eq!(result.limits, ["the tree has 1 error before the step too"]);
        assert_eq!(compare(Some(&Findings::default()), &Findings::default()).limits, [] as [&str; 0]);
    }

    #[test]
    fn an_error_that_moves_to_a_different_file_is_known() {
        let result = compare(Some(&findings(&[wrong()])), &findings(&[["b.ts", "TS1", "wrong"]]));
        assert_eq!((result.made.len(), result.limits.len()), (0, 1));
    }

    /// A name in the text can change with the step, and a missing declaration gives one more error at
    /// each use.
    #[test]
    fn an_error_that_is_not_clear_does_not_reject_the_step() {
        let limit = |old: Option<&Findings>, new: &Findings| {
            let result = compare(old, new);
            assert_eq!(result.made, [] as [&str; 0]);
            result.limits.last().unwrap().clone()
        };
        let old = findings(&[wrong()]);
        assert_eq!(
            limit(Some(&old), &findings(&[["a.ts", "TS1", "new name"]])),
            "1 error does not reject the step, because a similar error is gone with the step: a.ts:1:1: TS1: new name"
        );
        assert_eq!(compare(Some(&old), &findings(&[wrong(), wrong()])).made, ["a.ts:1:1: TS1: wrong"]);
        let mut names = findings(&[wrong(), wrong(), wrong()]);
        names.problems.iter_mut().for_each(|problem| problem.kind = Kind::Name);
        assert_eq!(
            limit(Some(&old), &names),
            "2 errors do not reject the step, because the tree has the same unknown name before the step: \
             a.ts:1:1: TS1: wrong; a.ts:1:1: TS1: wrong"
        );
        assert!(limit(None, &old).contains("no answer for the tree before the step"));
        let hidden = Findings {
            hidden: BTreeSet::from(["p".to_string()]),
            ..Findings::default()
        };
        assert!(limit(Some(&hidden), &old).contains("hides the errors of this part"));
    }

    #[test]
    fn an_unknown_import_makes_the_errors_of_its_file_not_clear() {
        let mut new = findings(&[["a.ts", "TS3", "no react"], wrong(), ["b.ts", "TS1", "other"]]);
        new.problems[0].kind = Kind::Unknown("react".to_string());
        let result = compare(Some(&Findings::default()), &new);
        assert_eq!(result.made, ["b.ts:1:1: TS1: other"]);
        assert_eq!(
            result.limits,
            [
                "the program does not know these imports of the changed files, so it did not check the code that uses them: `react`",
                "1 error does not reject the step, because the program does not know each import of the file: a.ts:1:1: TS1: wrong",
            ]
        );
    }

    #[test]
    fn a_long_list_has_a_count_and_a_file_of_no_project_has_a_sentence() {
        let mut new = findings(&["1", "2", "3", "4", "5", "6", "7"].map(|text| ["b.py", "r", text]));
        new.problems.iter_mut().for_each(|problem| problem.kind = Kind::Advice);
        new.files = Some(BTreeSet::from(["b.ts".to_string()]));
        let limits = compare(Some(&Findings::default()), &new).limits;
        assert_eq!(
            limits[0],
            "the program did not check these changed files, because no part of the project has them: `a.ts`"
        );
        assert!(limits[1].starts_with("7 errors do not reject the step, because the project has no settings"));
        assert!(limits[1].ends_with("b.py:1:1: r: 5; and 2 more"), "{}", limits[1]);
    }
}
