//! Each data selection names its bytes in one or both revisions. A single pass
//! checks the gaps and resolves the other side of a one-sided selection.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::ops::Range;

use crate::datalines::{DataLines, DataView};
use crate::eval::{Done, Eval, FileOp, Outcome, Trees};
use crate::files::Files;
use crate::intent::{Entry, Op};
use crate::viewlines::LineDiff;

pub(crate) enum Selection {
    Replace(Range<usize>, String),
    Insert(Range<usize>),
    Pair { old: Range<usize>, new: Range<usize> },
}

struct Claim {
    id: usize,
    selection: Selection,
}

struct Span {
    id: usize,
    old: Range<usize>,
    new: Range<usize>,
}

/// Byte offsets of line boundaries, including the end of the last line.
struct Lines<'a> {
    text: &'a str,
    offsets: Vec<usize>,
}

impl<'a> Lines<'a> {
    fn new(text: &'a str) -> Self {
        let offsets = text
            .split_inclusive('\n')
            .scan(0, |at, line| {
                let start = *at;
                *at += line.len();
                Some(start)
            })
            .chain([text.len()])
            .collect();
        Self { text, offsets }
    }

    fn line(&self, byte: usize) -> usize {
        // Appending to an unterminated last line edits that line.
        if byte == self.text.len() && !self.text.is_empty() && !self.text.ends_with('\n') {
            return self.offsets.len() - 2;
        }
        self.offsets.partition_point(|start| *start <= byte) - 1
    }

    fn touched(&self, range: &Range<usize>) -> Range<usize> {
        self.line(range.start)..self.offsets.partition_point(|start| *start < range.end)
    }

    fn slice(&self, lines: &Range<usize>) -> Vec<String> {
        self.text[self.offsets[lines.start]..self.offsets[lines.end]]
            .split_inclusive('\n')
            .map(str::to_owned)
            .collect()
    }
}

impl Claim {
    fn start(&self) -> (usize, usize) {
        match &self.selection {
            Selection::Replace(old, _) => (old.start, if old.is_empty() { 0 } else { usize::MAX }),
            Selection::Pair { old, new, .. } => (old.start, new.start),
            Selection::Insert(new) => (usize::MAX, new.start),
        }
    }

    fn resolve(self, at: (usize, usize), new_text: &str) -> Option<Span> {
        let offset = |pos: usize, left, right: usize| right.checked_add(pos.checked_sub(left)?);
        let (old, new) = match self.selection {
            Selection::Replace(old, value) => {
                let start = offset(old.start, at.0, at.1)?;
                let new = start..start.checked_add(value.len())?;
                if new_text.get(new.clone())? != value {
                    return None;
                }
                (old, new)
            }
            Selection::Insert(new) => {
                let start = offset(new.start, at.1, at.0)?;
                (start..start, new)
            }
            Selection::Pair { old, new } => (old, new),
        };
        Some(Span { id: self.id, old, new })
    }
}

type Owners = BTreeMap<(bool, usize), Vec<crate::tokparts::Part>>;

struct Changes<'a> {
    old: Lines<'a>,
    new: Lines<'a>,
}

impl Changes<'_> {
    fn spans(&self, claims: Vec<Claim>) -> Result<Vec<Span>, String> {
        let (mut adds, mut edits): (VecDeque<_>, VecDeque<_>) = claims.into_iter().partition(|claim| matches!(claim.selection, Selection::Insert(_)));
        adds.make_contiguous().sort_by_key(Claim::start);
        edits.make_contiguous().sort_by_key(Claim::start);
        let mut at = (0, 0);
        let mut spans = Vec::new();
        while let Some(claim) = Self::next(&mut edits, &mut adds, at) {
            let span = self.check_claim(at, claim)?;
            at = (span.old.end, span.new.end);
            spans.push(span);
        }
        if self.old.text[at.0..] != self.new.text[at.1..] || self.old.text == self.new.text {
            return Err("the selection does not explain the change: unchanged file or unexplained changes after the last edit".into());
        }
        Ok(spans)
    }

    fn check_claim(&self, at: (usize, usize), claim: Claim) -> Result<Span, String> {
        let id = claim.id;
        let error = || format!("statement {id} does not explain the change: overlap or unexplained changes");
        let span = claim.resolve(at, self.new.text).ok_or_else(error)?;
        let gap = self.old.text.get(at.0..span.old.start).zip(self.new.text.get(at.1..span.new.start));
        if gap.is_none_or(|(a, b)| a != b) {
            return Err(error());
        }
        if self.old.text[span.old.clone()] == self.new.text[span.new.clone()] {
            return Err(format!("statement {id} does not explain the change: unchanged lines"));
        }
        Ok(span)
    }

    /// The two queues are sorted by old and new position respectively.
    /// In an equal gap either side gives the distance to the next edit.
    fn next(edits: &mut VecDeque<Claim>, adds: &mut VecDeque<Claim>, at: (usize, usize)) -> Option<Claim> {
        let Some(edit) = edits.front() else { return adds.pop_front() };
        let Some(add) = adds.front() else { return edits.pop_front() };
        let (old, new) = edit.start();
        let pos = add.start().1;
        if pos < new && pos.checked_sub(at.1) <= old.checked_sub(at.0) {
            adds.pop_front()
        } else {
            edits.pop_front()
        }
    }

    fn checked(&self, claims: Vec<Claim>) -> Result<DataLines, String> {
        let spans = self.spans(claims)?;
        let mut lines = DataLines::default();
        for group in spans
            .chunk_by(|a, b| self.old.touched(&a.old).end >= self.old.line(b.old.start) || self.new.touched(&a.new).end >= self.new.line(b.new.start))
        {
            self.group(group, &mut lines)?;
        }
        Ok(lines)
    }

    /// Compare complete lines around partial edits. Adjacent deletions and
    /// insertions must not turn a retained line into a claimed change.
    fn group(&self, spans: &[Span], lines: &mut DataLines) -> Result<(), String> {
        let first = &spans[0];
        let last = &spans[spans.len() - 1];
        let (a, b) = self.touched(first, last);
        let old = self.old.slice(&a);
        let new = self.new.slice(&b);
        let diff = LineDiff {
            old: (&old, 0),
            new: (&new, 0),
            files: ("", ""),
        };
        let ops = diff.ops_by(|i, j| old[i] == new[j]);
        let mut owners = Owners::new();
        let mut claimed = BTreeSet::new();
        for span in spans {
            self.owners(span, &mut owners, &mut claimed);
        }
        let mut before = a.start;
        ops.into_iter().try_for_each(|(sign, number, _)| {
            let old = sign == '-';
            let index = if old { a.start } else { b.start } + number;
            if sign == ' ' && (claimed.contains(&(true, before)) || claimed.contains(&(false, index))) {
                return Err("do not delete and reinsert unchanged lines".into());
            }
            before += usize::from(sign != '+');
            if sign != ' ' {
                let parts = owners.remove(&(old, index)).ok_or("unexplained changes to a data line")?;
                lines.push((old, index, parts));
            }
            Ok(())
        })
    }

    /// The unedited suffix of a partial line belongs to both sides, even
    /// when a deletion leaves it at the very start of the new line.
    fn touched(&self, first: &Span, last: &Span) -> (Range<usize>, Range<usize>) {
        let mut a = self.old.touched(&(first.old.start..last.old.end));
        let mut b = self.new.touched(&(first.new.start..last.new.end));
        if self.old.offsets[a.end] != last.old.end || self.new.offsets[b.end] != last.new.end {
            a.end += usize::from(last.old.end < self.old.text.len() && self.old.offsets[a.end] == last.old.end);
            b.end += usize::from(last.new.end < self.new.text.len() && self.new.offsets[b.end] == last.new.end);
        }
        (a, b)
    }

    fn owners(&self, span: &Span, owners: &mut Owners, claimed: &mut BTreeSet<(bool, usize)>) {
        let (a, b) = self.touched(span, span);
        let sides = [(true, a), (false, b)];
        sides
            .into_iter()
            .flat_map(|(old, range)| range.map(move |line| (old, line)))
            .for_each(|key| {
                let (lines, range) = if key.0 { (&self.old, &span.old) } else { (&self.new, &span.new) };
                let base = lines.offsets[key.1];
                let end = lines.offsets[key.1 + 1];
                owners
                    .entry(key)
                    .or_default()
                    .push((range.start.max(base) - base, range.end.min(end) - base, span.id));
                if (span.old.is_empty() || span.new.is_empty()) && range.start <= base && end <= range.end {
                    claimed.insert(key);
                }
            });
    }
}

#[derive(Default)]
pub(crate) struct DataEdits {
    pending: BTreeMap<String, Vec<Claim>>,
    pub(crate) checked: crate::datalines::FileLines,
    /// An added file owns its contents. A move can name the origin of each byte once.
    incoming: BTreeMap<String, Vec<(Range<usize>, usize)>>,
}

impl DataEdits {
    pub(crate) fn incoming(&mut self, id: usize, path: &str, range: Range<usize>) {
        self.incoming.entry(path.to_owned()).or_default().push((range, id));
    }

    /// Reject both claimants of a byte, including when a long range spans several
    /// shorter ones. An earlier range can still overlap the next one only if the
    /// one with the furthest end does too.
    fn overlaps(&mut self) -> BTreeMap<usize, String> {
        let mut errors = BTreeMap::new();
        self.incoming.iter_mut().for_each(|(path, claims)| {
            claims.sort_by_key(|(range, _)| range.start);
            claims.iter().fold(None, |furthest, (range, id)| {
                if let Some((end, other)) = furthest
                    && range.start < end
                {
                    let message = format!("overlapping moves to {path}");
                    errors.insert(other, message.clone());
                    errors.insert(*id, message);
                }
                furthest.max(Some((range.end, *id)))
            });
        });
        errors
    }

    pub(crate) fn select(&mut self, id: usize, path: &str, selections: Vec<Selection>, data: &(String, String)) -> Done {
        let claims = self.pending.entry(path.to_owned()).or_default();
        let sites = selections
            .into_iter()
            .map(|selection| {
                let (text, start) = match &selection {
                    Selection::Replace(old, _) | Selection::Pair { old, .. } => (&data.0, old.start),
                    Selection::Insert(new) => (&data.1, new.start),
                };
                claims.push(Claim { id, selection });
                (path.to_owned(), text[..start].split('\n').count())
            })
            .collect();
        (Vec::new(), sites)
    }
}

impl Eval<'_> {
    pub(crate) fn apply_data(&mut self) {
        for (path, claims) in std::mem::take(&mut self.data_edits.pending) {
            self.apply_data_file(path, claims);
        }
        let mut overlaps = self.data_edits.overlaps();
        self.results.iter_mut().for_each(|result| {
            if let Some(error) = overlaps.remove(&result.id) {
                result.outcome = Outcome::Fail(error);
            }
        });
        // A bulk edit or move that fails in one file cannot write any other file.
        let failed: BTreeSet<_> = self
            .results
            .iter()
            .filter(|r| matches!(r.outcome, Outcome::Fail(_)))
            .map(|r| r.id)
            .collect();
        self.data_edits
            .checked
            .retain(|_, lines| !lines.iter().flat_map(|(_, _, parts)| parts).any(|p| failed.contains(&p.2)));
        self.file_ops.extend(
            self.data_edits
                .checked
                .keys()
                .map(|path| FileOp::Write(path.clone(), self.trees.data[path].1.clone())),
        );
    }

    fn apply_data_file(&mut self, path: String, claims: Vec<Claim>) {
        let data = &self.trees.data[&path];
        let changes = Changes {
            old: Lines::new(&data.0),
            new: Lines::new(&data.1),
        };
        let ids: BTreeSet<_> = claims.iter().map(|c| c.id).collect();
        let checked = if self.file_ops.iter().any(|op| matches!(op, FileOp::Change(p) if p == &path)) {
            Err("a whole-file statement and a selection both write the file contents".into())
        } else {
            changes.checked(claims)
        };
        match checked {
            Ok(lines) => {
                self.data_edits.checked.insert(path, lines);
            }
            Err(error) => self.results.iter_mut().filter(|result| ids.contains(&result.id)).for_each(|result| {
                result.outcome = Outcome::Fail(format!("{path}: {error}"));
            }),
        }
    }
}

impl Trees {
    pub(crate) fn load_data(&mut self, old: &Files, new: &Files, entries: &[Entry]) {
        let mut statements = Vec::new();
        Entry::stmts(entries, &mut statements);
        self.data = statements
            .into_iter()
            .flat_map(|stmt| match &stmt.op {
                Op::BulkText { selector, .. } => selector.destinations(old.texts.keys(), &self.renames),
                Op::FileText { path, edits } => std::iter::once(path.clone())
                    .chain(edits.iter().filter_map(|edit| edit.destination().map(str::to_owned)))
                    .collect(),
                Op::TomlKey { path, .. } => vec![path.clone()],
                _ => Vec::new(),
            })
            .collect::<BTreeSet<_>>()
            .into_iter()
            .filter_map(|path| {
                let from = DataView::old_path(&self.renames, &path);
                if old.non_utf8.contains(from) || new.non_utf8.contains(&path) {
                    return None;
                }
                let before = old.text(from).unwrap_or_default().into_owned();
                let after = new.text(&path)?.into_owned();
                Some((path, (before, after)))
            })
            .collect();
    }
}

#[cfg(test)]
#[path = "tests_dataedit.rs"]
mod tests_dataedit;
