//! The two texts of a file against the lines that the page shows as changed.
//!
//! Take the shown characters out of each text. Then the rest of the old text of each card is
//! equal to the rest of its new text, or the page hides a change. In Rust, the white space, the
//! line breaks, and a comma before a closing bracket at the start of the next line are layout.
//! In a different file each character counts. A blank line is always layout.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use super::block::Language;
use super::linediff::{DiffLine, LineDiff};
use super::marks::Marks;
use super::places::{Places, Spot};
use super::row::{Range, Side};
use super::trees::{FilePair, Trees};
use super::words::Words;

/// The lines that the page shows as removed or as new, with their changed part.
#[derive(Default)]
pub(super) struct ShownLines<'a>(HashMap<(Side, &'a str), HashMap<u32, Marks>>);

/// A line with a change that the page does not show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Hidden<'a> {
    pub(super) spot: Spot<'a>,
    pub(super) side: Side,
    pub(super) line: u32,
    pub(super) marks: Marks,
}

/// The common lines of the old text and the new text of one card.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct CommonLines {
    /// The lines with no change: the old line and the new line of each one. The two numbers of
    /// a pair are not less than the numbers of the pair before it.
    pub(super) kept: BTreeSet<[u32; 2]>,
    /// The first new line with a word of a changed old line.
    partners: BTreeMap<u32, u32>,
}

/// The comparison of one file.
#[derive(Default)]
pub(super) struct Compared<'a> {
    pub(super) cards: Vec<(Spot<'a>, CommonLines)>,
    /// The old lines and then the new lines, in the order of the file.
    pub(super) hidden: Vec<Hidden<'a>>,
}

/// What stays of a line without the characters that the page shows.
struct Rest<'a> {
    spot: Spot<'a>,
    side: Side,
    line: u32,
    /// The line from its first character that is not white space. A shown character is a space.
    text: String,
    /// The text that must be equal in the two trees.
    key: String,
    /// The page shows a part of the line as changed.
    is_shown: bool,
    /// The place of a comma that is layout.
    comma: Option<usize>,
}

impl<'a> ShownLines<'a> {
    pub(super) fn add(&mut self, side: Side, file: &'a str, line: u32, marks: &Marks) {
        let lines = self.0.entry((side, file)).or_default();
        lines.entry(line).and_modify(|known| known.add(marks)).or_insert_with(|| marks.clone());
    }

    fn marks(&self, side: Side, file: &'a str, line: u32) -> Option<&Marks> {
        self.0.get(&(side, file))?.get(&line)
    }
}

impl<'a> Rest<'a> {
    /// The rest of each line of a file. A line with no rest is not in the list.
    fn of_file(places: &Places<'a, '_>, side: Side, file: &'a str, shown: &ShownLines<'a>) -> Vec<Self> {
        let lines = places.trees.split(side, file);
        let language = Language::of(file);
        let rests = (1..).zip(lines).enumerate().filter_map(|(at, (line, text))| {
            let marks = shown.marks(side, file, line);
            let is_whole = marks.is_some_and(|marks| *marks == Marks::Full || language == Language::Other);
            if is_whole || text.trim().is_empty() {
                return None;
            }
            let rest = Self::without(text.trim(), marks.map_or(&[], Marks::parts));
            let key: String = match language {
                Language::Rust => rest.split_whitespace().collect(),
                Language::Other => (*text).to_string(),
            };
            (!key.is_empty()).then(|| Rest {
                spot: places.of_text(side, file, line, text),
                side,
                line,
                key,
                is_shown: marks.is_some(),
                comma: Self::layout_comma(text.trim(), &lines[at + 1..]),
                text: rest,
            })
        });
        rests.collect()
    }

    fn line(&self) -> DiffLine<'_> {
        DiffLine {
            key: &self.key,
            text: &self.text,
        }
    }

    /// The text with a space in place of each marked character.
    fn without(text: &str, marks: &[Range]) -> String {
        let is_marked = |at: usize| marks.iter().any(|[first, last]| (*first..*last).contains(&at));
        text.chars().enumerate().map(|(at, ch)| if is_marked(at) { ' ' } else { ch }).collect()
    }

    fn layout_comma(text: &str, below: &[&str]) -> Option<usize> {
        let next = below.iter().map(|line| line.trim_start()).find(|line| !line.is_empty())?;
        (text.ends_with(',') && next.starts_with([')', ']', '}', '>'])).then(|| text.chars().count() - 1)
    }

    /// The hidden part of a line, from its words with no partner.
    fn hidden(&self, alone: &[Range]) -> Option<Hidden<'a>> {
        let is_change = alone.iter().any(|range| Some(range[0]) != self.comma);
        let is_whole = alone.len() == Words::of_line(&self.text).len();
        (is_change && !self.is_shown).then(|| Hidden {
            spot: self.spot,
            side: self.side,
            line: self.line,
            marks: if is_whole { Marks::Full } else { Marks::Parts(alone.to_vec()) },
        })
    }
}

impl<'a> Compared<'a> {
    pub(super) fn of(places: &Places<'a, '_>, pair: FilePair<'a>, shown: &ShownLines<'a>) -> Self {
        let has_words = Language::of(pair.new) == Language::Rust;
        let mut cards: Vec<(Spot<'a>, [Vec<Rest<'a>>; 2])> = Vec::new();
        let mut numbers: HashMap<Spot<'a>, usize> = HashMap::new();
        let rests = [Side::Old, Side::New].map(|side| Rest::of_file(places, side, pair.of(side), shown));
        for rest in rests.into_iter().flatten() {
            let number = *numbers.entry(rest.spot).or_insert(cards.len());
            if number == cards.len() {
                cards.push((rest.spot, [Vec::new(), Vec::new()]));
            }
            cards[number].1[rest.side as usize].push(rest);
        }
        let mut compared = Compared::default();
        for (spot, rests) in cards {
            let (common, hidden) = CommonLines::of(&rests, has_words);
            compared.cards.push((spot, common));
            compared.hidden.extend(hidden);
        }
        compared.hidden.sort_by_key(|hidden| (hidden.side as usize, hidden.line));
        compared
    }

    /// The note on a card with a different place in its file.
    pub(super) fn place_note(old: u32) -> String {
        format!("a different place in the file: before, this was at line {old}")
    }

    /// The cards whose lines have a different order in the two texts, with the old line and the
    /// new line of each one. The cards with the most lines keep their order.
    pub(super) fn misplaced(&self) -> Vec<(Spot<'a>, [u32; 2])> {
        let lines = self
            .cards
            .iter()
            .flat_map(|(spot, common)| common.kept.iter().map(move |pair| (*pair, *spot)));
        let mut lines: Vec<([u32; 2], Spot<'a>)> = lines.collect();
        lines.sort_unstable_by_key(|(pair, _)| *pair);
        if lines.is_sorted_by_key(|([_, new], _)| *new) {
            return Vec::new();
        }
        let runs: Vec<&[([u32; 2], Spot<'a>)]> = lines.chunk_by(|a, b| a.1 == b.1).collect();
        let in_order = Self::longest_order(&runs);
        let mut misplaced: Vec<(Spot<'a>, [u32; 2])> = Vec::new();
        for (run, _) in runs.iter().zip(in_order).filter(|(_, is_in_order)| !is_in_order) {
            let (pair, spot) = run[run.len() - 1];
            if misplaced.iter().all(|(known, _)| *known != spot) {
                misplaced.push((spot, pair));
            }
        }
        misplaced
    }

    /// True for each run in the longest list of runs that has one order in the two texts.
    fn longest_order(runs: &[&[([u32; 2], Spot<'a>)]]) -> Vec<bool> {
        let new = |run: &[([u32; 2], Spot<'a>)]| run[0].0[1];
        let mut sizes: Vec<usize> = Vec::with_capacity(runs.len());
        let mut before: Vec<Option<usize>> = Vec::with_capacity(runs.len());
        for (at, run) in runs.iter().enumerate() {
            let best = (0..at).filter(|&other| new(runs[other]) <= new(run)).max_by_key(|&other| sizes[other]);
            sizes.push(run.len() + best.map_or(0, |best| sizes[best]));
            before.push(best);
        }
        let last = (0..runs.len()).max_by_key(|&at| sizes[at]);
        let mut in_order = vec![false; runs.len()];
        for at in std::iter::successors(last, |&at| before[at]) {
            in_order[at] = true;
        }
        in_order
    }
}

impl CommonLines {
    /// The common lines of a card, and its hidden lines.
    fn of<'a>(rests: &[Vec<Rest<'a>>; 2], has_words: bool) -> (Self, Vec<Hidden<'a>>) {
        let lines = rests.each_ref().map(|rests| rests.iter().map(Rest::line).collect::<Vec<_>>());
        let LineDiff { pairs, alone } = LineDiff::of(&lines[0], &lines[1], has_words);
        let hidden = rests.iter().zip(&alone).flat_map(|(rests, alone)| rests.iter().zip(alone));
        let hidden: Vec<Hidden<'a>> = hidden.filter_map(|(rest, alone)| rest.hidden(alone)).collect();
        let changed: HashSet<(Side, u32)> = hidden.iter().map(|hidden| (hidden.side, hidden.line)).collect();
        let mut common = CommonLines::default();
        let pairs = pairs.into_keys().map(|[old, new]| (&rests[0][old], &rests[1][new]));
        pairs
            .filter(|(old, new)| ![old, new].iter().any(|rest| changed.contains(&(rest.side, rest.line))))
            .for_each(|(old, new)| common.pair(old, new));
        (common, hidden)
    }

    /// Adds two lines with a common part.
    fn pair(&mut self, old: &Rest<'_>, new: &Rest<'_>) {
        if old.is_shown {
            self.partners.entry(old.line).or_insert(new.line);
        } else if !new.is_shown {
            self.kept.insert([old.line, new.line]);
        }
    }
}

/// The common lines of each card with a change.
pub(super) struct KeptLines<'a, 'r> {
    pub(super) trees: &'r Trees<'a>,
    pub(super) cards: HashMap<Spot<'a>, CommonLines>,
}

/// The lines of the new tree between the neighbors of an old line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Gap {
    pub(super) first: u32,
    /// The next line with no change, or the changed line with a part of the old line.
    pub(super) end: u32,
    /// The line below the old line, when the statements give no line of the gap.
    pub(super) best: u32,
}

impl<'a> KeptLines<'a, '_> {
    /// The place of a line that only the old text has.
    pub(super) fn gap(&self, spot: Spot<'a>, line: u32) -> Gap {
        let common = self.cards.get(&spot);
        let before = common.and_then(|common| common.kept.range(..[line, 0]).next_back());
        let before = before.copied().unwrap_or_default();
        let after = common.and_then(|common| common.kept.range([line, 0]..).next()).map(|after| after[1]);
        let partner = common.and_then(|common| common.partners.get(&line)).copied();
        let old = self.trees.old_path(spot.file);
        let is_blank = |side, file: &str, line: &u32| self.trees.line(side, file, *line).is_some_and(|text| text.trim().is_empty());
        // A blank line above the old line is above it in the new text too.
        let blank = (before[0] + 1..line).filter(|line| is_blank(Side::Old, old, line)).count();
        let above = (before[1] + 1..)
            .take_while(|line| is_blank(Side::New, spot.file, line))
            .take(blank)
            .count();
        let first = before[1] + 1 + u32::try_from(above).unwrap_or(0);
        Gap {
            first,
            best: partner.unwrap_or(first),
            end: after.into_iter().chain(partner).min().unwrap_or(u32::MAX),
        }
    }
}
