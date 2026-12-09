//! The places of the lines of each statement in the review data (see `viewprops.rs`).
//!
//! The view writes each changed line one time and counts it there. Then the data of each
//! statement follows the origins of the tokens, in three steps:
//!
//! - A line of Rust code (not empty) with a sign under a statement that removes or makes no token or
//!   comment unit of it is context there: a new line prints with no sign, and an old line goes.
//!   A fold or a note of equal lines of the statement counts only the lines that it changes.
//! - Under one statement, each line prints one time: a line with a sign stays, and a context
//!   line of the same line of the same side goes (else the first context line stays).
//! - Each other statement that removes or makes a token or a comment unit that starts on a
//!   line shows the line with its sign and the marks of the statements of the line: a context
//!   line of the statement gets the sign, else the line goes into the block of its file at its
//!   place in the order of the file (see `vieworder.rs`), or into a block at the end of the
//!   lines of the statement when no block has a line of its file. The view does not count such
//!   a line again.

use std::collections::{BTreeMap, BTreeSet};

use crate::review::View;
use crate::viewcover::SideLine;
use crate::viewdata::{LineSide, PlaceKind, ReviewBlock, ReviewLine, ReviewStatement};
use crate::viewprops::{Origins, Shown};

/// The key of a line of code in the data: true for an old line, the file, and the line.
type Key = SideLine;

impl View<'_> {
    /// Gives the lines of each statement of the data their places by the origins.
    pub(crate) fn places(&mut self) {
        let origins = Origins::of(self.review.pairs, &self.review.context());
        let order = self.line_stmts.order.clone();
        let statements = self.out.data.steps.iter_mut().flat_map(|step| &mut step.statements);
        statements.for_each(|stmt| {
            stmt.blocks
                .iter_mut()
                .filter(|block| block.place.as_ref().is_none_or(|place| place.kind != PlaceKind::File))
                .for_each(|block| block.lines = Places::context(&origins, stmt.number, std::mem::take(&mut block.lines)));
            Places::once(stmt);
        });
        let shown = Shown::of(&self.out.data);
        let wanted = origins
            .starts
            .iter()
            .flat_map(|(line, stmts)| stmts.iter().map(move |stmt| (*stmt, line.clone())))
            .filter(|(stmt, line)| shown.get(stmt).is_some_and(|lines| !lines.signed.contains(line)))
            .fold(BTreeMap::new(), |mut map: BTreeMap<usize, BTreeSet<Key>>, (stmt, line)| {
                map.entry(stmt).or_default().insert(line);
                map
            });
        let marks = |line: &Key| origins.marks(line, &order);
        let texts = &self.lines;
        let file_order = crate::vieworder::LineOrder::of(texts, &self.diffed);
        let statements = self.out.data.steps.iter_mut().flat_map(|step| &mut step.statements);
        statements.for_each(|stmt| {
            let Some(lines) = wanted.get(&stmt.number) else {
                return;
            };
            let rest = Places::sign(stmt, lines, &marks);
            let code: Vec<ReviewLine> = rest
                .into_iter()
                .filter_map(|(old, file, line)| {
                    let text = texts.get(&(old, file.clone()))?.get(line.checked_sub(1)?)?.clone();
                    let marks = marks(&(old, file.clone(), line));
                    let side = if old { LineSide::Old } else { LineSide::New };
                    Some(ReviewLine::Code {
                        side,
                        file,
                        line,
                        text,
                        marks,
                        changed: Vec::new(),
                    })
                })
                .collect();
            let code = file_order.insert(&mut stmt.blocks, code);
            let indent = stmt.indent();
            let files = code.into_iter().fold(Vec::new(), |mut files: Vec<(String, Vec<ReviewLine>)>, line| {
                let file = Places::key(&line).map_or_else(String::new, |key| key.1);
                match files.last_mut() {
                    Some((last, lines)) if *last == file => lines.push(line),
                    _ => files.push((file, vec![line])),
                }
                files
            });
            stmt.blocks
                .extend(files.into_iter().map(|(_, lines)| ReviewBlock { indent, place: None, lines }));
        });
        self.marks(&origins);
        let statements = self.out.data.steps.iter_mut().flat_map(|step| &mut step.statements);
        statements.for_each(ReviewStatement::own_places);
        self.recount();
        self.no_see();
        self.no_repeats();
        self.shown_counts();
    }

    /// Sets the counts of the new, the removed, and the changed lines of each statement to
    /// the lines with a sign that the statement shows (as code, or in a fold or a note of
    /// equal lines), by the kind of the place of their block: the count of a head is the count
    /// of its signed lines.
    fn shown_counts(&mut self) {
        let statements = self.out.data.steps.iter().flat_map(|step| &step.statements);
        // A shared line appears in each owner's count and once in the review header.
        let mut seen = BTreeSet::new();
        let unique = statements
            .clone()
            .map(|stmt| stmt.count_lines(|sign, file, line| seen.insert((sign, file, line))));
        let [new, removed, old, changed_new] = unique.fold([0; 4], |sum, lines| std::array::from_fn(|i| sum[i] + lines[i]));
        (self.counts.new, self.counts.removed, self.counts.changed) = (new, removed, (old, changed_new));
        let shown = statements.map(|stmt| (stmt.number, stmt.shown_lines()));
        let sums = shown.fold(BTreeMap::new(), |mut sums: BTreeMap<usize, [usize; 4]>, (number, lines)| {
            let sum = sums.entry(number).or_default();
            (0..4).for_each(|k| sum[k] += lines[k]);
            sums
        });
        for (number, [new, removed, old, changed_new]) in sums {
            let counts = self.per.entry(number).or_default();
            (counts.new, counts.removed, counts.changed) = (new, removed, (old, changed_new));
        }
    }

    /// Counts each line with a sign under a statement that shows it with a sign: a line that
    /// the view counts under a statement that does not change it (a context line there now)
    /// counts under the first statement, in the order of the file, that shows it with a sign
    /// and writes it.
    fn recount(&mut self) {
        let shown = Shown::of(&self.out.data);
        let (order, of) = (&self.line_stmts.order, &self.line_stmts.of);
        let signed_by = |key: &Key| {
            let writes = |stmt: &usize| of.get(key).is_some_and(|stmts| stmts.contains(stmt));
            let stmts = shown.iter().filter(|(_, lines)| lines.signed.contains(key)).map(|(stmt, _)| *stmt);
            stmts.filter(writes).min_by_key(|stmt| order.get(stmt))
        };
        self.placed.iter_mut().for_each(|(stmt, sign, spot)| {
            let key = (*sign == '-', spot.file.clone(), spot.line);
            if !shown.get(stmt).is_some_and(|lines| lines.signed.contains(&key)) {
                *stmt = signed_by(&key).unwrap_or(*stmt);
            }
        });
    }

    /// The count of the old and of the new lines of code with a sign under statement `number`.
    pub(crate) fn signed_of(&self, number: usize) -> (usize, usize) {
        let statements = self.out.data.steps.iter().flat_map(|step| &step.statements);
        let counts = statements.filter(|stmt| stmt.number == number).map(ReviewStatement::signed);
        counts.fold((0, 0), |(old, new), (more_old, more_new)| (old + more_old, new + more_new))
    }

    /// Leaves out each `see` line of a statement that shows a line with a sign: a `see` line
    /// is only for a statement with no line of its own.
    fn no_see(&mut self) {
        let statements = self.out.data.steps.iter_mut().flat_map(|step| &mut step.statements);
        let own: Vec<usize> = statements
            .filter(|stmt| stmt.signed() != (0, 0))
            .map(|stmt| {
                stmt.blocks
                    .iter_mut()
                    .for_each(|block| block.lines.retain(|line| !matches!(line, ReviewLine::See { .. })));
                stmt.blocks.retain(|block| block.place.is_some() || !block.lines.is_empty());
                stmt.number
            })
            .collect();
        self.sees.retain(|stmt, _| !own.contains(stmt));
    }

    /// Gives each line with a sign under a statement the ranges of its text that the
    /// statement removes or makes, when the line also holds a token that the statement does
    /// not change, and the list of the statements that change a token of the line.
    fn marks(&mut self, origins: &Origins) {
        let order = &self.line_stmts.order;
        let statements = self.out.data.steps.iter_mut().flat_map(|step| &mut step.statements);
        statements.for_each(|stmt| {
            let number = stmt.number;
            let lines = stmt.blocks.iter_mut().flat_map(|block| &mut block.lines);
            lines.for_each(|line| Places::changed(origins, (number, order), line));
        });
    }
}

/// The steps on the lines of one statement.
struct Places;

/// The lines of a hunk, each with true when the statement does not change it.
type Hunk = Vec<(bool, ReviewLine)>;

impl Places {
    /// The key of a line of code: a kept line is a line of the new side.
    fn key(line: &ReviewLine) -> Option<Key> {
        match line {
            ReviewLine::Code { side, file, line, .. } => Some((*side == LineSide::Old, file.clone(), *line)),
            _ => None,
        }
    }

    /// The lines of a block with each line with a sign that statement `stmt` does not change
    /// as context: a new line with no sign, an old line left out. In each hunk (a run of lines
    /// with a sign), the k-th new line that becomes context takes the place of the k-th old
    /// line that goes, and the lines of the hunk follow the order of the file: an old line at
    /// its number, before the new lines that come before the next context line.
    fn context(origins: &Origins, stmt: usize, lines: Vec<ReviewLine>) -> Vec<ReviewLine> {
        let foreign = |line: &ReviewLine| match line {
            ReviewLine::Code { side, file, line, text, .. } => {
                *side != LineSide::Both && !text.trim().is_empty() && !Places::own(origins, stmt, &(*side == LineSide::Old, file.clone(), *line))
            }
            _ => false,
        };
        let signed = |line: &ReviewLine| matches!(line, ReviewLine::Code { side, .. } if *side != LineSide::Both);
        let mut out = Vec::new();
        let mut hunk: Vec<(bool, ReviewLine)> = Vec::new();
        for line in lines {
            if !signed(&line) {
                out.extend(Places::hunk(std::mem::take(&mut hunk)));
            }
            let line = match line {
                ReviewLine::Fold { text, mut counted } => {
                    counted.retain(|(sign, file, line)| Places::own(origins, stmt, &(*sign == '-', file.clone(), *line)));
                    ReviewLine::Fold { text, counted }
                }
                ReviewLine::Same { text, mut counted } => {
                    counted.retain(|(sign, file, line)| Places::own(origins, stmt, &(*sign == '-', file.clone(), *line)));
                    ReviewLine::Same { text, counted }
                }
                other => other,
            };
            if signed(&line) {
                hunk.push((foreign(&line), line));
            } else {
                out.push(line);
            }
        }
        out.extend(Places::hunk(hunk));
        out
    }

    /// The lines of one hunk in the order of the file, with each line that the statement does
    /// not change as context (see [`Places::context`]). The new and the context lines keep
    /// their order; each old line prints before the first of them whose place is after it: a
    /// context line is at the old line that it takes the place of, and a new line with a sign is
    /// at the next context line.
    fn hunk(lines: Vec<(bool, ReviewLine)>) -> Vec<ReviewLine> {
        if lines.iter().all(|(foreign, _)| !foreign) {
            return lines.into_iter().map(|(_, line)| line).collect();
        }
        let number = |line: &ReviewLine| if let ReviewLine::Code { line, .. } = line { *line } else { 0 };
        let is_old = |line: &ReviewLine| matches!(line, ReviewLine::Code { side: LineSide::Old, .. });
        let gone: Vec<usize> = lines
            .iter()
            .filter(|(foreign, line)| *foreign && is_old(line))
            .map(|(_, line)| number(line))
            .collect();
        // A context line with no old line to take the place of is right after its number moved
        // by the offset of the first old line and the first new line of the hunk: the old line
        // at that number changes into it.
        let first = |old: bool| lines.iter().find(|(_, line)| is_old(line) == old).map(|(_, line)| number(line));
        let firsts = (first(true), first(false));
        let offset = |line: usize| match firsts {
            (Some(old), Some(new)) => (line + old + 1).saturating_sub(new),
            _ => usize::MAX,
        };
        let (old, new): (Hunk, Hunk) = lines.into_iter().partition(|(_, line)| is_old(line));
        let mut olds: Vec<ReviewLine> = old.into_iter().filter(|(foreign, _)| !foreign).map(|(_, line)| line).collect();
        olds.sort_by_key(number);
        let mut taken = gone.into_iter();
        let news: Vec<(Option<usize>, ReviewLine)> = new
            .into_iter()
            .map(|(foreign, line)| match line {
                ReviewLine::Code { file, line, text, .. } if foreign => (
                    Some(taken.next().unwrap_or_else(|| offset(line))),
                    ReviewLine::Code {
                        side: LineSide::Both,
                        file,
                        line,
                        text,
                        marks: Vec::new(),
                        changed: Vec::new(),
                    },
                ),
                line => (None, line),
            })
            .collect();
        let places: Vec<usize> = (0..news.len())
            .map(|k| news[k..].iter().find_map(|(place, _)| *place).unwrap_or(usize::MAX))
            .collect();
        let mut olds = olds.into_iter().peekable();
        let mut out = Vec::new();
        news.into_iter().zip(places).for_each(|((_, line), place)| {
            out.extend(std::iter::from_fn(|| olds.next_if(|old| number(old) < place)));
            out.push(line);
        });
        out.extend(olds);
        out
    }

    /// True if statement `stmt` removes or makes a token or a comment unit of a line.
    fn own(origins: &Origins, stmt: usize, key: &Key) -> bool {
        origins.spans.get(key).is_some_and(|stmts| stmts.contains(&stmt))
    }

    /// Leaves out each line of code of a statement that prints before under it: a line with a
    /// sign wins over a context line of the same key.
    fn once(stmt: &mut ReviewStatement) {
        let signed: BTreeSet<Key> = stmt
            .blocks
            .iter()
            .flat_map(|block| &block.lines)
            .filter(|line| matches!(line, ReviewLine::Code { side, .. } if *side != LineSide::Both))
            .filter_map(Places::key)
            .collect();
        let mut seen: BTreeSet<Key> = BTreeSet::new();
        stmt.blocks.iter_mut().for_each(|block| {
            block.lines.retain(|line| {
                let Some(key) = Places::key(line) else {
                    return true;
                };
                let context = matches!(line, ReviewLine::Code { side: LineSide::Both, .. });
                !(context && signed.contains(&key)) && seen.insert(key)
            });
        });
    }

    /// Sets the changed ranges of a line with a sign of statement `stmt`: empty when the
    /// ranges of the statement and the tokens that do not count in the compare hold each byte
    /// of the line that is not white space. Sets the marks of the line to the statements that
    /// change a token of it, in the order of `order`.
    fn changed(origins: &Origins, (stmt, order): (usize, &BTreeMap<usize, usize>), line: &mut ReviewLine) {
        let ReviewLine::Code {
            side,
            file,
            line,
            text,
            changed,
            marks,
        } = line
        else {
            return;
        };
        let key = (*side == LineSide::Old, file.clone(), *line);
        if *side != LineSide::Both {
            *marks = origins.marks(&key, order);
        }
        let ranges = origins.changed(&key, stmt, text);
        let part = text.char_indices().any(|(at, ch)| !ch.is_whitespace() && !origins.held(&key, stmt, at));
        *changed = if *side != LineSide::Both && part { ranges } else { Vec::new() };
    }

    /// Gives a sign and marks to each context line of the statement whose key is in `lines`;
    /// the keys of `lines` with no such context line.
    fn sign(stmt: &mut ReviewStatement, lines: &BTreeSet<Key>, marks: &impl Fn(&Key) -> Vec<usize>) -> Vec<Key> {
        let codes = stmt.blocks.iter_mut().flat_map(|block| &mut block.lines);
        let signed: BTreeSet<Key> = codes
            .filter_map(|line| match line {
                ReviewLine::Code {
                    side,
                    file,
                    line,
                    marks: list,
                    ..
                } if *side == LineSide::Both && lines.contains(&(false, file.clone(), *line)) => {
                    let key = (false, file.clone(), *line);
                    *side = LineSide::New;
                    *list = marks(&key);
                    Some(key)
                }
                _ => None,
            })
            .collect();
        lines.iter().filter(|key| !signed.contains(*key)).cloned().collect()
    }
}
