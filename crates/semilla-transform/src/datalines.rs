//! Checked line replacements in UTF-8 data files. Coordinates use Git's zero-context
//! unified diff convention. The gap between any two selections must be byte-identical.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use crate::check::FileDiff;
use crate::eval::{Done, Eval, FileOp};
use crate::review::View;
use crate::viewlines::{Line, Spot};

#[derive(Clone, Debug)]
pub(crate) struct Hunk {
    pub(crate) old: Range<usize>,
    pub(crate) new: Range<usize>,
}

impl Hunk {
    pub(crate) fn parse(text: &str) -> Result<Vec<Self>, String> {
        let coords: Vec<_> = text.split_whitespace().collect();
        let (pairs, rest) = coords.as_chunks::<2>();
        if pairs.is_empty() || !rest.is_empty() {
            return Err("hunks expects pairs of unified diff coordinates, for example -4,2 +4,1".into());
        }
        pairs
            .iter()
            .map(|pair| {
                let old = Self::span(pair[0], '-')?;
                let new = Self::span(pair[1], '+')?;
                if old.is_empty() && new.is_empty() {
                    return Err("a hunk must remove or add at least one line".into());
                }
                Ok(Self { old, new })
            })
            .collect()
    }

    fn span(coord: &str, sign: char) -> Result<Range<usize>, String> {
        let invalid = || format!("invalid {sign} hunk coordinate {coord:?}");
        let coord = coord.strip_prefix(sign).ok_or_else(invalid)?;
        let (start, count) = coord.split_once(',').unwrap_or((coord, "1"));
        let number = |word: &str| {
            word.bytes()
                .all(|b| b.is_ascii_digit())
                .then(|| word.parse::<usize>().ok())
                .flatten()
                .ok_or_else(invalid)
        };
        let count = number(count)?;
        let start = number(start)?.checked_sub(usize::from(count > 0)).ok_or_else(invalid)?;
        Ok(start..start.checked_add(count).ok_or_else(invalid)?)
    }

    fn apply(path: &str, selected: &mut [Self], data: &(String, String)) -> Result<FileOp, String> {
        let old: Vec<_> = data.0.split_inclusive('\n').collect();
        let new: Vec<_> = data.1.split_inclusive('\n').collect();
        selected.sort_by_key(|h| (h.old.start, h.new.start));
        let mut text = String::new();
        let gap = |at: (usize, usize), end: (usize, usize)| {
            let a = old.get(at.0..end.0);
            let b = new.get(at.1..end.1);
            a.zip(b)
                .filter(|(left, right)| left == right)
                .map(|(left, _)| left)
                .ok_or_else(|| format!("{path}: hunks overlap, are out of range, or leave unexplained changes"))
        };
        let end = selected.iter().try_fold((0, 0), |at, h| {
            text.extend(gap(at, (h.old.start, h.new.start))?.iter().copied());
            let removed = old.get(h.old.clone()).ok_or_else(|| format!("{path}: old hunk outside file"))?;
            let added = new.get(h.new.clone()).ok_or_else(|| format!("{path}: new hunk outside file"))?;
            let kept: BTreeSet<_> = removed.iter().copied().collect();
            if added.iter().any(|line| kept.contains(line)) {
                return Err(format!("{path}: split the hunk around unchanged lines"));
            }
            text.extend(added.iter().copied());
            Ok((h.old.end, h.new.end))
        })?;
        text.extend(gap(end, (old.len(), new.len()))?.iter().copied());
        Ok(FileOp::Write(path.to_owned(), text))
    }
}

impl Eval<'_> {
    pub(crate) fn file_hunks(&mut self, path: &str, hunks: &[Hunk]) -> Result<Done, String> {
        if FileDiff::is_rust(path) || !self.trees.data.contains_key(path) {
            return Err(format!("hunks needs an existing UTF-8 data file on both sides: {path}"));
        }
        self.file_hunks.entry(path.to_owned()).or_default().extend_from_slice(hunks);
        Ok((
            Vec::new(),
            hunks.iter().map(|h| (path.to_owned(), h.old.start.saturating_add(1))).collect(),
        ))
    }

    pub(crate) fn apply_file_hunks(&mut self) {
        let writes: BTreeSet<_> = self
            .file_ops
            .iter()
            .filter_map(|op| match op {
                FileOp::Write(path, _) | FileOp::Change(path) => Some(path.clone()),
                _ => None,
            })
            .collect();
        for (path, mut hunks) in std::mem::take(&mut self.file_hunks) {
            self.apply_data_file(&path, &mut hunks, &writes);
        }
    }

    fn apply_data_file(&mut self, path: &str, hunks: &mut [Hunk], writes: &BTreeSet<String>) {
        if writes.contains(path) {
            self.errors
                .push(format!("{path}: a hunk and another statement both write the file contents"));
            return;
        }
        match Hunk::apply(path, hunks, &self.trees.data[path]) {
            Ok(op) => self.file_ops.push(op),
            Err(message) => self.errors.push(message),
        }
    }
}

impl View<'_> {
    pub(crate) fn data_hunks(&mut self, path: &str, hunks: &[Hunk], indent: usize) {
        let from = Hunk::old_path(&self.review.pairs.renames, path);
        self.files.insert(from.to_owned());
        let old: Vec<_> = self.review.old.texts[from].split_inclusive('\n').collect();
        let new: Vec<_> = self.review.new.texts[path].split_inclusive('\n').collect();
        let mut sorted: Vec<_> = hunks.iter().collect();
        sorted.sort_by_key(|h| (h.old.start, h.new.start));
        let lines = sorted
            .into_iter()
            .flat_map(|h| Hunk::review_lines(h.old.clone(), '-', from, &old).chain(Hunk::review_lines(h.new.clone(), '+', path, &new)))
            .collect::<Vec<_>>();
        self.write_data(path, &lines, indent);
    }
}

impl Hunk {
    fn review_lines<'a>(range: Range<usize>, sign: char, file: &'a str, lines: &'a [&str]) -> impl Iterator<Item = Line> + 'a {
        range.flat_map(move |i| {
            let raw = lines[i];
            let line = raw.trim_end_matches('\n');
            let content = Line::Code(
                sign,
                Spot {
                    file: file.to_owned(),
                    line: i + 1,
                },
                line.strip_suffix('\r').unwrap_or(line).to_owned(),
            );
            let ending = if raw.ends_with("\r\n") {
                Some("CRLF line ending")
            } else if !raw.ends_with('\n') {
                Some("No newline at end of file")
            } else {
                None
            };
            std::iter::once(content).chain(ending.map(|note| Line::Note(note.to_string())))
        })
    }

    pub(crate) fn old_path<'a>(renames: &'a BTreeMap<String, String>, path: &'a str) -> &'a str {
        renames.iter().find(|(_, to)| to.as_str() == path).map_or(path, |(from, _)| from)
    }
}
