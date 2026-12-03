//! The lines of a new or a removed node in the review view (see the header of `review.rs`).
//!
//! - A doc text of more than `DOC_LIMIT` lines shows its first paragraph (at most
//!   `DOC_LIMIT` lines) and one line "… N more doc lines" for the rest.
//! - The other lines show in full up to `LIMIT` lines. The limit applies to each item by
//!   itself. Above the limit: the attributes and the head of the node; each item directly
//!   inside it by the same rule (in full when it fits the limit); with no item inside, its
//!   first `FIRST_LINES` lines; and each line with a token of `MARKS`.
//! - Old code inside the node (a wrap, an extract, a move with new code around it) is one
//!   line "… N lines, moved from …". When the new code puts it inside a new loop, closure, or
//!   function, each line of it with a token of `CONTROL` shows too (see `viewmove.rs`).
//! - A table of literals is one line (see `viewtable.rs`).

use std::collections::BTreeSet;

use crate::pairs::At;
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

/// What a line of a new or a removed node holds.
#[derive(Clone, PartialEq, Eq)]
pub(crate) enum Class {
    /// Tokens that a statement writes or removes.
    Own,
    /// Only old tokens that a statement carries: the word, the other file, and its line.
    Carried(&'static str, String, usize),
    /// No token.
    Blank,
}

/// One line of a node: its number, its text, and its class.
type Lined = (usize, String, Class);

impl View<'_> {
    /// The class of each token line of a node of one side.
    fn classes(&self, (file, i): &At, old: bool) -> Vec<(usize, Class)> {
        let pairs = self.review.pairs;
        let els = if old { &pairs.old_els[file] } else { &pairs.new_els[file] };
        let src = if old { &pairs.map.old[file] } else { &pairs.map.new[file] };
        let el = &els.list[*i];
        let class = |k: usize| -> Option<Class> {
            if old {
                if pairs.map.deleters[file].0[k].is_some() {
                    return Some(Class::Own);
                }
                let (nfile, tok) = pairs.map.images[file].0[k].as_ref()?;
                let carry = match pairs.map.toks[nfile].0[*tok] {
                    Prov::Old { carry: Carry::Copy(_), .. } => "copied to",
                    Prov::Old { carry: Carry::Move(_), .. } => "moved to",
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
            .filter_map(|k| Some((src.tokens.line(src.tokens.toks[k].start), class(k)?)))
            .collect()
    }

    /// The lines of a new or a removed node, with the old code in it as one line.
    pub(crate) fn full(&mut self, at: &At, old: bool) -> Vec<Line> {
        let span = self.span(std::slice::from_ref(at), old);
        let classes = self.classes(at, old);
        let class_of = |line: usize| {
            let on: Vec<&Class> = classes.iter().filter(|(l, _)| *l == line).map(|(_, class)| class).collect();
            match on.as_slice() {
                [] => Class::Blank,
                _ if on.iter().any(|class| **class == Class::Own) => Class::Own,
                [first, ..] => (*first).clone(),
            }
        };
        // A line with no token joins the run of the line before it.
        let lined: Vec<Lined> = span
            .into_iter()
            .scan(Class::Own, |last, (line, text)| {
                let class = class_of(line);
                if class != Class::Blank {
                    *last = class;
                }
                Some((line, text, last.clone()))
            })
            .collect();
        let sign = if old { '-' } else { '+' };
        let own: Vec<usize> = lined
            .iter()
            .filter(|(_, _, class)| *class == Class::Own)
            .map(|(line, _, _)| *line)
            .collect();
        if old {
            self.counts.removed += own.len();
        } else {
            self.counts.new += own.len();
        }
        let docs = View::doc_folds(&lined);
        let visible: BTreeSet<usize> = own.iter().filter(|line| !docs.contains(line)).copied().collect();
        let keep = if visible.len() > LIMIT {
            self.summary(at, old, &visible).difference(&docs).copied().collect()
        } else {
            visible
        };
        let runs =
            lined.chunk_by(|a, b| matches!((&a.2, &b.2), (Class::Carried(..), Class::Carried(..))) || (a.2 == Class::Own && b.2 == Class::Own));
        let shown: Vec<Line> = runs
            .flat_map(|run| match &run[0].2 {
                Class::Carried(word, file, _) => self.carried(run, (word, file), (at, old)),
                _ => View::kept_lines(run, &keep, &docs, sign),
            })
            .collect();
        self.fold_tables(shown, at, old)
    }

    /// A run of old lines inside a new or a removed node: one line with its place, and the
    /// lines with a token of `CONTROL` when new code puts the run inside a new parent.
    fn carried(&self, run: &[Lined], (word, file): (&str, &str), (at, old): (&At, bool)) -> Vec<Line> {
        let others: Vec<usize> = run
            .iter()
            .filter_map(|(_, _, class)| match class {
                Class::Carried(_, _, line) => Some(*line),
                _ => None,
            })
            .collect();
        let (lo, hi) = (others.iter().min().copied().unwrap_or(0), others.iter().max().copied().unwrap_or(0));
        let lines: BTreeSet<usize> = run.iter().map(|(line, _, _)| *line).collect();
        let parent = (!old).then(|| self.new_parent(&at.0, &lines)).flatten();
        let note = Line::Note(format!(
            "… {} {}, {word} {file}:{lo}-{hi}{} …",
            run.len(),
            View::lines_word(run.len()),
            parent.as_ref().map_or_else(String::new, |(note, _)| format!("; {note}"))
        ));
        let control = parent.map_or_else(BTreeSet::new, |(_, shown)| shown);
        std::iter::once(note)
            .chain(
                run.iter()
                    .filter(|(line, _, _)| control.contains(line))
                    .map(|(line, text, _)| Line::Code(' ', *line, text.clone())),
            )
            .collect()
    }

    /// The lines of each doc text of more than `DOC_LIMIT` lines that the view does not show:
    /// each line after its first paragraph or after its first `DOC_LIMIT` lines.
    fn doc_folds(lined: &[Lined]) -> BTreeSet<usize> {
        let is_doc =
            |(_, text, class): &Lined| *class == Class::Own && (text.trim_start().starts_with("///") || text.trim_start().starts_with("//!"));
        lined
            .chunk_by(|a, b| is_doc(a) == is_doc(b))
            .filter(|run| is_doc(&run[0]) && run.len() > DOC_LIMIT)
            .flat_map(|run| {
                let end = run
                    .iter()
                    .position(|(_, text, _)| matches!(text.trim(), "///" | "//!"))
                    .unwrap_or(DOC_LIMIT);
                run[end.min(DOC_LIMIT)..].iter().map(|(line, _, _)| *line)
            })
            .collect()
    }

    /// The lines of a run that the view keeps, with a note for each gap.
    fn kept_lines(run: &[Lined], keep: &BTreeSet<usize>, docs: &BTreeSet<usize>, sign: char) -> Vec<Line> {
        run.chunk_by(|a, b| keep.contains(&a.0) == keep.contains(&b.0))
            .flat_map(|part| {
                if keep.contains(&part[0].0) {
                    part.iter().map(|(line, text, _)| Line::Code(sign, *line, text.clone())).collect()
                } else if part.iter().all(|(line, _, _)| docs.contains(line)) {
                    vec![Line::Note(format!("… {} more doc {}", part.len(), View::lines_word(part.len())))]
                } else {
                    vec![Line::Note(format!("… {} more {}", part.len(), View::lines_word(part.len())))]
                }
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
        let marked = (el.lo..el.hi)
            .filter(|k| !items.iter().any(|item| inner(*item).contains(k)))
            .filter(|k| MARKS.contains(&src.tokens.toks[*k].text.as_str()))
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
