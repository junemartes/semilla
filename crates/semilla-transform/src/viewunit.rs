//! The code under one unit of the review view (see the header of `review.rs`): a changed
//! pair, a group, the places of a statement with many units, and a file that is not Rust.

use std::collections::BTreeSet;

use crate::intent::{Op, Stmt};
use crate::pairs::{At, Kind, Record};
use crate::review::View;
use crate::viewdata::{PlaceKind, ReviewPlace};
use crate::viewlines::{Line, LineDiff, Spot};

impl View<'_> {
    /// Writes unit `i` under statement `stmt`; false when its lines show already. A unit that
    /// a different statement shows already (a part) prints only the lines of `stmt`, under its
    /// place.
    pub(crate) fn unit(&mut self, i: usize, stmt: usize, indent: usize) -> bool {
        let part = self.owner.get(&i).is_some_and(|owner| *owner != stmt);
        let stmts = self.own(i, stmt);
        self.at_stmt = Some(stmt);
        let pairs = self.review.pairs;
        let record = &pairs.records[i];
        let spans = [(true, &record.old), (false, &record.new)];
        let lines: Vec<(bool, String, usize)> = spans
            .iter()
            .flat_map(|(old, run)| self.span(run, *old).into_iter().map(|(line, _)| (*old, run[0].0.clone(), line)))
            .collect();
        if !self.uncovered(&lines, stmt) {
            return false;
        }
        let lines_of_unit = lines;
        self.files.extend(record.old.iter().chain(&record.new).map(|(file, _)| file.clone()));
        let last = self.last.take().filter(|_| stmts.len() == 1);
        let lines = match record.kind {
            Kind::Added | Kind::Removed if part => {
                let old = record.kind == Kind::Removed;
                let run = if old { &record.old } else { &record.new };
                self.side_place(run, old, indent);
                self.own_lines(run, old, stmt)
            }
            Kind::Added | Kind::Removed => {
                let old = record.kind == Kind::Removed;
                let run = if old { &record.old } else { &record.new };
                let span = self.span(run, old);
                let (first, end) = (span.first().map_or(0, |line| line.0), span.last().map_or(0, |line| line.0));
                let next = last
                    .as_ref()
                    .is_some_and(|(s, kind, file, line)| *s == stmt && *kind == record.kind && *file == run[0].0 && first <= line + 2);
                if !next {
                    self.side_place(run, old, indent);
                }
                let gap = last.filter(|_| next && !old).map_or(0..0, |(.., line)| line + 1..first);
                self.last = Some((stmt, record.kind, run[0].0.clone(), end));
                // A line that the view printed already prints one time.
                let full: Vec<Line> = self.gap_lines(&run[0].0, gap).into_iter().chain(self.full(&run[0], old)).collect();
                let sign = if old { '-' } else { '+' };
                let count = |lines: &[Line]| lines.iter().filter(|line| line.is_change(sign)).count();
                let before = count(&full);
                let lines = self.once(full);
                let again = before - count(&lines);
                let counted = if old { &mut self.counts.removed } else { &mut self.counts.new };
                *counted -= again;
                lines
            }
            Kind::Moved | Kind::Copied if !part => self.moved(record, stmt, indent),
            _ => {
                let lines = self.diff(record);
                self.same_site(record, stmt, lines, indent)
            }
        };
        self.write(&lines, indent);
        self.cover(lines_of_unit, stmt);
        let children = self.carried_children(record);
        self.carried_units(&children, stmt, indent);
        for flag in self.flags.moved_cfgs(record) {
            self.flag(stmt, flag, Some(indent));
        }
        if let Some(flag) = self.flags.of_record(record) {
            self.flag(stmt, flag, Some(indent));
        }
        true
    }

    /// The place line of a pair or a group, and its lines. A place of a statement whose changed
    /// lines are equal token for token to those of an earlier place of the statement prints its
    /// place and a note in place of the lines; the note counts them.
    fn same_site(&mut self, record: &Record, stmt: usize, lines: Vec<Line>, indent: usize) -> Vec<Line> {
        let place = self.pair_place(record, PlaceKind::Changed);
        let text = place.text();
        let key: Vec<(char, String)> = lines
            .iter()
            .filter_map(|line| match line {
                Line::Code(sign, _, text) if *sign != ' ' => Some((*sign, text.split_whitespace().collect::<Vec<_>>().join(" "))),
                _ => None,
            })
            .collect();
        let first = (!key.is_empty()).then(|| self.sites.get(&(stmt, key.clone())).cloned()).flatten();
        let Some(first) = first else {
            self.out.place(indent, place);
            if !key.is_empty() {
                self.sites.insert((stmt, key), text.split(' ').next().unwrap_or_default().to_string());
            }
            return lines;
        };
        self.out.place(indent, place);
        let spots = lines.iter().flat_map(Line::signed).map(|(sign, spot)| (sign, spot.clone())).collect();
        vec![Line::Same(format!("… the same changed lines as {first} …"), spots)]
    }

    /// Fill the gap between two new nodes with the lines this statement owns. A line with
    /// another owner prints when the view reaches that statement.
    fn gap_lines(&mut self, file: &str, gap: std::ops::Range<usize>) -> Vec<Line> {
        let texts = self.lines.get(&(false, file.to_string()));
        let lines: Vec<Line> = gap
            .filter(|line| self.line_stmts.mine(&(false, file.to_string(), *line), self.at_stmt))
            .filter_map(|line| Some(Line::code('+', file, line, texts?.get(line - 1)?.clone())))
            .collect();
        self.counts.new += lines.len();
        lines
    }

    /// The lines of new or removed code that an earlier statement shows and that print under
    /// statement `stmt`, with at most 2 kept lines around each.
    fn own_lines(&mut self, run: &[At], old: bool, stmt: usize) -> Vec<Line> {
        let sign = if old { '-' } else { '+' };
        let file = run.first().map_or(String::new(), |at| at.0.clone());
        let printed: BTreeSet<(char, &Spot)> = self.signed.iter().map(|(sign, spot)| (*sign, spot)).collect();
        let lines: Vec<Line> = self
            .span(run, old)
            .into_iter()
            .map(|(line, text)| {
                let spot = Spot { file: file.clone(), line };
                let own = self.line_stmts.target.get(&(old, file.clone(), line)) == Some(&stmt) && !printed.contains(&(sign, &spot));
                Line::Code(if own { sign } else { ' ' }, spot, text)
            })
            .collect();
        let count = lines.iter().filter(|line| line.is_change(sign)).count();
        let counted = if old { &mut self.counts.removed } else { &mut self.counts.new };
        *counted += count;
        Line::trim(&lines)
    }

    /// True if a line of `lines` that prints under statement `stmt` (or that has no target) is
    /// not covered yet: a line that prints under a different statement does not count, as that
    /// statement shows it.
    pub(crate) fn uncovered(&self, lines: &[(bool, String, usize)], stmt: usize) -> bool {
        lines
            .iter()
            .any(|line| self.line_stmts.mine(line, Some(stmt)) && !self.covered.contains(line))
    }

    /// Covers the lines of a unit that the view showed under statement `stmt`: each line that
    /// prints under it or has no target, and each line that the view printed with a sign.
    pub(crate) fn cover(&mut self, lines: Vec<(bool, String, usize)>, stmt: usize) {
        let printed: BTreeSet<(char, &Spot)> = self.signed.iter().map(|(sign, spot)| (*sign, spot)).collect();
        let shown: Vec<(bool, String, usize)> = lines
            .into_iter()
            .filter(|line| {
                let spot = Spot {
                    file: line.1.clone(),
                    line: line.2,
                };
                self.line_stmts.mine(line, Some(stmt)) || printed.contains(&(if line.0 { '-' } else { '+' }, &spot))
            })
            .collect();
        self.covered.extend(shown);
    }

    /// Adds a flag of a statement one time, and writes its line when `indent` is given.
    pub(crate) fn flag(&mut self, stmt: usize, flag: String, indent: Option<usize>) {
        if self.flagged.contains(&(stmt, flag.clone())) {
            return;
        }
        if let Some(indent) = indent {
            self.out.line(indent, crate::viewdata::ReviewLine::Flag(flag.clone()));
            self.last = None;
        }
        self.flagged.push((stmt, flag));
    }

    /// Keep the coordinates together with the label. A folded block may have no code lines.
    fn site(&self, run: &[At], old: bool) -> (String, Option<semilla_core::treejudge::Lines>) {
        let span = self.span(run, old);
        let (Some((lo, _)), Some((hi, _)), Some((file, i))) = (span.first(), span.last(), run.first()) else {
            return ("-".to_string(), None);
        };
        let lines = if lo == hi { lo.to_string() } else { format!("{lo}-{hi}") };
        let label = format!("{file}:{lines} {}", self.flags.item_path((file, *i), old));
        let site = semilla_core::treejudge::Lines {
            old,
            file: file.clone(),
            first: *lo,
            last: *hi,
        };
        (label, Some(site))
    }

    pub(crate) fn place(&self, run: &[At], old: bool) -> String {
        self.site(run, old).0
    }

    pub(crate) fn pair_place(&self, record: &Record, kind: PlaceKind) -> ReviewPlace {
        let (old, before) = self.site(&record.old, true);
        let (new, after) = self.site(&record.new, false);
        ReviewPlace {
            kind,
            old: Some(old),
            new: Some(new),
            sites: before.into_iter().chain(after).collect(),
        }
    }

    /// Writes the place line of new (`+`) or removed (`-`) code.
    pub(crate) fn side_place(&mut self, run: &[At], old: bool, indent: usize) {
        let (label, site) = self.site(run, old);
        let mut place = ReviewPlace::side(label, old);
        place.sites.extend(site);
        self.out.place(indent, place);
    }

    /// The lines of a run of elements of one side.
    pub(crate) fn span(&self, run: &[At], old: bool) -> Vec<(usize, String)> {
        let lines = crate::viewstmts::LineStmts::run_lines(self.review.pairs, run, old);
        let Some((file, _)) = lines.first() else {
            return Vec::new();
        };
        let texts = &self.lines[&(old, file.clone())];
        lines
            .into_iter()
            .filter_map(|(_, line)| Some((line, texts.get(line - 1)?.clone())))
            .collect()
    }

    /// The changed lines of a pair, a group, or a changed move or copy.
    pub(crate) fn diff(&mut self, record: &Record) -> Vec<Line> {
        let pairs = self.review.pairs;
        let carried = self.whole_child_lines(&self.carried_children(record));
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
        let hunks = self.across(record, hunks);
        let hunks = self.mine(hunks);
        let hunks = Line::no_lone_blanks(&self.once(hunks));
        self.counts.changed.0 += hunks.iter().filter(|line| line.is_change('-')).count();
        self.counts.changed.1 += hunks.iter().filter(|line| line.is_change('+')).count();
        self.fold_pair_tables(hunks, record)
    }

    /// The lines of a diff with each changed line that prints under a different statement left
    /// out: an old line goes, a new line stays as a kept line. The kept lines far from the lines
    /// that are left go.
    fn mine(&self, hunks: Vec<Line>) -> Vec<Line> {
        let other = |sign: char, spot: &Spot| sign != ' ' && !self.line_stmts.mine(&(sign == '-', spot.file.clone(), spot.line), self.at_stmt);
        if !hunks.iter().any(|line| matches!(line, Line::Code(sign, spot, _) if other(*sign, spot))) {
            return hunks;
        }
        let lines: Vec<Line> = hunks
            .into_iter()
            .filter_map(|line| match line {
                Line::Code(sign, spot, text) if other(sign, &spot) => (sign == '+').then_some(Line::Code(' ', spot, text)),
                line => Some(line),
            })
            .collect();
        Line::trim(&lines)
    }

    /// The changed lines of a unit that an earlier statement shows and that print under
    /// statement `stmt` and that the view did not print yet: the unit, and the units with a side
    /// inside it with such lines, the inner ones first, each with its place; false when none
    /// prints.
    pub(crate) fn part(&mut self, i: usize, stmt: usize, indent: usize) -> bool {
        let wanted = |view: &View, r: usize| -> Vec<(bool, String, usize)> {
            let record = &view.review.pairs.records[r];
            let spans = [(true, &record.old), (false, &record.new)];
            let printed: BTreeSet<(char, &Spot)> = view.signed.iter().map(|(sign, spot)| (*sign, spot)).collect();
            spans
                .iter()
                .flat_map(|(old, run)| view.span(run, *old).into_iter().map(|(line, _)| (*old, run[0].0.clone(), line)))
                .filter(|line| view.line_stmts.target.get(line) == Some(&stmt))
                .filter(|line| {
                    let spot = Spot {
                        file: line.1.clone(),
                        line: line.2,
                    };
                    !printed.contains(&(if line.0 { '-' } else { '+' }, &spot))
                })
                .collect()
        };
        let found: Vec<usize> = std::iter::once(i)
            .chain(self.plan.touching(i))
            .filter(|r| self.plan.stmts[*r].is_some() && !wanted(self, *r).is_empty())
            .collect();
        // A unit inside a different unit of the list comes first.
        let mut found: Vec<(usize, usize)> = found
            .iter()
            .map(|r| (self.plan.touching(*r).iter().filter(|j| found.contains(j)).count(), *r))
            .collect();
        found.sort_unstable();
        found
            .into_iter()
            .filter(|(_, r)| !wanted(self, *r).is_empty() && self.unit(*r, stmt, indent))
            .count()
            > 0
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

    /// The diff of a file that is not Rust that a statement names.
    pub(crate) fn not_rust(&mut self, stmt: &Stmt, indent: usize) {
        let (path, to) = match &stmt.op {
            Op::BulkText { .. } | Op::FileText { .. } | Op::TomlKey { .. } => return self.data_lines(stmt, indent),
            Op::ModeFile(path) => {
                let moved = &self.review.pairs.renames;
                let to = moved.get(path).unwrap_or(path);
                let from = crate::datalines::DataView::old_path(moved, to);
                self.files.insert(from.to_owned());
                let link = |mode: Option<&crate::modes::Mode>| matches!(mode, Some(crate::modes::Mode::Link(_)));
                if link(self.review.old.modes.get(from)) != link(self.review.new.modes.get(to)) && !self.review.pairs.data_lines.contains_key(to) {
                    self.data_diff(from, to, indent);
                }
                return;
            }
            Op::ChangeFile(path) | Op::RemoveFile(path) | Op::AddFile { path, .. } => (path, path),
            Op::MoveFile { from, to, changed: true, .. } => (from, to),
            _ => return,
        };
        self.data_diff(path, to, indent);
    }

    fn data_diff(&mut self, path: &str, to: &str, indent: usize) {
        let rust = self.review.pairs.map.old.contains_key(path) || self.review.pairs.map.new.contains_key(path);
        if rust {
            return;
        }
        self.files.insert(path.to_owned());
        let empty = Vec::new();
        let a = self.lines.get(&(true, path.to_owned())).unwrap_or(&empty);
        let b = self.lines.get(&(false, to.to_owned())).unwrap_or(&empty);
        let hunks = LineDiff {
            old: (a, 1),
            new: (b, 1),
            files: (path, to),
        }
        .hunks();
        self.write_data(path, &hunks, indent);
    }

    pub(crate) fn write_data(&mut self, path: &str, hunks: &[Line], indent: usize) {
        self.counts.changed.0 += hunks.iter().filter(|line| line.is_change('-')).count();
        self.counts.changed.1 += hunks.iter().filter(|line| line.is_change('+')).count();
        let place = ReviewPlace {
            kind: PlaceKind::File,
            sites: Vec::new(),
            old: None,
            new: Some(path.to_owned()),
        };
        self.out.place(indent, place);
        self.write(hunks, indent);
    }
}
