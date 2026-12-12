//! Checked line replacements in UTF-8 data files. Coordinates use Git's zero-context
//! unified diff convention. The gap between any two selections must be byte-identical.

use std::collections::BTreeMap;
use std::ops::Range;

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
}

pub(crate) type DataLines = Vec<(bool, usize, Vec<crate::tokparts::Part>)>;
pub(crate) type FileLines = BTreeMap<String, DataLines>;

impl View<'_> {
    /// Partial reviews have only the selections that passed replay.
    pub(crate) fn data_lines(&mut self, id: usize, indent: usize) {
        for (path, lines) in &self.review.pairs.data_lines {
            self.selected_lines(id, path, lines, indent);
        }
    }

    fn selected_lines(&mut self, id: usize, path: &str, lines: &DataLines, indent: usize) {
        let selected = lines.iter().filter(|(_, _, parts)| parts.iter().any(|part| part.2 == id));
        let mut selected = selected.peekable();
        if selected.peek().is_none() {
            return;
        }
        let from = Hunk::old_path(&self.review.pairs.renames, path);
        self.files.insert(from.to_owned());
        let old: Vec<_> = self.review.old.texts[from].split_inclusive('\n').collect();
        let new: Vec<_> = self.review.new.texts[path].split_inclusive('\n').collect();
        let lines = selected
            .flat_map(|(before, index, _)| {
                let (sign, file, raw) = if *before { ('-', from, old[*index]) } else { ('+', path, new[*index]) };
                Hunk::review_lines(*index, sign, file, raw)
            })
            .collect::<Vec<_>>();
        self.write_data(path, &lines, indent);
    }
}

impl Hunk {
    fn review_lines(i: usize, sign: char, file: &str, raw: &str) -> impl Iterator<Item = Line> {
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
    }

    pub(crate) fn old_path<'a>(renames: &'a BTreeMap<String, String>, path: &'a str) -> &'a str {
        renames.iter().find(|(_, to)| to.as_str() == path).map_or(path, |(from, _)| from)
    }
}
