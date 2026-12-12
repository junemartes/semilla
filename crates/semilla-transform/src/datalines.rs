//! Signed data lines and their owners after replay.

use std::collections::BTreeMap;

use crate::review::View;
use crate::viewlines::{Line, Spot};

pub(crate) struct DataView;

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
        let from = DataView::old_path(&self.review.pairs.renames, path);
        self.files.insert(from.to_owned());
        let old: Vec<_> = self.review.old.texts[from].split_inclusive('\n').collect();
        let new: Vec<_> = self.review.new.texts[path].split_inclusive('\n').collect();
        let lines = selected
            .flat_map(|(before, index, _)| {
                let (sign, file, raw) = if *before { ('-', from, old[*index]) } else { ('+', path, new[*index]) };
                DataView::review_lines(*index, sign, file, raw)
            })
            .collect::<Vec<_>>();
        self.write_data(path, &lines, indent);
    }
}

impl DataView {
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
