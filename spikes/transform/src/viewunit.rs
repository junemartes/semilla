//! The code under one unit of the review view (see the header of `review.rs`).

use std::collections::BTreeSet;
use std::fmt::Write as _;

use crate::intent::{Op, Stmt};
use crate::pairs::{At, Kind, Record};
use crate::review::View;
use crate::trace::{Carry, Prov};
use crate::viewlines::{Line, LineDiff};

/// The most lines of a new or a removed node that the view shows in full. A function of 40
/// lines fits one screen; a larger node is read by its parts, so the view gives the head of
/// each item in it and each line that a reviewer must not miss.
const LIMIT: usize = 40;

/// The most diff lines of a file that is not Rust.
const TEXT_LIMIT: usize = 80;

/// What a line of a new or a removed node holds.
#[derive(Clone, PartialEq, Eq)]
enum Class {
    /// Tokens that a statement writes or removes.
    Own,
    /// Only old tokens that a statement carries: the word, the other file, and its line.
    Carried(&'static str, String, usize),
    /// No token.
    Blank,
}

impl View<'_> {
    pub(crate) fn unit(&mut self, i: usize, stmt: usize, indent: usize) {
        let stmts = self.own(i, stmt);
        let pairs = self.review.pairs;
        let record = &pairs.records[i];
        let spans = [(true, &record.old), (false, &record.new)];
        let lines: BTreeSet<(bool, String, usize)> = spans
            .iter()
            .flat_map(|(old, run)| self.span(run, *old).into_iter().map(|(line, _)| (*old, run[0].0.clone(), line)))
            .collect();
        if lines.is_subset(&self.covered) {
            return;
        }
        self.covered.extend(lines);
        let pad = " ".repeat(indent);
        if stmts.len() > 1 {
            let list: Vec<String> = stmts.iter().map(|s| format!("[{s}]")).collect();
            let _ = writeln!(self.out, "{pad}by {}", list.join(", "));
        }
        self.files.extend(record.old.iter().chain(&record.new).map(|(file, _)| file.clone()));
        let last = self.last.take().filter(|_| stmts.len() == 1);
        let lines = match record.kind {
            Kind::Added | Kind::Removed => {
                let old = record.kind == Kind::Removed;
                let run = if old { &record.old } else { &record.new };
                let span = self.span(run, old);
                let (first, end) = (span.first().map_or(0, |line| line.0), span.last().map_or(0, |line| line.0));
                let next = last.is_some_and(|(s, kind, file, line)| s == stmt && kind == record.kind && file == run[0].0 && first <= line + 2);
                if !next {
                    let _ = writeln!(self.out, "{pad}{} {}", if old { '-' } else { '+' }, self.place(run, old));
                }
                self.last = Some((stmt, record.kind, run[0].0.clone(), end));
                self.full(&run[0], old)
            }
            Kind::Moved | Kind::Copied => {
                let word = if record.kind == Kind::Moved { "moved" } else { "copied" };
                let _ = writeln!(
                    self.out,
                    "{pad}{word} {} -> {}",
                    self.place(&record.old, true),
                    self.place(&record.new, false)
                );
                let count = self.span(&record.old, true).len();
                if record.kind == Kind::Moved {
                    self.counts.moved += count;
                } else {
                    self.counts.copied += count;
                }
                if record.changed { self.diff(record) } else { Vec::new() }
            }
            _ => {
                let _ = writeln!(self.out, "{pad}{}", self.pair_place(record));
                self.diff(record)
            }
        };
        Line::text(&lines, indent, &mut self.out);
        let flags = self.flags.of_record(record);
        for flag in flags {
            self.flag(stmt, flag, Some(indent));
        }
    }

    /// Adds a flag of a statement one time, and writes its line when `indent` is given.
    pub(crate) fn flag(&mut self, stmt: usize, flag: String, indent: Option<usize>) {
        if self.flagged.contains(&(stmt, flag.clone())) {
            return;
        }
        if let Some(indent) = indent {
            let _ = writeln!(self.out, "{}! {flag}", " ".repeat(indent));
            self.last = None;
        }
        self.flagged.push((stmt, flag));
    }

    /// `FILE:LINES PATH` of a run of elements of one side, by the path of the named items.
    pub(crate) fn place(&self, run: &[At], old: bool) -> String {
        let span = self.span(run, old);
        let (Some((lo, _)), Some((hi, _)), Some((file, i))) = (span.first(), span.last(), run.first()) else {
            return "-".to_string();
        };
        let lines = if lo == hi { lo.to_string() } else { format!("{lo}-{hi}") };
        format!("{file}:{lines} {}", self.flags.item_path((file, *i), old))
    }

    /// The two places of a pair: one path when the two sides have the same file and path.
    fn pair_place(&self, record: &Record) -> String {
        let (old, new) = (self.place(&record.old, true), self.place(&record.new, false));
        let split = |place: &str| -> (String, String, String) {
            let (at, path) = place.split_once(' ').unwrap_or((place, ""));
            let (file, lines) = at.rsplit_once(':').unwrap_or((at, ""));
            (file.to_string(), lines.to_string(), path.to_string())
        };
        let ((ofile, olines, opath), (nfile, nlines, npath)) = (split(&old), split(&new));
        if ofile == nfile && opath == npath {
            format!("{ofile}:{olines} -> {nlines} {npath}")
        } else {
            format!("{old} -> {new}")
        }
    }

    /// The lines of a run of elements of one side.
    fn span(&self, run: &[At], old: bool) -> Vec<(usize, String)> {
        let (Some((file, first)), Some((_, last))) = (run.first(), run.last()) else {
            return Vec::new();
        };
        let (els, src) = if old {
            (&self.review.pairs.old_els[file], &self.review.pairs.map.old[file])
        } else {
            (&self.review.pairs.new_els[file], &self.review.pairs.map.new[file])
        };
        let (a, b) = (&els.list[*first], &els.list[*last]);
        let (lo, hi) = (src.tokens.line(a.start), src.tokens.line(b.end - 1));
        let lines = &self.lines[&(old, file.clone())];
        (lo..=hi).filter_map(|line| Some((line, lines.get(line - 1)?.clone()))).collect()
    }

    /// The changed lines of a pair, a group, or a changed move or copy.
    fn diff(&mut self, record: &Record) -> Vec<Line> {
        let (old, new) = (self.span(&record.old, true), self.span(&record.new, false));
        let texts = |side: &[(usize, String)]| side.iter().map(|(_, text)| text.clone()).collect::<Vec<_>>();
        let (a, b) = (texts(&old), texts(&new));
        let hunks = LineDiff {
            old: (&a, old.first().map_or(1, |line| line.0)),
            new: (&b, new.first().map_or(1, |line| line.0)),
        }
        .hunks();
        self.counts.changed.0 += hunks.iter().filter(|line| line.is_change('-')).count();
        self.counts.changed.1 += hunks.iter().filter(|line| line.is_change('+')).count();
        hunks
    }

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
    fn full(&mut self, at: &At, old: bool) -> Vec<Line> {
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
        let lined: Vec<(usize, String, Class)> = span.into_iter().map(|(line, text)| (line, text, class_of(line))).collect();
        // A line with no token joins the run of the line before it.
        let lined: Vec<(usize, String, Class)> = lined
            .iter()
            .scan(Class::Own, |last, (line, text, class)| {
                if *class != Class::Blank {
                    *last = class.clone();
                }
                Some((*line, text.clone(), last.clone()))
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
        let keep = if own.len() > LIMIT {
            self.summary(at, old)
        } else {
            own.iter().copied().collect()
        };
        let runs =
            lined.chunk_by(|a, b| matches!((&a.2, &b.2), (Class::Carried(..), Class::Carried(..))) || (a.2 == Class::Own && b.2 == Class::Own));
        runs.flat_map(|run| match &run[0].2 {
            Class::Carried(word, file, _) => {
                let others: Vec<usize> = run
                    .iter()
                    .filter_map(|(_, _, class)| match class {
                        Class::Carried(_, _, line) => Some(*line),
                        _ => None,
                    })
                    .collect();
                let (lo, hi) = (others.iter().min().copied().unwrap_or(0), others.iter().max().copied().unwrap_or(0));
                vec![Line::Note(format!("… {} lines, {word} {file}:{lo}-{hi} …", run.len()))]
            }
            _ => View::kept_lines(run, &keep, sign),
        })
        .collect()
    }

    /// The lines of a run that the view keeps, with a note for each gap.
    fn kept_lines(run: &[(usize, String, Class)], keep: &BTreeSet<usize>, sign: char) -> Vec<Line> {
        run.chunk_by(|a, b| keep.contains(&a.0) == keep.contains(&b.0))
            .flat_map(|part| {
                if keep.contains(&part[0].0) {
                    part.iter().map(|(line, text, _)| Line::Code(sign, *line, text.clone())).collect()
                } else {
                    vec![Line::Note(format!("… {} more lines", part.len()))]
                }
            })
            .collect()
    }

    /// The lines that the view keeps of a node above the limit: its head, the head of each
    /// item inside it, each line with `unsafe` or `cfg`; with no item inside, its first lines.
    fn summary(&self, at: &At, old: bool) -> BTreeSet<usize> {
        let pairs = self.review.pairs;
        let (file, i) = at;
        let els = if old { &pairs.old_els[file] } else { &pairs.new_els[file] };
        let src = if old { &pairs.map.old[file] } else { &pairs.map.new[file] };
        let el = &els.list[*i];
        let line = |k: usize| src.tokens.line(src.tokens.toks[k].start);
        let head_lines = |k: usize| {
            let (lo, hi) = self.flags.head(&(file.clone(), k), old);
            let last = line(hi.min(els.list[k].hi - 1));
            (line(lo)..=last.min(line(lo) + 2)).collect::<Vec<_>>()
        };
        let items: Vec<usize> = (i + 1..els.list.len())
            .take_while(|k| els.list[*k].lo < el.hi)
            .filter(|k| els.list[*k].node.as_ref().is_some_and(crate::source::Source::is_item))
            .collect();
        let marked = (el.lo..el.hi).filter(|k| {
            let text = &src.tokens.toks[*k].text;
            text == "unsafe" || text == "cfg" || text == "cfg_attr"
        });
        let first = line(el.lo);
        let start = items.is_empty().then(|| first..first + LIMIT).into_iter().flatten();
        head_lines(*i)
            .into_iter()
            .chain(items.iter().flat_map(|k| head_lines(*k)))
            .chain(marked.map(line))
            .chain(start)
            .collect()
    }

    /// The other places of a statement with many units, with what its holes took and what it
    /// wrote where the places differ in it.
    pub(crate) fn sites(&mut self, units: &[usize], stmt: usize, indent: usize) {
        let pad = " ".repeat(indent);
        let rows: Vec<(String, String, String)> = units.iter().map(|i| self.site_row(*i, stmt)).collect();
        let differ = |pick: fn(&(String, String, String)) -> &String| rows.iter().map(pick).collect::<BTreeSet<_>>().len() > 1;
        let (took, wrote) = (differ(|row| &row.1), differ(|row| &row.2));
        let _ = writeln!(self.out, "{pad}and {} more places:", rows.len());
        let lines = rows.iter().fold(String::new(), |mut lines, (place, holes, made)| {
            let holes = if took && !holes.is_empty() {
                format!("  took {holes}")
            } else {
                String::new()
            };
            let made = if wrote && !made.is_empty() {
                format!("  wrote {made}")
            } else {
                String::new()
            };
            let _ = writeln!(lines, "{pad}  {place}{holes}{made}");
            lines
        });
        self.out.push_str(&lines);
    }

    /// One place of a statement with many units: its place, what its holes took, and what the
    /// statement wrote there. The unit counts as shown, and its flags go to the head.
    fn site_row(&mut self, i: usize, stmt: usize) -> (String, String, String) {
        self.own(i, stmt);
        let record = &self.review.pairs.records[i];
        self.files.extend(record.old.iter().chain(&record.new).map(|(file, _)| file.clone()));
        for flag in self.flags.of_record(record) {
            self.flag(stmt, flag, None);
        }
        (self.place(&record.old, true), self.took(record, stmt), self.wrote(record, stmt))
    }

    /// The texts of the holes of the edits of a statement in the old side of a unit.
    fn took(&self, record: &Record, stmt: usize) -> String {
        let Some((file, o)) = record.old.first() else {
            return String::new();
        };
        let el = &self.review.pairs.old_els[file].list[*o];
        let text = &self.review.pairs.map.old[file].tokens.text;
        let edits = self.review.pairs.map.edits.get(file).map_or(&[][..], Vec::as_slice);
        let holes: Vec<String> = edits
            .iter()
            .filter(|(start, end, s, _)| *s == stmt && *start < el.end && *end > el.start)
            .flat_map(|(_, _, _, holes)| {
                holes
                    .iter()
                    .map(|(a, b)| format!("`{}`", text[*a..*b].split_whitespace().collect::<Vec<_>>().join(" ")))
            })
            .collect();
        holes.join(", ")
    }

    /// The tokens that a statement writes in the new side of a unit.
    fn wrote(&self, record: &Record, stmt: usize) -> String {
        let Some((file, n)) = record.new.first() else {
            return String::new();
        };
        let el = &self.review.pairs.new_els[file].list[*n];
        let tokens = &self.review.pairs.map.new[file].tokens;
        let provs = &self.review.pairs.map.toks[file].0;
        let made: Vec<usize> = (el.lo..el.hi).filter(|k| provs[*k] == Prov::Made(stmt)).collect();
        let runs: Vec<String> = made
            .chunk_by(|a, b| a + 1 == *b)
            .map(|run| format!("`{}`", tokens.pretty(run[0], run[run.len() - 1] + 1)))
            .collect();
        runs.join(", ")
    }

    /// The diff of a file that is not Rust that a statement names.
    pub(crate) fn not_rust(&mut self, stmt: &Stmt, indent: usize) {
        let (Op::ChangeFile(path) | Op::RemoveFile(path) | Op::AddFile { path, .. }) = &stmt.op else {
            return;
        };
        let rust = self.review.pairs.map.old.contains_key(path) || self.review.pairs.map.new.contains_key(path);
        if rust {
            return;
        }
        self.files.insert(path.clone());
        let empty = Vec::new();
        let a = self.lines.get(&(true, path.clone())).unwrap_or(&empty);
        let b = self.lines.get(&(false, path.clone())).unwrap_or(&empty);
        let hunks = LineDiff { old: (a, 1), new: (b, 1) }.hunks();
        self.counts.changed.0 += hunks.iter().filter(|line| line.is_change('-')).count();
        self.counts.changed.1 += hunks.iter().filter(|line| line.is_change('+')).count();
        let more = hunks.len().saturating_sub(TEXT_LIMIT);
        let _ = writeln!(self.out, "{}{path}", " ".repeat(indent));
        Line::text(&hunks[..hunks.len() - more], indent, &mut self.out);
        if more > 0 {
            let _ = writeln!(self.out, "{}       … {more} more lines of the diff", " ".repeat(indent));
        }
    }
}
