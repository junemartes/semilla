//! Rules 7 and 9 of the quality notes: the texts of the steps, and a text for each part of a step.

use std::collections::BTreeMap;

use crate::intent::Op;
use crate::notes::{Note, NoteRule, Notes};

/// The most statements of a step whose text is one sentence.
const ONE_SENTENCE: usize = 40;

/// The most statements of a step whose text can say what each of them does.
const NO_SUBSTEP: usize = 3;

impl Notes<'_> {
    fn step_note(rule: NoteRule, line: usize, text: String) -> Note {
        Note {
            rule,
            statement: None,
            line,
            text,
            forms: Vec::new(),
            trial: Vec::new(),
        }
    }

    /// True when two texts are equal after one word goes from one of them or one word changes.
    fn near(a: &[&str], b: &[&str]) -> bool {
        let (short, long) = if a.len() <= b.len() { (a, b) } else { (b, a) };
        let start = short.iter().zip(long).take_while(|(x, y)| x == y).count();
        match long.len() - short.len() {
            0 => short[start..].iter().zip(&long[start..]).filter(|(x, y)| x != y).count() <= 1,
            1 => short[start..] == long[start + 1..],
            _ => false,
        }
    }

    /// Rule 7: (a) a step whose text equals the text of an earlier step after one word goes or
    /// changes; (b) a step with more than `ONE_SENTENCE` statements and a text of one sentence.
    pub(crate) fn step_texts(&self) -> Vec<Note> {
        let line = |step: usize| self.step_lines[step];
        let words = self
            .steps
            .iter()
            .map(|text| text.split_whitespace().map(|word| word.trim_matches(|c: char| !c.is_alphanumeric())));
        let words: Vec<Vec<&str>> = words.map(|words| words.filter(|word| !word.is_empty()).collect()).collect();
        let first = |step: usize| (0..step).find(|earlier| Notes::near(&words[*earlier], &words[step]));
        let repeats = (0..self.steps.len()).filter_map(|step| first(step).map(|earlier| (earlier, step)));
        let groups = repeats.fold(BTreeMap::new(), |mut groups: BTreeMap<usize, Vec<usize>>, (earlier, step)| {
            groups.entry(earlier).or_default().push(step);
            groups
        });
        let repeated = groups.into_iter().map(|(earlier, steps)| {
            let at: Vec<String> = steps.iter().map(|step| line(*step).to_string()).collect();
            let text = format!(
                "the steps at intent lines {} have the text of this step, or one word more, less, or other: say what each step does",
                at.join(", ")
            );
            Notes::step_note(NoteRule::StepText, line(earlier), text)
        });
        let by_step = self.step_stmts();
        let long = (by_step.iter())
            .filter(|(step, stmts)| stmts.len() > ONE_SENTENCE && Notes::sentences(&self.steps[**step]) <= 1)
            .map(|(step, stmts)| {
                let text = format!(
                    "the step has {} statements and a text of one sentence: split the step, or say each part of it",
                    stmts.len()
                );
                Notes::step_note(NoteRule::StepText, line(*step), text)
            });
        repeated.chain(long).collect()
    }

    /// The step of each statement that is in no other statement.
    fn own_steps(&self) -> impl Iterator<Item = usize> {
        let own = self.stmts.values().filter(|stated| stated.outer.is_none());
        own.filter_map(|stated| self.outer_steps.get(stated.step).map(|_| stated.step))
    }

    /// The count of each step in a list of steps.
    fn counted(steps: impl Iterator<Item = usize>) -> BTreeMap<usize, usize> {
        steps.fold(BTreeMap::new(), |mut counts, step| {
            *counts.entry(step).or_default() += 1;
            counts
        })
    }

    /// Rule 9 (b): a step whose only content is one substep, when the only content of that substep
    /// is one more substep. A step can say the effect and its one substep how the code does it; a
    /// third text around the same statements is no part of them.
    fn lone_chains(&self) -> impl Iterator<Item = Note> {
        let substeps = Notes::counted(self.outer_steps.iter().flatten().copied());
        let own = Notes::counted(self.own_steps());
        let lone = move |step: &usize| substeps.get(step) == Some(&1) && !own.contains_key(step);
        let inner = (0..self.steps.len()).filter(lone.clone());
        let outer = inner.filter_map(|step| self.outer_steps[step]).filter(lone);
        outer.map(|step| {
            let text = "the step, its one substep, and the one substep in it hold the same statements: write at most two texts for one part, the effect and how the code does it".to_string();
            Notes::step_note(NoteRule::PartText, self.step_lines[step], text)
        })
    }

    /// Rule 9: (a) a step with more than `NO_SUBSTEP` statements, when a statement of it is in no
    /// substep. A substep is one part, so it can hold each count of statements. An inner statement
    /// does not count. (b) See [`Notes::lone_chains`].
    pub(crate) fn part_texts(&self) -> Vec<Note> {
        let counts = self.own_steps().fold(BTreeMap::new(), |mut counts: BTreeMap<usize, [usize; 2]>, step| {
            let outermost = std::iter::successors(Some(step), |step| self.outer_steps[*step]).last().unwrap_or(step);
            let count = counts.entry(outermost).or_default();
            count[0] += 1;
            count[1] += usize::from(outermost == step);
            counts
        });
        let missing = counts.into_iter().filter(|(_, [all, alone])| *all > NO_SUBSTEP && *alone > 0);
        let notes = missing.map(|(step, [all, alone])| {
            let text = format!(
                "{alone} of the {all} statements of the step are in no substep: put `step \"…\" {{ … }}` around each part, and say exactly what the part does"
            );
            Notes::step_note(NoteRule::PartText, self.step_lines[step], text)
        });
        notes.chain(self.lone_chains()).collect()
    }

    /// One statement can stand for a whole file. Review its scope even in short steps.
    pub(crate) fn scope_notes(&self, (old, new): (&crate::Files, &crate::Files)) -> Vec<Note> {
        let mut notes = Vec::new();
        self.step_stmts().into_iter().for_each(|(step, ids)| {
            let text = &self.steps[step];
            let line = self.step_lines[step];
            let ops = || ids.iter().map(|id| &self.stmts[id].stmt.op);
            let size = ops()
                .filter_map(|op| match op {
                    Op::AddFile { path, body: None } => new.texts.get(path),
                    Op::RemoveFile(path) => old.texts.get(path),
                    _ => None,
                })
                .map(|body| body.lines().count())
                .sum::<usize>();
            if size >= 100 && Self::sentences(text) <= 1 {
                notes.push(Self::step_note(
                    NoteRule::StepText,
                    line,
                    format!("{size} lines in whole files. Explain the affected inputs, results, failure cases and any code moved from elsewhere"),
                ));
            }
            let lower = text.to_ascii_lowercase();
            if ops().all(Self::release_file)
                && !["announce", "changelog", "release", "news", "document", "record", "note ", "mention"]
                    .iter()
                    .any(|word| lower.contains(word))
            {
                notes.push(Self::step_note(
                    NoteRule::StepText,
                    line,
                    "only release notes change. Say what they announce and which step implements it, if any".into(),
                ));
            }
        });
        notes
    }

    fn release_file(op: &Op) -> bool {
        let (Op::AddFile { path, .. } | Op::RemoveFile(path) | Op::FileText { path, .. } | Op::ChangeFile(path)) = op else {
            return false;
        };
        let lower = path.to_ascii_lowercase();
        let name = lower.rsplit('/').next().unwrap_or_default();
        matches!(name.split('.').next(), Some("changelog" | "changes" | "news" | "releases"))
            || lower
                .split('/')
                .any(|dir| matches!(dir, "changelog.d" | "changelog" | "news.d" | "changes.d"))
    }

    fn step_stmts(&self) -> BTreeMap<usize, Vec<usize>> {
        let stmts = self.stmts.iter().filter(|(_, stated)| stated.step < self.steps.len());
        stmts.fold(BTreeMap::new(), |mut steps: BTreeMap<usize, Vec<usize>>, (id, stated)| {
            steps.entry(stated.step).or_default().push(*id);
            steps
        })
    }

    /// The count of the sentences of a text: an end mark (`.`, `;`, `?`, `!`) with a space after
    /// it ends a sentence, and the end of the text ends the last one.
    pub(crate) fn sentences(text: &str) -> usize {
        let text = text.trim();
        let inner = text
            .char_indices()
            .filter(|(at, c)| matches!(c, '.' | ';' | '?' | '!') && text[at + c.len_utf8()..].starts_with(char::is_whitespace));
        inner.count() + usize::from(!text.is_empty())
    }
}
