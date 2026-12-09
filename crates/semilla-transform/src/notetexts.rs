//! Rule 7 of the quality notes: the texts of the steps.

use std::collections::BTreeMap;

use crate::notes::{Note, NoteRule, Notes};

/// The most statements of a step whose text is one sentence.
const ONE_SENTENCE: usize = 40;

impl Notes<'_> {
    fn step_note(line: usize, text: String) -> Note {
        Note {
            rule: NoteRule::StepText,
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
            Notes::step_note(line(earlier), text)
        });
        let by_step = self.step_stmts();
        let long = (by_step.iter())
            .filter(|(step, stmts)| stmts.len() > ONE_SENTENCE && Notes::sentences(&self.steps[**step]) <= 1)
            .map(|(step, stmts)| {
                let text = format!(
                    "the step has {} statements and a text of one sentence: split the step, or say each part of it",
                    stmts.len()
                );
                Notes::step_note(line(*step), text)
            });
        repeated.chain(long).collect()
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
