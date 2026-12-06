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
//!   line of the statement gets the sign, else the line prints in a block at the end of the
//!   lines of the statement. The view does not count such a line again.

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
        let origins = Origins::of(self.review.pairs);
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
        let marks = |line: &Key| {
            let mut marks: Vec<usize> = origins.starts.get(line).into_iter().flatten().copied().collect();
            marks.sort_by_key(|stmt| order.get(stmt));
            marks
        };
        let texts = &self.lines;
        let statements = self.out.data.steps.iter_mut().flat_map(|step| &mut step.statements);
        statements.for_each(|stmt| {
            let Some(lines) = wanted.get(&stmt.number) else {
                return;
            };
            let mut rest = Places::sign(stmt, lines, &marks);
            rest.sort_by_key(|(old, file, line)| (file.clone(), !*old, *line));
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
            if !code.is_empty() {
                stmt.blocks.push(ReviewBlock {
                    indent: stmt.indent(),
                    place: None,
                    lines: code,
                });
            }
        });
        self.marks(&origins);
        self.recount();
        self.no_see();
        self.no_repeats();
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
    /// not change.
    fn marks(&mut self, origins: &Origins) {
        let statements = self.out.data.steps.iter_mut().flat_map(|step| &mut step.statements);
        statements.for_each(|stmt| {
            let number = stmt.number;
            let lines = stmt.blocks.iter_mut().flat_map(|block| &mut block.lines);
            lines.for_each(|line| Places::changed(origins, number, line));
        });
    }
}

/// The steps on the lines of one statement.
struct Places;

impl Places {
    /// The key of a line of code: a kept line is a line of the new side.
    fn key(line: &ReviewLine) -> Option<Key> {
        match line {
            ReviewLine::Code { side, file, line, .. } => Some((*side == LineSide::Old, file.clone(), *line)),
            _ => None,
        }
    }

    /// The lines of a block with each line with a sign that statement `stmt` does not change
    /// as context: a new line with no sign, an old line left out.
    fn context(origins: &Origins, stmt: usize, lines: Vec<ReviewLine>) -> Vec<ReviewLine> {
        let foreign = |key: &Key| !origins.spans.get(key).is_some_and(|stmts| stmts.contains(&stmt));
        lines
            .into_iter()
            .filter_map(|line| match line {
                ReviewLine::Code { side, file, line, text, .. }
                    if side != LineSide::Both && !text.trim().is_empty() && foreign(&(side == LineSide::Old, file.clone(), line)) =>
                {
                    (side == LineSide::New).then_some(ReviewLine::Code {
                        side: LineSide::Both,
                        file,
                        line,
                        text,
                        marks: Vec::new(),
                        changed: Vec::new(),
                    })
                }
                ReviewLine::Fold { text, mut counted } => {
                    counted.retain(|(sign, file, line)| Places::own(origins, stmt, &(*sign == '-', file.clone(), *line)));
                    Some(ReviewLine::Fold { text, counted })
                }
                ReviewLine::Same { text, mut counted } => {
                    counted.retain(|(sign, file, line)| Places::own(origins, stmt, &(*sign == '-', file.clone(), *line)));
                    Some(ReviewLine::Same { text, counted })
                }
                other => Some(other),
            })
            .collect()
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
    /// of the line that is not white space.
    fn changed(origins: &Origins, stmt: usize, line: &mut ReviewLine) {
        let ReviewLine::Code {
            side,
            file,
            line,
            text,
            changed,
            ..
        } = line
        else {
            return;
        };
        let key = (*side == LineSide::Old, file.clone(), *line);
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
