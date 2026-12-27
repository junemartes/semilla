//! The property of the review view: it prints each changed line of the two trees.
//!
//! - The lines of each pair (see `pairlines.rs`) give each line of its sides as kept, changed,
//!   added, or removed. The pairs that vote on a line: each unit of the view (see `viewplan.rs`)
//!   by its lines, and each kept pair, whose lines are each kept (its tokens and comments are
//!   equal; only the layout can differ). A pair whose change is only in its children does not
//!   vote: its children do. A line is changed (it must print) by the smallest voter whose side
//!   holds each token and comment of the line: a line that the smallest such voter keeps is
//!   kept, also when a pair around it is new code (a wrap) or moves. A line that no voter holds
//!   whole is changed when a voter that holds a part of it changes it. A line with tokens of
//!   which a statement writes or removes none is kept at a different place (a move, a wrap, an
//!   unwrap): no voter changes it. A line with no token (a plain comment) follows the line
//!   diff of the pairs with two sides that hold it: a new or a removed pair does not vote on
//!   it, and it is kept when a voter that holds it whole keeps it, so a comment that a statement
//!   writes again with an equal text is kept. A line with no token that is no line of the text
//!   diff of its file is kept. A line with no text is not read.
//! - The view prints each old line that is changed exactly one time with `-` and each new line
//!   that is changed exactly one time with `+`, or counts it one time in a note of new or removed
//!   code above a limit or of a table of literals. A missing line is a changed line that the
//!   view does not print or count exactly one time.
//! - A diff of the view never keeps a changed line: two lines with equal texts are one line of
//!   a diff only when neither is changed, so each diff that holds a changed line prints it, also
//!   when a larger diff aligns equal texts in a different way than the smallest voter.
//! - Each printed changed line is under a statement that changes it (see `viewstmts.rs`): a
//!   line that a statement writes or removes prints under one of its statements. A line with
//!   no such statement (a line whose tokens only move) can print under any statement.
//! - No new line is folded: the default view prints each line of new code (see `viewfold.rs`).
//!   A folded line is a new line that the view counts in a fold in place of a print.
//! - An extra line is a line that the view prints with a sign and that is no line of the text
//!   diff of its file (see `textdiff.rs`: a line of a comment and a line whose tokens only move to
//!   a different line are lines of the text diff).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use crate::pairlines::{LineKind, PairLines};
use crate::pairlist::{Frame, Pair, Place};
use crate::pairs::Kind as PairKind;
use crate::review::Review;
use crate::shown::Shown as _;
use crate::textdiff::TextDiff;
use crate::treetext::TreeText;
use crate::viewplan::Plan;

/// A line of one side: true for the old side, the file, and the number from 1.
pub type SideLine = (bool, String, usize);

/// The result of the property of the view lines.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ViewLines {
    /// The count of the changed old lines and of the changed new lines.
    pub old: usize,
    pub new: usize,
    /// The changed lines that the view does not print or count exactly one time.
    pub missing: Vec<SideLine>,
    /// The lines that the view prints with a sign and that are no line of the text diff.
    pub extra: Vec<SideLine>,
    /// The changed lines that the view prints or counts more than one time (also missing).
    pub twice: Vec<SideLine>,
    /// The new lines that the view counts in a fold in place of a print.
    pub folded: Vec<SideLine>,
    /// The changed lines that print under a statement that does not change them, with that
    /// statement.
    pub misplaced: Vec<(SideLine, usize)>,
    /// The statements that write or remove a token or a comment of a changed line and print
    /// no line and no `see` line: each such statement has a line of its own or says where its
    /// lines print.
    pub silent: Vec<usize>,
    /// For the first missing line: the kinds of the pairs that vote on it, the smallest pair
    /// that holds it whole first, and how many times the view prints it.
    pub first: String,
}

/// The verdict of the pairs on one line: true when the pair holds the whole line, the size of
/// the side of the pair in bytes, true when the pair changes the line, and the index of the
/// pair.
type Vote = (bool, usize, bool, usize);

impl ViewLines {
    /// True when the view prints each changed line exactly one time, and folds no new line.
    #[must_use]
    pub fn complete(&self) -> bool {
        self.missing.is_empty() && self.folded.is_empty() && self.misplaced.is_empty()
    }

    /// True when each statement that changes a line has a line of its own or a `see` line.
    #[must_use]
    pub fn statements_complete(&self) -> bool {
        self.silent.is_empty()
    }

    /// The last line of the command `lines`: `view lines: complete (N old, M new)`, or
    /// `view lines: missing: K old line(s), L new line(s); the first: FILE:LINE`. The lines
    /// before it name each missing and each extra line.
    #[must_use]
    pub fn text(&self) -> String {
        self.plain().block()
    }

    fn plain(&self) -> String {
        let mut out = String::new();
        let side = |old: bool| if old { "old" } else { "new" };
        for line in &self.missing {
            let times = if self.twice.contains(line) { " (more than one time)" } else { "" };
            let _ = writeln!(out, "missing {} {}:{}{times}", side(line.0), line.1, line.2);
        }
        for (old, file, line) in &self.extra {
            let _ = writeln!(out, "extra {} {file}:{line}", side(*old));
        }
        for (_, file, line) in &self.folded {
            let _ = writeln!(out, "folded new {file}:{line}");
        }
        let count = |old: bool| self.missing.iter().filter(|line| line.0 == old).count();
        let first = self.missing.first().map(|line| (line, self.first.clone()));
        for ((old, file, line), stmt) in &self.misplaced {
            let _ = writeln!(out, "not under its statement: {} {file}:{line} (under [{stmt}])", side(*old));
        }
        let silent: Vec<String> = self.silent.iter().map(|stmt| format!("[{stmt}]")).collect();
        if silent.is_empty() {
            let _ = writeln!(out, "view statements: complete");
        } else {
            let _ = writeln!(
                out,
                "view statements: {} silent (they change a line and print no line and no `see`): {}",
                silent.len(),
                silent.join(" ")
            );
        }
        let first = first.or_else(|| self.folded.first().map(|line| (line, "folded".to_string())));
        let first = first.or_else(|| self.misplaced.first().map(|(line, stmt)| (line, format!("under [{stmt}]"))));
        let folded = [
            (self.folded.len(), "folded new line(s)"),
            (self.misplaced.len(), "line(s) not under their statement"),
        ]
        .iter()
        .filter(|(count, _)| *count > 0)
        .fold(String::new(), |mut text, (count, what)| {
            let _ = write!(text, ", {count} {what}");
            text
        });
        match first {
            None => {
                let _ = writeln!(out, "view lines: complete ({} old, {} new)", self.old, self.new);
            }
            Some(((_, file, line), why)) => {
                let _ = writeln!(
                    out,
                    "view lines: missing: {} old line(s), {} new line(s){folded}; the first: {file}:{line} ({why})",
                    count(true),
                    count(false),
                );
            }
        }
        out
    }
}

/// The view and the pairs of an accepted file.
pub(crate) struct Cover<'a> {
    pub(crate) review: &'a Review<'a>,
}

/// The text of each file of the pairs by side, with the byte of the start of each line.
struct Texts<'a> {
    files: BTreeMap<(bool, &'a str), (&'a str, Vec<usize>)>,
}

impl<'a> Texts<'a> {
    fn of(review: &'a Review<'a>, pairs: &'a [Pair]) -> Texts<'a> {
        let sides = pairs.iter().flat_map(|pair| {
            let old = pair.old.iter().map(|place| (true, place.file.as_str()));
            old.chain(pair.new.iter().map(|place| (false, place.file.as_str())))
        });
        let files = sides
            .filter_map(|(old, file)| {
                let text = (if old { review.old } else { review.new }).texts.get(file)?;
                let starts = std::iter::once(0).chain(text.match_indices('\n').map(|(k, _)| k + 1)).collect();
                Some(((old, file), (&**text, starts)))
            })
            .collect();
        Texts { files }
    }

    /// The text of a line, and the byte of its start.
    fn line(&self, (old, file, number): &SideLine) -> Option<(usize, &'a str)> {
        let (text, starts) = self.files.get(&(*old, file.as_str()))?;
        let start = *starts.get(number.checked_sub(1)?)?;
        let end = text[start..].find('\n').map_or(text.len(), |k| start + k);
        Some((start, &text[start..end]))
    }

    fn blank(&self, line: &SideLine) -> bool {
        self.line(line).is_none_or(|(_, text)| text.trim().is_empty())
    }

    /// True if the bytes of the side of a pair hold each byte of the line that is not a space.
    fn whole(&self, line: &SideLine, places: &[Place]) -> bool {
        let Some((start, text)) = self.line(line) else {
            return false;
        };
        let lead = text.len() - text.trim_start().len();
        let (lo, hi) = (start + lead, start + text.trim_end().len());
        let (first, last) = (&places[0], &places[places.len() - 1]);
        first.bytes.0 <= lo && hi <= last.bytes.1
    }
}

impl Cover<'_> {
    /// The changed lines: each line that the smallest voter that holds it whole changes.
    /// A diff of the view never keeps such a line, so each diff that holds it prints it.
    pub(crate) fn changed_lines(&self) -> BTreeSet<SideLine> {
        let pairs = self.list();
        let texts = Texts::of(self.review, &pairs);
        let diffed = self.diffed(&pairs);
        self.wanted(&self.ballots(&pairs, &texts), (&texts, &diffed))
    }

    /// The lines of the text diff of each file of the pairs.
    pub(crate) fn text_diff_lines(&self) -> BTreeSet<SideLine> {
        self.diffed(&self.list())
    }

    fn list(&self) -> Vec<Pair> {
        let frame = Frame {
            entries: self.review.entries,
            text: self.review.text,
        };
        self.review.pairs.list(&frame)
    }

    /// The changed lines of the ballots. A line with no token (a plain comment) that is no line
    /// of the text diff of its file is kept: its text stays at its line (a `move comment` that
    /// puts a comment back at its old line keeps it), so no voter changes it.
    fn wanted(&self, ballots: &BTreeMap<SideLine, Vec<Vote>>, (texts, diffed): (&Texts, &BTreeSet<SideLine>)) -> BTreeSet<SideLine> {
        ballots
            .iter()
            .filter(|(line, votes)| {
                let no_tokens = self.review.pairs.no_tokens(line.0, &line.1, line.2);
                !texts.blank(line) && (!no_tokens || diffed.contains(*line)) && Cover::changed(votes, no_tokens)
            })
            .map(|(line, _)| line.clone())
            .collect()
    }

    /// The property of the view lines.
    pub(crate) fn lines(&self) -> ViewLines {
        let review = self.review;
        let pairs = self.list();
        let texts = Texts::of(review, &pairs);
        let ballots = self.ballots(&pairs, &texts);
        let diffed = self.diffed(&pairs);
        let wanted = self.wanted(&ballots, (&texts, &diffed));
        let view = review.view();
        let printed = view
            .signed
            .iter()
            .fold(BTreeMap::new(), |mut map: BTreeMap<SideLine, usize>, (sign, spot)| {
                *map.entry((*sign == '-', spot.file.clone(), spot.line)).or_default() += 1;
                map
            });
        let files: BTreeSet<&String> = pairs
            .iter()
            .flat_map(|pair| pair.old.iter().chain(&pair.new))
            .map(|place| &place.file)
            .collect();
        let missing: Vec<SideLine> = wanted.iter().filter(|line| printed.get(*line) != Some(&1)).cloned().collect();
        let first = missing.first().map_or_else(String::new, |line| {
            let mut votes = ballots[line].clone();
            votes.sort_by_key(|vote| (!vote.0, vote.1));
            let kinds: Vec<String> = votes
                .iter()
                .map(|vote| {
                    let pair = &pairs[vote.3];
                    let label = pair
                        .new
                        .first()
                        .or(pair.old.first())
                        .map_or("", |place| place.label.split(' ').next().unwrap_or(""));
                    let whole = if vote.0 { "whole" } else { "part" };
                    let verdict = if vote.2 { "changes" } else { "keeps" };
                    format!(
                        "{:?}{} {label} {whole} {verdict}",
                        pair.kind,
                        if pair.changed { " and changed" } else { "" }
                    )
                })
                .collect();
            format!("printed {} times; voters: {}", printed.get(line).copied().unwrap_or(0), kinds.join(", "))
        });
        let twice = wanted.iter().filter(|line| printed.get(*line).is_some_and(|n| *n > 1)).cloned().collect();
        let extra = printed
            .keys()
            .filter(|line| files.contains(&line.1) && !diffed.contains(*line) && !texts.blank(line))
            .cloned()
            .collect();
        let folded = view.folded.iter().map(|spot| (false, spot.file.clone(), spot.line)).collect();
        let misplaced = view
            .placed
            .iter()
            .map(|(stmt, sign, spot)| ((*sign == '-', spot.file.clone(), spot.line), *stmt))
            .filter(|(line, stmt)| wanted.contains(line) && view.line_stmts.of.get(line).is_some_and(|stmts| !stmts.contains(stmt)))
            .collect();
        let silent = review
            .data(crate::viewfold::ViewFold::default())
            .steps
            .iter()
            .flat_map(|step| &step.statements)
            .filter(|stmt| !stmt.shows_lines() && view.line_stmts.writers.contains(&stmt.number))
            .map(|stmt| stmt.number)
            .collect();
        ViewLines {
            old: wanted.iter().filter(|line| line.0).count(),
            new: wanted.iter().filter(|line| !line.0).count(),
            missing,
            extra,
            twice,
            folded,
            misplaced,
            silent,
            first,
        }
    }

    /// The lines of the text diff of each file of the pairs (see `textdiff.rs`): an old file
    /// with its new path, a removed file and an added file whole.
    fn diffed<'a>(&'a self, pairs: &[Pair]) -> BTreeSet<SideLine> {
        let (old, new) = (&self.review.old.texts, &self.review.new.texts);
        let renames = &self.review.pairs.renames;
        let to_new = |path: &String| renames.get(path).unwrap_or(path).clone();
        let olds: BTreeSet<&String> = pairs.iter().flat_map(|pair| &pair.old).map(|place| &place.file).collect();
        let news: BTreeSet<&String> = pairs.iter().flat_map(|pair| &pair.new).map(|place| &place.file).collect();
        let partner = |path: &String| old.keys().find(|o| to_new(o) == *path && (o == &path || renames.contains_key(*o)));
        let pairs_of = olds
            .iter()
            .map(|o| (Some((*o).clone()), new.contains_key(&to_new(o)).then(|| to_new(o))))
            .chain(news.iter().map(|n| (partner(n).cloned(), Some((*n).clone()))));
        pairs_of
            .collect::<BTreeSet<_>>()
            .into_iter()
            .flat_map(|(o, n)| {
                let text = |side: &'a BTreeMap<String, TreeText>, path: &Option<String>| {
                    path.as_ref().and_then(|p| side.get(p)).map_or_default(TreeText::file)
                };
                let diff = TextDiff::of(&text(old, &o), &text(new, &n));
                let lines = |flags: Vec<bool>, path: Option<String>, is_old: bool| {
                    flags
                        .into_iter()
                        .enumerate()
                        .filter(|(_, changed)| *changed)
                        .filter_map(move |(k, _)| Some((is_old, path.clone()?, k + 1)))
                };
                lines(diff.old, o, true).chain(lines(diff.new, n, false)).collect::<Vec<_>>()
            })
            .collect()
    }

    /// The votes of the pairs on each line of the two trees.
    fn ballots(&self, pairs: &[Pair], texts: &Texts) -> BTreeMap<SideLine, Vec<Vote>> {
        let lines = PairLines {
            old: self.review.old,
            new: self.review.new,
            pairs: self.review.pairs,
        };
        let plan = Plan::of(self.review.pairs);
        let voters = pairs
            .iter()
            .enumerate()
            .filter(|(i, pair)| pair.kind == PairKind::Kept || plan.stmts[*i].is_some());
        voters.fold(BTreeMap::new(), |mut votes: BTreeMap<SideLine, Vec<Vote>>, (index, pair)| {
            let sides = [(true, &pair.old), (false, &pair.new)];
            for line in lines.of(pair) {
                let changed = line.kind != LineKind::Kept && pair.kind != PairKind::Kept;
                for (old, number) in [(true, line.old), (false, line.new)] {
                    let (Some(number), Some((_, places))) = (number, sides.iter().find(|side| side.0 == old)) else {
                        continue;
                    };
                    let key = (old, places[0].file.clone(), number);
                    let one_side = matches!(pair.kind, PairKind::Added | PairKind::Removed);
                    if one_side && self.review.pairs.no_tokens(old, &key.1, number) {
                        continue;
                    }
                    let carried = changed && self.review.pairs.line_carried(old, &key.1, number);
                    let vote = (texts.whole(&key, places), Cover::size(places), changed && !carried, index);
                    votes.entry(key).or_default().push(vote);
                }
            }
            votes
        })
    }

    /// The verdict on one line: the smallest pair that holds the whole line, else each pair. A
    /// line with no token is kept when a pair that holds it whole keeps it.
    fn changed(votes: &[Vote], comment: bool) -> bool {
        let whole = || votes.iter().filter(|vote| vote.0);
        if comment && whole().any(|vote| !vote.2) {
            return false;
        }
        match whole().min_by_key(|vote| vote.1) {
            Some(vote) => vote.2,
            None => votes.iter().any(|vote| vote.2),
        }
    }

    fn size(places: &[Place]) -> usize {
        let (first, last) = (&places[0], &places[places.len() - 1]);
        last.bytes.1.saturating_sub(first.bytes.0)
    }
}
