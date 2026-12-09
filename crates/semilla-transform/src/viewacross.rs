//! The lines of a pair that a move or a copy carries across the border of the pair.
//!
//! - A line of a side of a changed pair moves across the pair when each token of the line is
//!   carried by one `move` or `copy` statement to a place outside the other side of the pair
//!   (an old line), or comes from a place outside the other side of the pair (a new line).
//! - Such a line is moved code, not removed or new code: the diff of the pair leaves it out and
//!   prints one note for each carrier statement and direction, with the other place of the
//!   lines: `… 4 lines, moved to FILE:LINES under [S] …`. The statement that carries the lines
//!   shows them at its own place.
//! - A moved or a copied unit of a statement that a different statement shows (a new function
//!   that holds the moved code) prints again under the statement that moves it: its place
//!   `moved OLD -> NEW` and its lines by the rules of a moved unit. The head counts it one time.

use std::collections::BTreeMap;

use crate::pairs::{At, Kind, Record};
use crate::review::View;
use crate::trace::Prov;
use crate::viewlines::{Line, Spot};

/// The other side of a line that moves across a pair: the carrier statement, true for an old
/// line, and the file and the line on the other side.
type Across = (usize, bool, String, usize);

/// A line of a diff with its other side when it moves across the pair.
type Tagged = (Line, Option<Across>);

impl View<'_> {
    /// The lines of `hunks` that move across the pair `record`, left out, and one note for
    /// each carrier statement and direction at the end.
    pub(crate) fn across(&self, record: &Record, hunks: Vec<Line>) -> Vec<Line> {
        let (kept, moved): (Vec<Tagged>, Vec<Tagged>) = hunks
            .into_iter()
            .map(|line| {
                let across = match &line {
                    Line::Code(sign, spot, _) if *sign != ' ' => self.line_across(record, *sign == '-', spot),
                    _ => None,
                };
                (line, across)
            })
            .partition(|(_, across)| across.is_none());
        if moved.is_empty() {
            return kept.into_iter().map(|(line, _)| line).collect();
        }
        let groups = moved.into_iter().filter_map(|(_, across)| across).fold(
            BTreeMap::new(),
            |mut map: BTreeMap<(usize, bool, String), (usize, Vec<usize>)>, (stmt, old, file, line)| {
                let entry = map.entry((stmt, old, file)).or_default();
                entry.0 += 1;
                entry.1.push(line);
                map
            },
        );
        let notes = groups.into_iter().map(|((stmt, old, file), (count, lines))| {
            let word = if count == 1 { "line" } else { "lines" };
            let way = if old { "moved to" } else { "moved from" };
            let lines = lines.into_iter().collect();
            Line::Note(format!("… {count} {word}, {way} {file}:{} under [{stmt}] …", View::ranges(&lines)))
        });
        let lines: Vec<Line> = kept.into_iter().map(|(line, _)| line).collect();
        Line::trim(&lines).into_iter().chain(notes).collect()
    }

    /// Prints each moved or copied unit with no change on the way that statement `stmt`
    /// carries and that the view shows under a different statement or in a fold.
    pub(crate) fn moved_again(&mut self, stmt: usize, indent: usize) {
        let counts = self.counts.clone();
        let pairs = self.review.pairs;
        let moved: Vec<usize> = (0..pairs.records.len())
            .filter(|i| {
                let record = &pairs.records[*i];
                matches!(record.kind, Kind::Moved | Kind::Copied)
                    && !record.changed
                    && record.with_file.is_none()
                    && self.owner.get(i) != Some(&stmt)
                    && record.stmts.contains(&stmt)
            })
            .collect();
        for i in moved {
            self.moved_unit(i, stmt, indent);
        }
        self.counts = counts;
    }

    /// Writes the moved unit `i` under statement `stmt`.
    fn moved_unit(&mut self, i: usize, stmt: usize, indent: usize) {
        let lines = self.moved(&self.review.pairs.records[i], stmt, indent);
        self.write(&lines, indent);
    }

    /// The other side of a line of a side of `record` whose tokens each move across the pair
    /// with one carrier statement.
    fn line_across(&self, record: &Record, old: bool, spot: &Spot) -> Option<Across> {
        let pairs = self.review.pairs;
        let src = if old {
            pairs.map.old.get(&spot.file)?
        } else {
            pairs.map.new.get(&spot.file)?
        };
        let toks = &src.tokens.toks;
        let start = toks.partition_point(|tok| src.tokens.line(tok.start) < spot.line);
        let on_line: Vec<usize> = (start..toks.len()).take_while(|k| src.tokens.line(toks[*k].start) == spot.line).collect();
        let others: Vec<(usize, At)> = on_line.iter().map(|k| self.other_side(old, &spot.file, *k)).collect::<Option<Vec<_>>>()?;
        let (stmt, (file, first)) = others.first()?.clone();
        let one = others.iter().all(|(carrier, (other, _))| *carrier == stmt && *other == file);
        let outside = others
            .iter()
            .all(|(_, at)| !self.holds(if old { &record.new } else { &record.old }, at, !old));
        let other_src = if old { pairs.map.new.get(&file)? } else { pairs.map.old.get(&file)? };
        let line = other_src.tokens.line(other_src.tokens.toks.get(first)?.start);
        (one && outside).then_some((stmt, old, file, line))
    }

    /// The carrier statement of token `k` of a side and its token on the other side.
    fn other_side(&self, old: bool, file: &str, k: usize) -> Option<(usize, At)> {
        let pairs = self.review.pairs;
        if old {
            let (nfile, n) = pairs.map.images.get(file)?.0.get(k)?.clone()?;
            let carrier = crate::pairs::Pairs::carrier(pairs.map.toks.get(&nfile)?.0.get(n)?)?;
            return Some((carrier, (nfile, n)));
        }
        let prov = pairs.map.toks.get(file)?.0.get(k)?;
        let carrier = crate::pairs::Pairs::carrier(prov)?;
        match prov {
            Prov::Old { file, index, .. } => Some((carrier, (file.clone(), *index))),
            _ => None,
        }
    }

    /// True if a token lies in the token range of an element of `run` (a side of a pair).
    fn holds(&self, run: &[At], (file, tok): &At, old: bool) -> bool {
        let els = if old { &self.review.pairs.old_els } else { &self.review.pairs.new_els };
        run.iter()
            .filter(|(f, _)| f == file)
            .filter_map(|(f, n)| els.get(f)?.list.get(*n))
            .any(|el| (el.lo..el.hi).contains(tok))
    }
}
