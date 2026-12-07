//! Two checks of the review view that read no data of the view writer: only the lines that the
//! view prints, the texts of the two trees, and the tokens of the lexer.
//!
//! - V1 (`extra`, `missing`): a plain line diff of each file (a longest common run of its line
//!   texts, see [`PlainDiff`]) against the lines that the view prints with a sign. Two lines
//!   are equal when their texts are equal with the white space at the start and at the end left
//!   out (a new indent is no change). For each file and side, the multiset of the texts of the
//!   lines with a sign (each line one time) must equal the multiset of the changed lines of the
//!   plain diff: a line with a sign that the plain diff keeps is EXTRA; a changed line of the
//!   plain diff that the view does not print with a sign is MISSING. A line of moved code (a
//!   kept line in a `moved` or `copied` block, and the old lines of its place) is no line of
//!   the plain diff. An extra old line and an extra new line of one file with equal texts
//!   cancel, and so do two missing lines: the view (by the token map) and the plain diff align
//!   that pair in different ways. The result counts these pairs (`aligned`).
//! - V2 (`marks`): a GROUP of the view is a run of lines with a sign in one block. In a group
//!   with old and new lines, the text of the old lines and the text of the new lines with the
//!   marked runs left out are equal, white space aside. A group with lines of one side only has
//!   no marks. A mark starts and ends at the border of a token of the lexer; it can cut a string
//!   literal or a comment only (a `text` statement marks words inside them).
//! - TWICE (`twice`): a measure, not a part of the check: the lines that print with a sign more
//!   than one time.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use crate::files::Files;
use crate::lex::{Class, Tokens};
use crate::viewcover::SideLine;
use crate::viewdata::{LineSide, PlaceKind, ReviewBlock, ReviewData, ReviewLine};

/// The last characters of a string literal of Rust (`"…"`, `r#"…"#`): a mark can cut such a
/// token at a word.
const STRING_ENDS: &[&str] = &["\"", "#"];

/// The result of the two checks of the view.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ViewDiff {
    /// V1 (a): the lines with a sign that the plain diff keeps: the side, the file, the text.
    pub extra: Vec<(bool, String, String)>,
    /// V1 (b): the changed lines of the plain diff that the view prints with no sign and not as
    /// moved code: the side, the file, the text.
    pub missing: Vec<(bool, String, String)>,
    /// V2: the lines of a group whose marks fail the check, with the cause.
    pub marks: Vec<(SideLine, &'static str)>,
    /// The lines that print with a sign more than one time.
    pub twice: Vec<SideLine>,
    /// The pairs of an old and a new line with equal texts in one file that the view and the
    /// plain diff align in different ways: they cancel.
    pub aligned: usize,
}

/// The inputs of the checks: the texts of the two trees and the tokens of each Rust file.
pub(crate) struct DiffInput<'a> {
    pub(crate) trees: (&'a Files, &'a Files),
    pub(crate) tokens: (&'a BTreeMap<String, crate::source::Source>, &'a BTreeMap<String, crate::source::Source>),
    /// The lines of each file of a side.
    lines: BTreeMap<(bool, &'a str), Vec<&'a str>>,
}

/// The lines that the view prints: each line with a sign, by side and file, and the moved lines.
#[derive(Default)]
struct Printed {
    signed: BTreeMap<SideLine, usize>,
    /// The lines of moved code on each side: the old lines of a move, and the new lines of a
    /// move or a copy.
    moved: BTreeSet<SideLine>,
    groups: Vec<Vec<ReviewLine>>,
}

/// The plain line diff of two lists of line texts, by the greedy method of Myers: the shortest
/// list of removed and added lines.
pub(crate) struct PlainDiff<'a> {
    old: Vec<&'a str>,
    new: Vec<&'a str>,
    /// The furthest old index on each diagonal after each round.
    trace: Vec<Vec<usize>>,
    removed: Vec<usize>,
    added: Vec<usize>,
}

/// A line as its side, its file, and its text.
type TextLine = (bool, String, String);

/// The plain diff of a pair of files: the old and the new path, the removed and the added
/// lines.
type FileDiff = ((String, String), Vec<usize>, Vec<usize>);

/// A multiset of texts.
type Texts<'a> = BTreeMap<&'a str, usize>;

impl ViewDiff {
    /// True when the view passes V1 and V2.
    #[must_use]
    pub fn complete(&self) -> bool {
        self.extra.is_empty() && self.missing.is_empty() && self.marks.is_empty()
    }

    /// The line of the command `lines`: `view diff: yes`, or the counts and each line of them.
    #[must_use]
    pub fn text(&self) -> String {
        let mut out = String::new();
        let side = |old: bool| if old { "old" } else { "new" };
        if self.complete() {
            out.push_str("view diff: yes");
        } else {
            let _ = write!(
                out,
                "view diff: {} extra, {} missing, {} marks",
                self.extra.len(),
                self.missing.len(),
                self.marks.len()
            );
        }
        let _ = writeln!(
            out,
            " ({} printed two times, {} pairs aligned in another way)",
            self.twice.len(),
            self.aligned
        );
        self.extra.iter().for_each(|(old, file, text)| {
            let _ = writeln!(out, "  extra {} {file}: {}", side(*old), text.trim());
        });
        self.missing.iter().for_each(|(old, file, text)| {
            let _ = writeln!(out, "  missing {} {file}: {}", side(*old), text.trim());
        });
        self.twice.iter().for_each(|(old, file, line)| {
            let _ = writeln!(out, "  twice {} {file}:{line}", side(*old));
        });
        self.marks.iter().for_each(|((old, file, line), cause)| {
            let _ = writeln!(out, "  marks {} {file}:{line}: {cause}", side(*old));
        });
        out
    }
}

impl<'a> DiffInput<'a> {
    /// The inputs of the checks of the two trees `trees` with the tokens `tokens`.
    pub(crate) fn new(
        trees: (&'a Files, &'a Files),
        tokens: (&'a BTreeMap<String, crate::source::Source>, &'a BTreeMap<String, crate::source::Source>),
    ) -> DiffInput<'a> {
        let side = |old: bool, files: &'a Files| files.texts.iter().map(move |(path, text)| ((old, path.as_str()), text.lines().collect()));
        let lines = side(true, trees.0).chain(side(false, trees.1)).collect();
        DiffInput { trees, tokens, lines }
    }

    /// The two checks of the view `data`.
    pub(crate) fn check(&self, data: &ReviewData) -> ViewDiff {
        let printed = data
            .steps
            .iter()
            .flat_map(|step| &step.statements)
            .flat_map(|stmt| &stmt.blocks)
            .chain(&data.layout)
            .fold(Printed::default(), Printed::with);
        let diffs: Vec<_> = self.file_pairs().into_iter().map(|pair| self.plain(pair, &printed.moved)).collect();
        let mut result = ViewDiff {
            twice: printed
                .signed
                .iter()
                .filter(|(_, count)| **count > 1)
                .map(|(line, _)| line.clone())
                .collect(),
            ..ViewDiff::default()
        };
        for diff in &diffs {
            self.add_file(&printed, diff, &mut result);
        }
        result.marks = printed.groups.iter().flat_map(|group| self.group_marks(group)).collect();
        result
    }

    /// Adds the extra and the missing lines of the plain diff of one pair of files.
    fn add_file(&self, printed: &Printed, ((old_file, new_file), removed, added): &FileDiff, result: &mut ViewDiff) {
        let (old_extra, old_missing) = self.compare(printed, (true, old_file), removed);
        let (new_extra, new_missing) = self.compare(printed, (false, new_file), added);
        let (old_extra, new_extra, pairs) = Printed::cancel(&old_extra, new_extra);
        let (old_missing, new_missing, more) = Printed::cancel(&old_missing, new_missing);
        result.aligned += pairs + more;
        result.extra.extend(old_extra.into_iter().chain(new_extra));
        result.missing.extend(old_missing.into_iter().chain(new_missing));
    }

    /// The text of a line of a side, if the file has it.
    fn text(&self, old: bool, file: &str, line: usize) -> Option<&str> {
        self.lines.get(&(old, file))?.get(line.checked_sub(1)?).copied()
    }

    /// The plain diff of one file with the lines of moved code left out: the removed old lines
    /// and the added new lines, from 1.
    fn plain(&self, files: (String, String), moved: &BTreeSet<SideLine>) -> FileDiff {
        let (old, new) = (
            DiffInput::lines((self.trees.0, true), &files.0, moved),
            DiffInput::lines((self.trees.1, false), &files.1, moved),
        );
        let mut diff = PlainDiff::new(old.iter().map(|(_, text)| *text).collect(), new.iter().map(|(_, text)| *text).collect());
        diff.run();
        let removed = diff.removed.iter().map(|k| old[*k].0).collect();
        (files, removed, diff.added.iter().map(|k| new[*k].0).collect())
    }

    /// The pairs of an old and a new path of the plain diff: each path of the two trees with
    /// itself, and a path of only the old tree with the path of only the new tree that has the
    /// most lines of equal text, when they are at least half of the lines of the smaller of the
    /// two (a moved file; a path
    /// with the same file name first); a
    /// changed old path pairs first with a changed new path of an equal text (two files that
    /// swap their paths).
    fn file_pairs(&self) -> Vec<(String, String)> {
        let (olds, news) = (&self.trees.0.texts, &self.trees.1.texts);
        let all: BTreeSet<&String> = olds.keys().chain(news.keys()).collect();
        let changed_new: Vec<&String> = news.keys().filter(|path| !olds.contains_key(*path)).collect();
        let texts = |text: &'a String| text.lines().map(str::trim).fold(Texts::new(), Printed::count);
        let common = |a: &Texts, b: Option<&'a String>| {
            b.map_or(0, |b| {
                a.iter()
                    .map(|(text, count)| (*count).min(texts(b).get(text).copied().unwrap_or(0)))
                    .sum::<usize>()
            })
        };
        let changed = |path: &&String| olds.get(*path) != news.get(*path);
        let equal = olds.iter().filter(|(path, _)| changed(path)).filter_map(|(path, text)| {
            let twin = news.iter().find(|(other, new)| *other != path && changed(other) && *new == text)?;
            Some((path, twin.0))
        });
        let moved: BTreeMap<&String, &String> = olds
            .iter()
            .filter(|(path, _)| !news.contains_key(*path))
            .filter_map(|(path, text)| {
                let own = texts(text);
                let name = |path: &str| path.rsplit('/').next().map(str::to_string);
                let size = |other: &String| text.lines().count().min(news[other].lines().count());
                let counts = changed_new.iter().map(|other| (common(&own, news.get(*other)), *other));
                let fits = counts.filter(|(count, other)| *count > 0 && count * 2 >= size(other));
                let best = fits.max_by_key(|(count, other)| (name(other) == name(path), *count))?;
                Some((path, best.1))
            })
            .chain(equal)
            .collect();
        let taken: BTreeSet<&String> = moved.values().copied().collect();
        let paired = moved.iter().map(|(old, new)| ((*old).clone(), (*new).clone()));
        let old_alone = all
            .iter()
            .filter(|path| !moved.contains_key(*path))
            .map(|path| ((*path).clone(), String::new()));
        let new_alone = all
            .iter()
            .filter(|path| !taken.contains(*path))
            .map(|path| (String::new(), (*path).clone()));
        let alone: BTreeMap<String, (String, String)> = old_alone.chain(new_alone).fold(BTreeMap::new(), |mut map, (old, new)| {
            let key = if old.is_empty() { new.clone() } else { old.clone() };
            let entry = map.entry(key).or_insert((String::new(), String::new()));
            entry.0 = if old.is_empty() { entry.0.clone() } else { old };
            entry.1 = if new.is_empty() { entry.1.clone() } else { new };
            map
        });
        paired.chain(alone.into_values()).collect()
    }

    /// The numbers and the texts of the lines of a file of a tree that are not moved code, with
    /// no white space at the start and at the end.
    fn lines<'t>((files, old): (&'t Files, bool), file: &str, moved: &BTreeSet<SideLine>) -> Vec<(usize, &'t str)> {
        let lines = files.texts.get(file).into_iter().flat_map(|text| text.lines().map(str::trim).enumerate());
        let kept = lines
            .map(|(k, text)| (k + 1, text))
            .filter(|(line, _)| !moved.contains(&(old, file.to_string(), *line)));
        kept.collect()
    }

    /// The extra and the missing lines of one side of a file: the signed lines of the view
    /// against the changed lines `changed` of the plain diff. A new line of moved code is not
    /// missing.
    fn compare(&self, printed: &Printed, (old, file): (bool, &str), changed: &[usize]) -> (Vec<TextLine>, Vec<TextLine>) {
        let signed = printed.signed.keys().filter(|(side, f, _)| *side == old && f == file);
        let mut view: Texts = signed
            .filter_map(|(_, _, line)| self.text(old, file, *line))
            .map(str::trim)
            .fold(Texts::new(), Printed::count);
        let lines = changed.iter().map(|line| self.text(old, file, *line).unwrap_or_default().trim());
        let missing: Vec<(bool, String, String)> = lines
            .filter(|text| !Printed::take(&mut view, text))
            .map(|text| (old, file.to_string(), text.to_string()))
            .collect();
        let extra = view
            .into_iter()
            .flat_map(|(text, count)| std::iter::repeat_n((old, file.to_string(), text.to_string()), count))
            .collect();
        (extra, missing)
    }

    /// The faults of the marks of one group of the view.
    fn group_marks(&self, group: &[ReviewLine]) -> Vec<(SideLine, &'static str)> {
        let key = |line: &ReviewLine| match line {
            ReviewLine::Code { side, file, line, .. } => (*side == LineSide::Old, file.clone(), *line),
            _ => (false, String::new(), 0),
        };
        let sides: BTreeSet<bool> = group.iter().map(|line| key(line).0).collect();
        let marked = group
            .iter()
            .filter(|line| matches!(line, ReviewLine::Code { changed, .. } if !changed.is_empty()));
        let cuts = marked
            .clone()
            .filter(|line| self.cuts(line))
            .map(|line| (key(line), "a mark cuts a token"));
        if sides.len() < 2 {
            return marked.map(|line| (key(line), "a group of one side has marks")).chain(cuts).collect();
        }
        let unequal = (!Printed::splits(group)).then(|| (key(&group[0]), "the rest texts differ"));
        unequal.into_iter().chain(cuts).collect()
    }

    /// True when a mark of a line starts or ends inside a token of the lexer that is not a
    /// string literal or a doc comment, or between the characters of one joined operator.
    fn cuts(&self, line: &ReviewLine) -> bool {
        let ReviewLine::Code {
            side, file, line, changed, ..
        } = line
        else {
            return false;
        };
        let sources = if *side == LineSide::Old { self.tokens.0 } else { self.tokens.1 };
        let Some(tokens) = sources.get(file).map(|src| &src.tokens) else {
            return false;
        };
        let start = Printed::line_start(&tokens.text, *line);
        changed
            .iter()
            .flat_map(|(lo, hi)| [start + lo, start + hi])
            .any(|at| Printed::inside(tokens, at))
    }
}

impl Printed {
    /// Adds the lines of one block.
    fn with(mut self, block: &ReviewBlock) -> Printed {
        let moved = block
            .place
            .as_ref()
            .filter(|place| matches!(place.kind, PlaceKind::Moved | PlaceKind::Copied));
        for line in &block.lines {
            self.line(line, moved.is_some());
        }
        let old = moved
            .filter(|place| place.kind == PlaceKind::Moved)
            .and_then(|place| place.old.as_deref())
            .map(Printed::place_lines);
        self.moved.extend(old.into_iter().flatten().map(|(file, line)| (true, file, line)));
        let runs = block
            .lines
            .split(|line| !matches!(line, ReviewLine::Code { side, .. } if *side != LineSide::Both));
        let old = |line: &ReviewLine| matches!(line, ReviewLine::Code { side: LineSide::Old, .. });
        let groups = runs.flat_map(|run| run.chunk_by(move |a, b| old(a) || !old(b)));
        self.groups.extend(groups.filter(|run| !run.is_empty()).map(<[ReviewLine]>::to_vec));
        self
    }

    /// Adds one line: a line with a sign, a counted line of a fold, or a line of moved code.
    fn line(&mut self, line: &ReviewLine, moved: bool) {
        let mut signed = |sign: char, file: &String, number: usize| {
            *self.signed.entry((sign == '-', file.clone(), number)).or_default() += 1;
        };
        match line {
            ReviewLine::Code {
                side: LineSide::Both,
                file,
                line,
                ..
            } if moved => {
                self.moved.insert((false, file.clone(), *line));
            }
            ReviewLine::Code { side: LineSide::Both, .. } => {}
            ReviewLine::Code { side, file, line, .. } => signed(side.sign(), file, *line),
            ReviewLine::Fold { counted, .. } | ReviewLine::Same { counted, .. } => {
                let (carried, signs): (Vec<_>, Vec<_>) = counted.iter().partition(|(sign, ..)| *sign == ' ');
                for (sign, file, number) in signs {
                    signed(*sign, file, *number);
                }
                self.moved
                    .extend(carried.into_iter().map(|(_, file, number)| (false, file.clone(), *number)));
            }
            _ => {}
        }
    }

    /// The old and the new lines of a file whose texts are not in the other list (as
    /// multisets), and the count of the pairs with equal texts that cancel.
    fn cancel(old: &[TextLine], new: Vec<TextLine>) -> (Vec<TextLine>, Vec<TextLine>, usize) {
        let mut texts: Texts = new.iter().map(|(_, _, text)| text.as_str()).fold(Texts::new(), Printed::count);
        let (pairs, old_rest): (Vec<_>, Vec<_>) = old.iter().cloned().partition(|(_, _, text)| Printed::take(&mut texts, text));
        let mut taken: Texts = pairs.iter().map(|(_, _, text)| text.as_str()).fold(Texts::new(), Printed::count);
        let new_rest = new.into_iter().filter(|(_, _, text)| !Printed::take(&mut taken, text)).collect();
        (old_rest, new_rest, pairs.len())
    }

    /// The lines of a place `FILE:LINES LABEL`, where LINES is a list of numbers and runs
    /// (`3, 7-9`).
    fn place_lines(place: &str) -> Vec<(String, usize)> {
        let Some((file, rest)) = place.split_once(':') else {
            return Vec::new();
        };
        let runs = rest.split(' ').map_while(|word| {
            let word = word.trim_end_matches(',');
            let (lo, hi) = word.split_once('-').unwrap_or((word, word));
            Some((lo.parse::<usize>().ok()?, hi.parse::<usize>().ok()?))
        });
        runs.flat_map(|(lo, hi)| lo..=hi).map(|line| (file.to_string(), line)).collect()
    }

    /// Adds one text to a multiset.
    fn count<'t>(mut texts: Texts<'t>, text: &'t str) -> Texts<'t> {
        *texts.entry(text.trim()).or_default() += 1;
        texts
    }

    /// Takes one text out of a multiset; false when it is not in it.
    fn take(texts: &mut Texts<'_>, text: &str) -> bool {
        let Some(count) = texts.get_mut(text) else {
            return false;
        };
        *count -= 1;
        if *count == 0 {
            texts.remove(text);
        }
        true
    }

    /// True when a run of old lines and then new lines is groups by the definition: removed
    /// lines with no marks, at most one group with old and new lines whose rest texts are
    /// equal, and added lines with no marks.
    fn splits(run: &[ReviewLine]) -> bool {
        let old = run
            .iter()
            .take_while(|line| matches!(line, ReviewLine::Code { side: LineSide::Old, .. }))
            .count();
        let (olds, news) = run.split_at(old);
        let marked = |line: &ReviewLine| matches!(line, ReviewLine::Code { changed, .. } if !changed.is_empty());
        let lead = olds.iter().take_while(|line| !marked(line)).count();
        let trail = news.iter().rev().take_while(|line| !marked(line)).count();
        let rest = |lines: &[ReviewLine]| lines.iter().map(Printed::rest).collect::<String>();
        let fits = |i: usize, j: usize| rest(&olds[i..]) == rest(&news[..news.len() - j]);
        !run.iter().any(marked) || (0..=lead).any(|i| (0..=trail).any(|j| fits(i, j)))
    }

    /// The text of a line with its marked runs and its white space left out.
    fn rest(line: &ReviewLine) -> String {
        let ReviewLine::Code { text, changed, .. } = line else {
            return String::new();
        };
        let kept = text.char_indices().filter(|(at, _)| !changed.iter().any(|(lo, hi)| lo <= at && at < hi));
        kept.map(|(_, ch)| ch).filter(|ch| !ch.is_whitespace()).collect()
    }

    /// The byte offset of the start of a line (from 1) of a text.
    fn line_start(text: &str, line: usize) -> usize {
        text.split_inclusive('\n').take(line.saturating_sub(1)).map(str::len).sum()
    }

    /// True when byte `at` is strictly inside a token that is not a string literal or a doc
    /// comment, or at the end of a token that the next one joins.
    fn inside(tokens: &Tokens, at: usize) -> bool {
        let k = tokens.toks.partition_point(|tok| tok.end <= at);
        let Some(tok) = tokens.toks.get(k) else {
            return false;
        };
        let wordy = tok.class == Class::Doc || STRING_ENDS.iter().any(|end| tok.text.ends_with(end));
        let within = tok.start < at && !wordy;
        let joined = k > 0 && tokens.toks[k - 1].joined && tokens.toks[k - 1].end == at && tok.start == at;
        within || joined
    }
}

impl<'a> PlainDiff<'a> {
    pub(crate) fn new(old: Vec<&'a str>, new: Vec<&'a str>) -> PlainDiff<'a> {
        PlainDiff {
            old,
            new,
            trace: Vec::new(),
            removed: Vec::new(),
            added: Vec::new(),
        }
    }

    /// The count of the removed and the added lines.
    #[cfg(test)]
    pub(crate) fn changed(&self) -> usize {
        self.removed.len() + self.added.len()
    }

    /// Runs the diff: the removed and the added lines, as indexes from 0, in order. The equal
    /// start and the equal end of the two lists are kept first.
    pub(crate) fn run(&mut self) {
        let head = self.old.iter().zip(&self.new).take_while(|(a, b)| a == b).count();
        let tail = self.old[head..]
            .iter()
            .rev()
            .zip(self.new[head..].iter().rev())
            .take_while(|(a, b)| a == b)
            .count();
        let (old, new) = (
            self.old[head..self.old.len() - tail].to_vec(),
            self.new[head..self.new.len() - tail].to_vec(),
        );
        let mut middle = PlainDiff::new(old, new);
        middle.middle();
        self.removed = middle.removed.iter().map(|k| k + head).collect();
        self.added = middle.added.iter().map(|k| k + head).collect();
    }

    /// The diff of two lists with no equal start.
    fn middle(&mut self) {
        let (n, m) = (self.old.len(), self.new.len());
        let mut v = vec![0; 2 * (n + m) + 3];
        let rounds = (0..=n + m).find(|d| self.round(*d, &mut v)).unwrap_or(n + m);
        let mut at = (n, m);
        for d in (1..=rounds).rev() {
            at = self.back(d, at);
        }
        self.removed.reverse();
        self.added.reverse();
    }

    /// The diagonal `k` (old index minus new index) as an index of the array of a round.
    fn diag(&self, k: isize) -> usize {
        usize::try_from(k + isize::try_from(self.old.len() + self.new.len() + 1).unwrap_or(0)).unwrap_or(0)
    }

    /// The round with `d` changes: the furthest point on each diagonal. True at the end. The
    /// trace keeps the diagonals `-d - 1` to `d + 1` of each round.
    fn round(&mut self, d: usize, v: &mut [usize]) -> bool {
        let d = isize::try_from(d).unwrap_or(0);
        let done = (-d..=d).step_by(2).any(|k| self.diagonal((d, k), v));
        self.trace.push(v[self.diag(-d - 1)..=self.diag(d + 1)].to_vec());
        done
    }

    /// The value of diagonal `k` after round `r` in the trace.
    fn traced(&self, r: usize, k: isize) -> usize {
        let r = isize::try_from(r).unwrap_or(0);
        usize::try_from(k + r + 1)
            .ok()
            .and_then(|at| self.trace[usize::try_from(r).unwrap_or(0)].get(at).copied())
            .unwrap_or(0)
    }

    /// True when the step to diagonal `k` in round `d` comes from `k + 1` (an added line),
    /// by the values `get` of the round before.
    fn from_above((d, k): (isize, isize), get: impl Fn(isize) -> usize) -> bool {
        k == -d || (k != d && get(k - 1) < get(k + 1))
    }

    /// The furthest point of diagonal `k` in round `d`; true when it is the end of both lists.
    fn diagonal(&self, (d, k): (isize, isize), ends: &mut [usize]) -> bool {
        let get = |k: isize| ends[self.diag(k)];
        let x = if PlainDiff::from_above((d, k), get) {
            get(k + 1)
        } else {
            get(k - 1) + 1
        };
        let y = usize::try_from(isize::try_from(x).unwrap_or(0) - k).unwrap_or(usize::MAX);
        let (x, y) = if y > self.new.len() || x > self.old.len() {
            (x, y)
        } else {
            self.snake(x, y)
        };
        ends[self.diag(k)] = x;
        x >= self.old.len() && y >= self.new.len() && y != usize::MAX
    }

    /// The end of the run of equal lines from `(x, y)`.
    fn snake(&self, x: usize, y: usize) -> (usize, usize) {
        let run = self.old[x..].iter().zip(&self.new[y..]).take_while(|(a, b)| a == b).count();
        (x + run, y + run)
    }

    /// One step back from round `d` at point `(x, y)`: notes the removed or the added line.
    fn back(&mut self, d: usize, (x, y): (usize, usize)) -> (usize, usize) {
        let k = isize::try_from(x).unwrap_or(0) - isize::try_from(y).unwrap_or(0);
        let di = isize::try_from(d).unwrap_or(0);
        let above = PlainDiff::from_above((di, k), |k| self.traced(d - 1, k));
        let prev_k = if above { k + 1 } else { k - 1 };
        let prev_x = self.traced(d - 1, prev_k);
        let prev_y = usize::try_from(isize::try_from(prev_x).unwrap_or(0) - prev_k).unwrap_or(0);
        if above {
            self.added.push(prev_y);
        } else {
            self.removed.push(prev_x);
        }
        (prev_x, prev_y)
    }
}
