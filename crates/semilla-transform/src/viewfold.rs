//! The lines of a new or a removed node in the review view (see the header of `review.rs`).
//!
//! - The view prints each line of new code in full. Only lines that the reviewer reads in a
//!   different place fold: removed lines above a limit (the fold names the count and the
//!   command that prints them), and old code that a statement carries with no change. The
//!   fold modes are [`ViewFold`].
//! - A removed doc text of more than `DOC_LIMIT` lines shows its first paragraph (at most
//!   `DOC_LIMIT` lines) and one line "… N more removed doc lines" for the rest.
//! - The other removed lines show in full up to `LIMIT` lines. The limit applies to each item
//!   by itself. Above the limit: the attributes and the head of the node; each item directly
//!   inside it by the same rule (in full when it fits the limit); with no item inside, its
//!   first `FIRST_LINES` lines; and each line with a token of `MARKS`.
//! - Old code inside the node (a wrap, an extract, a move with new code around it) is one
//!   line "… N lines, moved from …". When the new code puts it inside a new loop, closure, or
//!   function, each line of it with a token of `CONTROL` shows too (see `viewmove.rs`).
//! - A pair inside the node that moves and changes (an old node at a different depth with an
//!   inner edit: a wrap with an inner `replace`) shows its changed lines: a note with its
//!   place on the other side, then its old lines and its new lines that differ, as a changed
//!   pair does. These lines count as changed, not as new or removed.
//! - A table of literals is one line (see `viewtable.rs`).
//! - A line with no token whose plain comment a statement writes or removes is a line of the
//!   node, not a part of the run around it.
//! - A line of the node that prints under a different statement (see `viewstmts.rs`) is a note
//!   "… N lines under [S] …": that statement prints it.

use std::collections::{BTreeMap, BTreeSet};

use semilla_syntax::lang::Lang;

use crate::pairs::{At, Kind};
use crate::review::View;
use crate::trace::{Carry, Prov};
use crate::viewlines::Line;

/// The most lines of a new or a removed node that the view shows in full. A function of 40
/// lines fits one screen; a larger node is read by its parts, so the view gives the head of
/// each item in it and each line that a reviewer must not miss.
const LIMIT: usize = 40;

/// The most lines of a doc text that the view shows in full. A longer doc text is mostly an
/// example; its first paragraph says what the item does.
const DOC_LIMIT: usize = 8;

/// The first lines that a node above the limit with no item inside shows.
const FIRST_LINES: usize = 10;

/// The tokens that mark a line of a large node: code that a reviewer must not miss.
const MARKS: &[&str] = &["unsafe", "return", "?", "panic", "unwrap", "expect", "cfg", "cfg_attr"];

/// The same tokens in JavaScript, TypeScript, and Python: the exits of a function, and the code
/// that runs a text as a program.
const SCRIPT_MARKS: &[&str] = &["return", "throw", "raise", "yield", "assert", "eval", "exec"];

/// The lines that the review view folds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ViewFold {
    /// The default: removed code above a limit, and old code that a statement carries with no
    /// change. Each new line prints.
    #[default]
    Removed,
    /// Only old code that a statement carries with no change: each removed line prints too.
    Carried,
    /// The short form: also new code above a limit, long new doc texts, and new tables of
    /// literals.
    Large,
}

impl ViewFold {
    /// True if the view folds the lines of one side (`old`) of new or removed code.
    pub(crate) fn folds(self, old: bool) -> bool {
        match self {
            ViewFold::Removed => old,
            ViewFold::Carried => false,
            ViewFold::Large => true,
        }
    }

    /// The words after the count of a fold of removed lines: the command that prints them.
    fn tail(self, old: bool) -> &'static str {
        if old && self == ViewFold::Removed {
            " (`review --full` prints them)"
        } else {
            ""
        }
    }
}

/// What a line of a new or a removed node holds.
#[derive(Clone, PartialEq, Eq)]
pub(crate) enum Class {
    /// Tokens that a statement writes or removes.
    Own,
    /// Only old tokens that a statement carries: the word, the other file, and its line.
    Carried(&'static str, String, usize),
    /// A line of the side of a pair inside the node that moves and changes: the index of its
    /// record.
    Pair(usize),
    /// No token.
    Blank,
}

/// One line of a node: its number, its text, and its class.
type Lined = (usize, String, Class);

/// The lines of a node that the view prints, the doc lines that it folds, and the lines that
/// print under a different statement, with that statement.
type Kept<'k> = (&'k BTreeSet<usize>, &'k BTreeSet<usize>, &'k BTreeMap<usize, usize>);

impl View<'_> {
    /// The class of each token line of a node of one side.
    fn classes(&self, (file, i): &At, old: bool) -> Vec<(usize, Class)> {
        let pairs = self.review.pairs;
        let els = if old { &pairs.old_els[file] } else { &pairs.new_els[file] };
        let src = if old { &pairs.map.old[file] } else { &pairs.map.new[file] };
        let el = &els.list[*i];
        // A token in a moved pair inside the node moves, also when no `move` carries it (a
        // hole takes it to a different chain of parent items).
        let moved: BTreeSet<usize> = pairs
            .records
            .iter()
            .filter(|record| record.kind == Kind::Moved)
            .filter_map(|record| if old { record.old.first() } else { record.new.first() })
            .filter(|at| at.0 == *file)
            .map(|at| at.1)
            .collect();
        let in_moved = |k: usize| {
            std::iter::successors(els.at_tok(k), |e| els.list[*e].parent)
                .take_while(|e| e != i)
                .any(|e| moved.contains(&e))
        };
        let class = |k: usize| -> Option<Class> {
            if old {
                if pairs.map.deleters[file].0[k].is_some() {
                    return Some(Class::Own);
                }
                let (nfile, tok) = pairs.map.images[file].0[k].as_ref()?;
                let carry = match pairs.map.toks[nfile].0[*tok] {
                    Prov::Old { carry: Carry::Copy(_), .. } => "copied to",
                    Prov::Old { carry: Carry::Move(_), .. } => "moved to",
                    _ if in_moved(k) => "moved to",
                    _ => "kept at",
                };
                return Some(Class::Carried(
                    carry,
                    nfile.clone(),
                    pairs.map.new[nfile].tokens.line(pairs.map.new[nfile].tokens.toks[*tok].start),
                ));
            }
            match &pairs.map.toks[file].0[k] {
                Prov::Made(_) => Some(Class::Own),
                Prov::Old { file: ofile, index, carry } => {
                    let word = match carry {
                        Carry::Copy(_) => "copied from",
                        Carry::Move(_) => "moved from",
                        Carry::None if in_moved(k) => "moved from",
                        Carry::None => "kept from",
                    };
                    Some(Class::Carried(
                        word,
                        ofile.clone(),
                        pairs.map.old[ofile].tokens.line(pairs.map.old[ofile].tokens.toks[*index].start),
                    ))
                }
                Prov::Free => None,
            }
        };
        (el.lo..el.hi)
            .filter(|k| !src.tokens.is_mark(*k))
            .filter_map(|k| Some((src.tokens.line(src.tokens.toks[k].start), class(k)?)))
            .collect()
    }

    /// The lines of a new or a removed node, with the old code in it as one line.
    pub(crate) fn full(&mut self, at: &At, old: bool) -> Vec<Line> {
        let span = self.span(std::slice::from_ref(at), old);
        let classes = self.classes(at, old);
        let inner: Vec<(usize, (usize, usize))> = self
            .changed_inside(at, old)
            .into_iter()
            .filter_map(|r| {
                let side = if old {
                    &self.review.pairs.records[r].old
                } else {
                    &self.review.pairs.records[r].new
                };
                let lines = self.span(side, old);
                Some((r, (lines.first()?.0, lines.last()?.0)))
            })
            .collect();
        let class_of = |line: usize| {
            let on: Vec<&Class> = classes.iter().filter(|(l, _)| *l == line).map(|(_, class)| class).collect();
            let pair = inner.iter().find(|(_, (lo, hi))| (*lo..=*hi).contains(&line));
            match on.as_slice() {
                _ if pair.is_some() => Class::Pair(pair.map_or(0, |(r, _)| *r)),
                [] if self.line_stmts.written.contains(&(old, at.0.clone(), line)) => Class::Own,
                [] => Class::Blank,
                _ if on.iter().any(|class| **class == Class::Own) => Class::Own,
                [first, ..] => (*first).clone(),
            }
        };
        // A plain comment line belongs to the code after it: above old code that moves, it joins
        // that run. Else a line with no token joins the run of the line before it.
        let raw: Vec<(usize, String, Class)> = span.into_iter().map(|(line, text)| (line, text.clone(), class_of(line))).collect();
        let next: Vec<Option<Class>> = raw
            .iter()
            .rev()
            .scan(None, |after: &mut Option<Class>, (_, _, class)| {
                if *class != Class::Blank {
                    *after = Some(class.clone());
                }
                Some(after.clone())
            })
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        let lined: Vec<Lined> = raw
            .into_iter()
            .zip(next)
            .scan(Class::Own, |last, ((line, text, class), next)| {
                let class = match (class, next) {
                    (Class::Blank, Some(next @ Class::Carried(..))) if !text.trim().is_empty() => next,
                    (Class::Blank, _) => last.clone(),
                    (class, _) => class,
                };
                *last = class.clone();
                Some((line, text, class))
            })
            .collect();
        let sign = if old { '-' } else { '+' };
        // A line that prints under a different statement leaves a note here.
        let others: BTreeMap<usize, usize> = lined
            .iter()
            .filter(|(_, _, class)| *class == Class::Own)
            .filter_map(|(line, _, _)| {
                let target = *self.line_stmts.target.get(&(old, at.0.clone(), *line))?;
                (Some(target) != self.at_stmt).then_some((*line, target))
            })
            .collect();
        let own: Vec<usize> = lined
            .iter()
            .filter(|(line, _, class)| *class == Class::Own && !others.contains_key(line))
            .map(|(line, _, _)| *line)
            .collect();
        if old {
            self.counts.removed += own.len();
        } else {
            self.counts.new += own.len();
        }
        let folds = self.fold.folds(old);
        let docs = if folds { self.doc_folds((at, old), &lined) } else { BTreeSet::new() };
        let visible: BTreeSet<usize> = own.iter().filter(|line| !docs.contains(line)).copied().collect();
        let keep = if folds && visible.len() > LIMIT {
            self.summary(at, old, &visible).difference(&docs).copied().collect()
        } else {
            visible
        };
        let runs = lined.chunk_by(|a, b| matches!((&a.2, &b.2), (Class::Carried(..), Class::Carried(..))) || (a.2 == b.2 && a.2 != Class::Blank));
        let shown: Vec<Line> = runs
            .flat_map(|run| match &run[0].2 {
                Class::Carried(word, file, _) => self.carried((run, &classes), (word, file), (at, old)),
                Class::Pair(r) => self.inner_pair(*r, old),
                _ => View::kept_lines(run, (&keep, &docs, &others), (sign, &at.0), self.fold.tail(old)),
            })
            .collect();
        if folds { self.fold_tables(shown, at, old) } else { shown }
    }

    /// The records of the pairs inside a new (or, for `old`, a removed) node that move and
    /// whose lines change (by an inner edit, or by new code on their lines), with no such pair
    /// around them inside the node.
    fn changed_inside(&self, (file, i): &At, old: bool) -> Vec<usize> {
        let pairs = self.review.pairs;
        let els = if old { &pairs.old_els[file] } else { &pairs.new_els[file] };
        let texts = |run: &[At], old: bool| {
            self.span(run, old)
                .into_iter()
                .map(|(_, text)| text.trim().to_string())
                .collect::<Vec<_>>()
        };
        let side = |r: usize| {
            let record = &pairs.records[r];
            let run = if old { &record.old } else { &record.new };
            run.first()
                .filter(|at| matches!(record.kind, Kind::Moved | Kind::Copied) && at.0 == *file)
        };
        let under = |k: usize, other: usize| std::iter::successors(els.list[k].parent, |p| els.list[*p].parent).any(|p| p == other);
        let found: Vec<(usize, usize)> = (0..pairs.records.len())
            .filter_map(|r| side(r).map(|at| (r, at.1)))
            .filter(|(r, k)| under(*k, *i) && texts(&pairs.records[*r].old, true) != texts(&pairs.records[*r].new, false))
            .collect();
        found
            .iter()
            .filter(|(_, k)| !found.iter().any(|(_, other)| under(*k, *other)))
            .map(|(r, _)| *r)
            .collect()
    }

    /// The lines of a pair inside a new or a removed node that moves and whose lines change: a
    /// note with its place on the other side, then its changed lines. When an element of its
    /// other side is a side of a different pair too (a part of an old statement moves out of
    /// it), that pair shows the lines of that side that it holds itself: the lines of the units
    /// inside it that move (the arms of a moved `match`) show here, one time.
    fn inner_pair(&mut self, r: usize, old: bool) -> Vec<Line> {
        let pairs = self.review.pairs;
        let record = &pairs.records[r];
        // The units inside the pair (a removed parameter of a moved function) show here too.
        if let Some(stmt) = self.at_stmt {
            self.own(r, stmt);
        }
        let (other, word, sign) = if old { (&record.new, "now at", '+') } else { (&record.old, "from", '-') };
        let sharing: Vec<usize> = (0..pairs.records.len())
            .filter(|k| {
                let each = &pairs.records[*k];
                let run = if old { &each.new } else { &each.old };
                *k != r && each.kind != Kind::Kept && run.iter().any(|at| other.contains(at))
            })
            .collect();
        let held = self.held_lines((&sharing, r), !old);
        let note = Line::Note(format!("… changed on the way, {word} {} …", self.place(other, !old)));
        let lines: Vec<Line> = self.diff(record);
        let drop = |line: &Line| match line {
            Line::Code(s, spot, _) => {
                *s == sign && (held.contains(&(spot.file.clone(), spot.line)) || self.covered.contains(&(!old, spot.file.clone(), spot.line)))
            }
            _ => false,
        };
        let dropped = lines.iter().filter(|line| drop(line)).count();
        if old {
            self.counts.changed.1 -= dropped;
        } else {
            self.counts.changed.0 -= dropped;
        }
        let kept: Vec<Line> = lines.into_iter().filter(|line| !drop(line)).collect();
        self.covered.extend(kept.iter().filter_map(|line| match line {
            Line::Code(s, spot, _) if *s == sign => Some((!old, spot.file.clone(), spot.line)),
            _ => None,
        }));
        let inside = self.moved_within(r);
        std::iter::once(note).chain(kept).chain(inside).collect()
    }

    /// The lines that the pairs `sharing` hold themselves on one side (`old`): the lines of
    /// their side, less the lines of the moved or copied units with a change whose side lies
    /// inside it, other than the pair `r` itself (an arm of a moved `match` that changes on the
    /// way shows its own lines; an unchanged unit shows in the note on the units kept inside).
    fn held_lines(&self, (sharing, r): (&[usize], usize), old: bool) -> BTreeSet<(String, usize)> {
        let pairs = self.review.pairs;
        let side = |record: &'_ crate::pairs::Record| if old { record.old.clone() } else { record.new.clone() };
        let lines = |run: &[At]| -> BTreeSet<(String, usize)> {
            self.span(run, old)
                .into_iter()
                .filter_map(|(line, _)| Some((run.first()?.0.clone(), line)))
                .collect()
        };
        sharing
            .iter()
            .flat_map(|k| {
                let outer = side(&pairs.records[*k]);
                let els = |file: &String| if old { &pairs.old_els[file] } else { &pairs.new_els[file] };
                let under = |(file, n): &At| {
                    outer.iter().any(|(ofile, o)| {
                        ofile == file && std::iter::successors(els(file).list[*n].parent, |p| els(file).list[*p].parent).any(|p| p == *o)
                    })
                };
                let moved: BTreeSet<(String, usize)> = pairs
                    .records
                    .iter()
                    .enumerate()
                    .filter(|(i, each)| *i != r && each.changed && matches!(each.kind, Kind::Moved | Kind::Copied))
                    .map(|(_, each)| side(each))
                    .filter(|run| run.first().is_some_and(under))
                    .flat_map(|run| lines(&run))
                    .collect();
                lines(&outer).difference(&moved).cloned().collect::<Vec<_>>()
            })
            .collect()
    }

    /// A note on the units inside pair `r` that move with it and keep each token (their chain
    /// of parent items changes): their count, their labels, and the count of their lines,
    /// which the view counts as moved.
    fn moved_within(&mut self, r: usize) -> Option<Line> {
        let pairs = self.review.pairs;
        let (file, top) = pairs.records[r].new.first()?;
        let els = &pairs.new_els[file];
        let under = |k: usize| std::iter::successors(els.list[k].parent, |p| els.list[*p].parent).any(|p| p == *top);
        let inside: Vec<&crate::pairs::Record> = pairs
            .records
            .iter()
            .filter(|each| each.kind == Kind::Moved && !each.changed)
            .filter(|each| each.new.first().is_some_and(|(f, k)| f == file && under(*k)))
            .collect();
        let count: usize = inside.iter().map(|each| self.span(&each.old, true).len()).sum();
        let mut labels: Vec<&str> = inside.iter().take(3).map(|each| els.list[each.new[0].1].label.as_str()).collect();
        if inside.len() > 3 {
            labels.push("…");
        }
        (!inside.is_empty()).then(|| {
            self.counts.moved += count;
            Line::Note(format!(
                "… kept inside: {} moved with it ({}), {count} {} …",
                inside.len(),
                labels.join(", "),
                View::lines_word(count)
            ))
        })
    }

    /// A run of old lines inside a new or a removed node: one line with its place, and the
    /// lines with a token of `CONTROL` when new code puts the run inside a new parent.
    fn carried(&mut self, (run, classes): (&[Lined], &[(usize, Class)]), (word, file): (&str, &str), (at, old): (&At, bool)) -> Vec<Line> {
        // The old lines of the tokens of the run; a comment line at the start of the run is the
        // comment above the old code, and a line with no token has no old line of its own.
        let lines: BTreeSet<usize> = run.iter().map(|(line, _, _)| *line).collect();
        let others: Vec<usize> = classes
            .iter()
            .filter(|(line, _)| lines.contains(line))
            .filter_map(|(_, class)| match class {
                Class::Carried(_, _, line) => Some(*line),
                _ => None,
            })
            .collect();
        let token_lines: BTreeSet<usize> = classes.iter().map(|(line, _)| *line).filter(|line| lines.contains(line)).collect();
        let above = run
            .iter()
            .take_while(|(line, text, _)| !token_lines.contains(line) && !text.trim().is_empty())
            .count();
        let (lo, hi) = (others.iter().min().copied().unwrap_or(0), others.iter().max().copied().unwrap_or(0));
        let lo = lo.saturating_sub(above);
        let parent = (!old).then(|| self.new_parent(&at.0, &lines)).flatten();
        let note = Line::Note(format!(
            "… {} {}, {word} {file}:{lo}-{hi}{} …",
            run.len(),
            View::lines_word(run.len()),
            parent.as_ref().map_or_else(String::new, |(note, _)| format!("; {note}"))
        ));
        if word.starts_with("moved") {
            self.counts.moved += run.len();
        }
        let control = parent.map_or_else(BTreeSet::new, |(_, shown)| shown);
        std::iter::once(note)
            .chain(
                run.iter()
                    .filter(|(line, _, _)| control.contains(line))
                    .map(|(line, text, _)| Line::code(' ', &at.0, *line, text.clone())),
            )
            .collect()
    }

    /// The lines of each doc text of more than `DOC_LIMIT` lines that the view does not show:
    /// each line after its first paragraph or after its first `DOC_LIMIT` lines.
    fn doc_folds(&self, ((file, i), old): (&At, bool), lined: &[Lined]) -> BTreeSet<usize> {
        let pairs = self.review.pairs;
        let src = if old { &pairs.map.old[file] } else { &pairs.map.new[file] };
        let el = &self.flags.els(old, file).list[*i];
        let texts = if src.lang == Lang::Rust {
            BTreeSet::new()
        } else {
            src.doc_lines((el.lo, el.hi))
        };
        let is_doc = |(line, text, class): &Lined| {
            let rust = src.lang == Lang::Rust && ["///", "//!"].iter().any(|mark| text.trim_start().starts_with(mark));
            *class == Class::Own && (rust || texts.contains(line))
        };
        lined
            .chunk_by(|a, b| is_doc(a) == is_doc(b))
            .filter(|run| is_doc(&run[0]) && run.len() > DOC_LIMIT)
            .flat_map(|run| {
                let end = run
                    .iter()
                    .position(|(_, text, _)| matches!(text.trim(), "///" | "//!" | "" | "*"))
                    .unwrap_or(DOC_LIMIT);
                run[end.min(DOC_LIMIT)..].iter().map(|(line, _, _)| *line)
            })
            .collect()
    }

    /// The lines of a run that the view keeps, with a note for each gap; `tail` ends the note.
    fn kept_lines(run: &[Lined], (keep, docs, others): Kept, (sign, file): (char, &str), tail: &str) -> Vec<Line> {
        run.chunk_by(|a, b| keep.contains(&a.0) == keep.contains(&b.0) && others.get(&a.0) == others.get(&b.0))
            .flat_map(|part| {
                if keep.contains(&part[0].0) {
                    return part.iter().map(|(line, text, _)| Line::code(sign, file, *line, text.clone())).collect();
                }
                if let Some(target) = others.get(&part[0].0) {
                    return vec![Line::Note(format!(
                        "… {} {} under [{target}] …",
                        part.len(),
                        View::lines_word(part.len())
                    ))];
                }
                let doc = if part.iter().all(|(line, _, _)| docs.contains(line)) {
                    "doc "
                } else {
                    ""
                };
                let removed = if tail.is_empty() { "" } else { "removed " };
                let note = format!("… {} more {removed}{doc}{}{tail}", part.len(), View::lines_word(part.len()));
                let spots = part.iter().map(|(line, _, _)| {
                    let spot = crate::viewlines::Spot {
                        file: file.to_string(),
                        line: *line,
                    };
                    (sign, spot)
                });
                vec![Line::Fold(note, spots.collect())]
            })
            .collect()
    }

    /// "line" for 1, else "lines".
    fn lines_word(count: usize) -> &'static str {
        if count == 1 { "line" } else { "lines" }
    }

    /// The lines that the view keeps of a node above the limit: its attributes and its head;
    /// each item directly inside it by the same limit (in full when its shown lines fit, else
    /// by this rule); with no item inside, its first `FIRST_LINES` lines; and each line with a
    /// token of `MARKS` outside its inner items. `shown` holds the lines that the view can show.
    fn summary(&self, at: &At, old: bool, shown: &BTreeSet<usize>) -> BTreeSet<usize> {
        let pairs = self.review.pairs;
        let (file, i) = at;
        let els = if old { &pairs.old_els[file] } else { &pairs.new_els[file] };
        let src = if old { &pairs.map.old[file] } else { &pairs.map.new[file] };
        let el = &els.list[*i];
        let line = |k: usize| src.tokens.line(src.tokens.toks[k].start);
        let (lo, hi) = self.flags.head(at, old);
        let head = line(els.list[*i].lo)..=line(hi.min(el.hi - 1)).min(line(lo) + 2);
        let is_item = |k: &usize| els.list[*k].node.as_ref().is_some_and(crate::source::Source::is_item);
        let items: Vec<usize> = (i + 1..els.list.len())
            .take_while(|k| els.list[*k].lo < el.hi)
            .filter(|k| is_item(k) && std::iter::successors(els.list[*k].parent, |p| els.list[*p].parent).find(is_item) == Some(*i))
            .collect();
        let inner = |k: usize| els.list[k].lo..els.list[k].hi;
        let marks = if src.lang == Lang::Rust { MARKS } else { SCRIPT_MARKS };
        let marked = (el.lo..el.hi)
            .filter(|k| !items.iter().any(|item| inner(*item).contains(k)))
            .filter(|k| marks.contains(&src.tokens.toks[*k].text.as_str()))
            .map(line);
        let first = items
            .is_empty()
            .then(|| shown.iter().copied().filter(|l| *l >= line(el.lo)).take(FIRST_LINES))
            .into_iter()
            .flatten();
        let parts = items.iter().flat_map(|k| {
            let range = line(els.list[*k].lo)..=line(els.list[*k].hi - 1);
            let own: BTreeSet<usize> = shown.iter().copied().filter(|l| range.contains(l)).collect();
            if own.len() > LIMIT {
                self.summary(&(file.clone(), *k), old, shown)
            } else {
                own
            }
        });
        head.chain(first).chain(marked).chain(parts).collect()
    }
}
