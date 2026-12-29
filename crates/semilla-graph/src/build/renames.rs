//! What a name means that a statement writes in the place of a different one.
//!
//! The check of the intent file compares texts. So `rename total => sum` can change two items that
//! only have one name. The facts say which item each place means, before the step and after it. A note
//! under the statement gives the result.

use std::collections::{BTreeMap, HashMap};

use super::marks::Marks;
use super::review::{Change, CodeLine, Line, Review, Statement};
use super::row::{Range, Side};
use super::text::{SourceText, WordChar};
use super::trees::Trees;
use crate::facts::{Facts, Meaning};

/// The changed parts of the lines of one tree, by the text of the line. The check shows equal lines
/// one time.
type Shown<'a> = HashMap<&'a str, Vec<Range>>;

/// One name at its places in one tree.
struct Places<'a> {
    name: &'a str,
    /// The first place of each item, and the count of its places. The key has the file of a variable.
    items: BTreeMap<(Option<&'a str>, Meaning), (Spot<'a>, usize)>,
    /// The places with no known meaning.
    unknown: Vec<Spot<'a>>,
}

/// A line of a file.
type Spot<'a> = (&'a str, u32);

impl<'a> Review<'a> {
    /// Adds a note to each statement that writes one name in the place of a different one.
    pub(super) fn add_meanings(&mut self, facts: &Facts, trees: &Trees<'a>) {
        self.statements.iter_mut().for_each(|statement| {
            let sides = [Side::Old, Side::New].map(|side| Places::of(statement, side, facts, trees));
            if let [Some(old), Some(new)] = sides {
                statement.lines.extend(old.note(&new).map(|note| Line::Note(note.into())));
            }
        });
    }
}

impl CodeLine<'_> {
    /// The changed parts. They count from the first character that is not white space.
    fn changed(&self) -> Vec<Range> {
        match &self.marks {
            Marks::Full => vec![[0, self.text.trim().chars().count()]],
            Marks::Parts(parts) => parts.clone(),
        }
    }
}

impl<'a> Places<'a> {
    /// The count of the items and of the places that a note shows.
    const SHOWN: usize = 4;

    /// The places of the statement in one tree, or `None` when it changes more than one name there.
    fn of(statement: &Statement<'a>, side: Side, facts: &Facts, trees: &Trees<'a>) -> Option<Self> {
        let code = statement.lines.iter().filter_map(Line::code);
        let code = code.filter(|code| code.change != Change::Kept && code.side() == side);
        let shown: Shown<'a> = code.map(|code| (code.text, code.changed())).collect();
        let mut names = shown.iter().flat_map(|(text, parts)| parts.iter().map(|part| text.name_at(*part)));
        let name = names.next()??;
        if names.any(|other| other != Some(name)) {
            return None;
        }
        let empty = Places {
            name,
            items: BTreeMap::new(),
            unknown: Vec::new(),
        };
        let blocks = statement.sites.iter().filter(|(other, _)| *other == side).map(|(_, block)| block);
        let lines = blocks.flat_map(|block| block.lines().map(|line| (block.file, line)));
        let parts = lines.flat_map(|(file, line)| {
            let text = trees.line(side, file, line).unwrap_or_default();
            shown.get(text).into_iter().flatten().map(move |part| ((file, line), text, part[0]))
        });
        Some(parts.fold(empty, |places, (spot, text, first)| {
            let meaning = facts.meaning(side, spot, |byte| text.position(byte).checked_sub(text.indent()) == Some(first));
            places.add(spot, meaning)
        }))
    }

    fn add(mut self, spot: Spot<'a>, meaning: Option<Meaning>) -> Self {
        match meaning {
            None => self.unknown.push(spot),
            Some(meaning) => {
                let file = matches!(meaning, Meaning::Local(_)).then_some(spot.0);
                self.items.entry((file, meaning)).or_insert((spot, 0)).1 += 1;
            }
        }
        self
    }

    fn count(&self) -> usize {
        self.items.values().map(|(_, count)| count).sum::<usize>() + self.unknown.len()
    }

    /// The note for the old name and the new one. One place has nothing to compare, and with no known
    /// meaning there is nothing to say.
    fn note(&self, new: &Self) -> Option<String> {
        let is_known = !self.items.is_empty() || !new.items.is_empty();
        (self.count() > 1 && is_known).then(|| {
            let (from, to, count) = (self.name, new.name, self.count());
            format!(
                "`{from}` => `{to}`: {count} places. Before the step: {}. After it: {}.",
                self.text(),
                new.text()
            )
        })
    }

    /// What the places of one tree mean.
    fn text(&self) -> String {
        let mut items: Vec<&(Spot<'_>, usize)> = self.items.values().collect();
        items.sort();
        let shown = |((file, line), count): &&(Spot<'_>, usize)| match count {
            1 => format!("{file}:{line}"),
            count => format!("{file}:{line} and {} more", count - 1),
        };
        let list = Places::list(items.len(), items.iter().map(shown), "; ");
        let known = match items.len() {
            0 => None,
            1 => Some("one item".to_string()),
            count => Some(format!("{count} items with one name ({list})")),
        };
        let places = self.unknown.iter().map(|(file, line)| format!("{file}:{line}"));
        let list = Places::list(self.unknown.len(), places, ", ");
        let unknown = (!list.is_empty()).then(|| format!("no known meaning at {list}"));
        known.into_iter().chain(unknown).collect::<Vec<_>>().join(", and ")
    }

    /// The first texts of a list, and the count of the others.
    fn list(count: usize, texts: impl Iterator<Item = String>, separator: &str) -> String {
        let more = count.checked_sub(Places::SHOWN).filter(|more| *more > 0);
        let end = more.map(|more| format!("and {more} more"));
        texts.take(Places::SHOWN).chain(end).collect::<Vec<_>>().join(separator)
    }
}

/// The names in a line of code.
trait NamedText {
    /// The part of the line when it is one name.
    fn name_at(&self, part: Range) -> Option<&str>;
}

impl NamedText for str {
    fn name_at(&self, [first, last]: Range) -> Option<&str> {
        let text = self.trim_start();
        let byte = |at: usize| text.char_indices().map(|(byte, _)| byte).chain([text.len()]).nth(at);
        let name = text.get(byte(first)?..byte(last)?)?;
        let is_name = name.chars().all(WordChar::in_word) && name.starts_with(|ch: char| !ch.is_ascii_digit());
        is_name.then_some(name)
    }
}

impl Facts {
    /// The meaning of the name on a line whose first byte `is_first` accepts.
    fn meaning(&self, side: Side, (file, line): Spot<'_>, is_first: impl Fn(usize) -> bool) -> Option<Meaning> {
        let files = match side {
            Side::Old => &self.old_files,
            Side::New => &self.files,
        };
        let mut names = files.get(file)?.names.iter().filter(|name| name.line == line);
        names.find(|name| is_first(name.first as usize)).map(|name| name.meaning)
    }
}
