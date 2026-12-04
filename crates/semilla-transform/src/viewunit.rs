//! The code under one unit of the review view (see the header of `review.rs`): a changed
//! pair, a group, the places of a statement with many units, and a file that is not Rust.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use crate::intent::{Op, Stmt};
use crate::pairs::{At, Kind, Record};
use crate::review::View;
use crate::trace::Prov;
use crate::viewlines::{Line, LineDiff, Spot};

impl View<'_> {
    /// Writes unit `i` under statement `stmt`; false when its lines show already.
    pub(crate) fn unit(&mut self, i: usize, stmt: usize, indent: usize) -> bool {
        let stmts = self.own(i, stmt);
        self.at_stmt = Some(stmt);
        let pairs = self.review.pairs;
        let record = &pairs.records[i];
        let spans = [(true, &record.old), (false, &record.new)];
        let lines: BTreeSet<(bool, String, usize)> = spans
            .iter()
            .flat_map(|(old, run)| self.span(run, *old).into_iter().map(|(line, _)| (*old, run[0].0.clone(), line)))
            .collect();
        if lines.is_subset(&self.covered) {
            return false;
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
            Kind::Moved | Kind::Copied => self.moved(record, stmt, &pad),
            _ => {
                let _ = writeln!(self.out, "{pad}{}", self.pair_place(record));
                self.diff(record)
            }
        };
        self.write(&lines, indent);
        let children = self.carried_children(record);
        self.carried_units(&children, stmt, indent);
        if let Some(flag) = self.flags.of_record(record) {
            self.flag(stmt, flag, Some(indent));
        }
        true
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
    pub(crate) fn span(&self, run: &[At], old: bool) -> Vec<(usize, String)> {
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
    pub(crate) fn diff(&mut self, record: &Record) -> Vec<Line> {
        let pairs = self.review.pairs;
        let carried = self.child_lines(&self.carried_children(record));
        let (old, new) = (self.span(&record.old, true), self.span(&record.new, false));
        let texts = |side: &[(usize, String)]| side.iter().map(|(_, text)| text.clone()).collect::<Vec<_>>();
        let (a, b) = (texts(&old), texts(&new));
        let file = |run: &[At]| run.first().map_or(String::new(), |at| at.0.clone());
        let (ofile, nfile) = (file(&record.old), file(&record.new));
        let hunks = LineDiff {
            old: (&a, old.first().map_or(1, |line| line.0)),
            new: (&b, new.first().map_or(1, |line| line.0)),
            files: (&ofile, &nfile),
        }
        .hunks_by(|ol, nl| {
            let changed = &self.changed_lines;
            pairs.same_line((&ofile, ol), (&nfile, nl))
                && !changed.contains(&(true, ofile.clone(), ol))
                && !changed.contains(&(false, nfile.clone(), nl))
        });
        // The lines of a moved unit that a different place holds print with that unit, and an
        // empty line between such units is layout.
        let carried_in = |sign: char, spot: &Spot, text: &str| {
            carried.contains(&(sign == '-', spot.file.clone(), spot.line)) || (!carried.is_empty() && sign != ' ' && text.trim().is_empty())
        };
        // A line with no token that is no line of the text diff of its file stays at its line:
        // the view prints no sign on it.
        let kept = |sign: char, spot: &Spot| {
            let line = (sign == '-', spot.file.clone(), spot.line);
            sign != ' ' && pairs.no_tokens(line.0, &line.1, line.2) && !self.diffed.contains(&line)
        };
        let hunks = hunks
            .into_iter()
            .filter(|line| !matches!(line, Line::Code(sign, spot, text) if carried_in(*sign, spot, text) || kept(*sign, spot)))
            .collect();
        let hunks = self.once(hunks);
        self.counts.changed.0 += hunks.iter().filter(|line| line.is_change('-')).count();
        self.counts.changed.1 += hunks.iter().filter(|line| line.is_change('+')).count();
        self.fold_pair_tables(hunks, record)
    }

    /// The lines of a diff with each changed line that the view shows already left out: an old
    /// line goes, a new line stays as a kept line, so each changed line shows one time.
    pub(crate) fn once(&self, hunks: Vec<Line>) -> Vec<Line> {
        let shown: BTreeSet<(char, &Spot)> = self.signed.iter().map(|(sign, spot)| (*sign, spot)).collect();
        hunks
            .into_iter()
            .filter_map(|line| match line {
                Line::Code(sign, spot, text) if sign != ' ' && shown.contains(&(sign, &spot)) => (sign == '+').then_some(Line::Code(' ', spot, text)),
                other => Some(other),
            })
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
    /// statement wrote there. The unit counts as shown, its changed lines count as lines of the
    /// row, and its flags go to the head.
    fn site_row(&mut self, i: usize, stmt: usize) -> (String, String, String) {
        self.own(i, stmt);
        let record = &self.review.pairs.records[i];
        let lines = self.diff(record);
        let signed = lines.iter().flat_map(Line::signed).map(|(sign, spot)| (sign, spot.clone()));
        self.signed.extend(signed);
        self.files.extend(record.old.iter().chain(&record.new).map(|(file, _)| file.clone()));
        if let Some(flag) = self.flags.of_record(record) {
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
        let (path, to) = match &stmt.op {
            Op::ChangeFile(path) | Op::ModeFile(path) | Op::RemoveFile(path) | Op::AddFile { path, .. } => (path, path),
            Op::MoveFile { from, to, changed: true, .. } => (from, to),
            _ => return,
        };
        let rust = self.review.pairs.map.old.contains_key(path) || self.review.pairs.map.new.contains_key(path);
        if rust {
            return;
        }
        self.files.insert(path.clone());
        let empty = Vec::new();
        let a = self.lines.get(&(true, path.clone())).unwrap_or(&empty);
        let b = self.lines.get(&(false, to.clone())).unwrap_or(&empty);
        let hunks = LineDiff {
            old: (a, 1),
            new: (b, 1),
            files: (path, to),
        }
        .hunks();
        self.counts.changed.0 += hunks.iter().filter(|line| line.is_change('-')).count();
        self.counts.changed.1 += hunks.iter().filter(|line| line.is_change('+')).count();
        let _ = writeln!(self.out, "{}{path}", " ".repeat(indent));
        self.write(&hunks, indent);
    }
}
