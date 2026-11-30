//! The cut of a long line of the text output (design 38.5).

use super::LINE_MAX;

/// The count of characters that the cut of a list or a text keeps at its start.
const HEAD: usize = 300;
/// The count of characters that the cut of a list or a text keeps at its end.
const TAIL: usize = 100;

/// The count of characters of a text.
fn count(text: &str) -> usize {
    text.chars().count()
}

/// A line of the text output with at most [`LINE_MAX`] characters (design 38.5). A long list
/// (items with ", " between them) shows its first items and its last items, with the count of
/// the items that it does not show. Each other long line shows its start and its end. The cut
/// names `command`, which shows the full line (R76.1-1): the command of the fact for a line of
/// a fact, else the command of the step.
///
/// [R66.10-6] The cut keeps each result of a check: a result word ("equivalent", "different",
/// "not decided", "not checked", also with "alone") and the list of its configurations ("in dev,
/// release, dev, no default features (libraries and binaries only)"). If the cut above hides a
/// part of a result, the cut hides other text in its place, in this order: items in the middle
/// of the longest list of code names (items in backquotes, such as the inlined callees of a
/// proof); items in the middle of the longest list with no result; characters in the middle of
/// the longest text with no result. A cut that hides no part of a result stays as it was, so the
/// lines with no result (the lines of phase 1 and of the syntax-only check) keep their text.
#[must_use]
pub fn fit_line(line: &str, command: &str) -> String {
    // R71.1-1: a line with a text in the form of the size rule has no cut: the rule bounds its
    // unchanged parts, and its changed parts show in full.
    if count(line) <= LINE_MAX || line.contains(semilla_core::budget::LARGE_TEXT_MARK) {
        return line.to_string();
    }
    LineFit::new(line, command).fit()
}

/// The parts of one long line that the cuts share.
struct LineFit<'a> {
    line: &'a str,
    /// The note that names the command that shows the full line.
    full: String,
    /// The items of the line, with ", " between them.
    parts: Vec<&'a str>,
    /// The byte range of each item in the line.
    ranges: Vec<(usize, usize)>,
    /// The byte ranges of the results of a check in the line.
    results: Vec<(usize, usize)>,
}

impl<'a> LineFit<'a> {
    fn new(line: &'a str, command: &str) -> Self {
        let full = format!("`{command}` shows the full line");
        let parts: Vec<&str> = line.split(", ").collect();
        let mut ranges: Vec<(usize, usize)> = Vec::new();
        let mut at = 0;
        for part in &parts {
            ranges.push((at, at + part.len()));
            at += part.len() + 2;
        }
        let results = result_ranges(line);
        Self {
            line,
            full,
            parts,
            ranges,
            results,
        }
    }

    /// The cut of the line in the order of the rule of [`fit_line`].
    fn fit(&self) -> String {
        let old = self.list_ends().unwrap_or_else(|| self.text_ends());
        if !self.touches(old.1.0, old.1.1) {
            return old.0;
        }
        if let Some(text) = self.list_cut(|index| self.code(index) && self.free(index)) {
            return text;
        }
        if let Some(text) = self.list_cut(|index| self.free(index)) {
            return text;
        }
        self.text_cut().unwrap_or(old.0)
    }

    /// True if the byte range touches a result of a check.
    fn touches(&self, from: usize, to: usize) -> bool {
        self.results.iter().any(|(a, b)| from < *b && *a < to)
    }

    /// True if the item is a code name in backquotes.
    fn code(&self, index: usize) -> bool {
        let part = self.parts[index].trim_end_matches([')', ';', '.']);
        part.len() >= 2 && part.starts_with('`') && part.ends_with('`')
    }

    /// True if the item touches no result of a check.
    fn free(&self, index: usize) -> bool {
        !self.touches(self.ranges[index].0, self.ranges[index].1)
    }

    /// The cut of a list: its first items and its last items, with the byte range that it hides.
    fn list_ends(&self) -> Option<(String, (usize, usize))> {
        let parts = &self.parts;
        if parts.len() < 6 {
            return None;
        }
        let mut head = 0;
        let mut size = 0;
        while head < parts.len() && size + count(parts[head]) + 2 <= HEAD {
            size += count(parts[head]) + 2;
            head += 1;
        }
        let mut tail = 0;
        let mut size = 0;
        while tail + head < parts.len() && size + count(parts[parts.len() - 1 - tail]) + 2 <= TAIL {
            size += count(parts[parts.len() - 1 - tail]) + 2;
            tail += 1;
        }
        if !(head >= 1 && tail >= 1 && head + tail < parts.len()) {
            return None;
        }
        let hidden = parts.len() - head - tail;
        let text = format!(
            "{}, … ({hidden} items more; {}) …, {}",
            parts[..head].join(", "),
            self.full,
            parts[parts.len() - tail..].join(", ")
        );
        Some((text, (self.ranges[head].0, self.ranges[parts.len() - tail - 1].1)))
    }

    /// The cut of a text: its start and its end, with the byte range that it hides.
    fn text_ends(&self) -> (String, (usize, usize)) {
        let line = self.line;
        let chars: Vec<char> = line.chars().collect();
        let start: String = chars[..HEAD].iter().collect();
        let end: String = chars[chars.len() - TAIL..].iter().collect();
        (
            format!("{start}… ({} characters more; {}) …{end}", chars.len() - HEAD - TAIL, self.full),
            (start.len(), line.len() - end.len()),
        )
    }

    /// The longest run of items with a test: the cut hides items in its middle.
    fn list_cut(&self, keep: impl Fn(usize) -> bool) -> Option<String> {
        let parts = &self.parts;
        let mut best: Option<(usize, usize)> = None;
        let mut index = 0;
        while index < parts.len() {
            if !keep(index) {
                index += 1;
                continue;
            }
            let mut end = index;
            while end < parts.len() && keep(end) {
                end += 1;
            }
            if best.is_none_or(|(a, b)| end - index > b - a) {
                best = Some((index, end));
            }
            index = end;
        }
        let (start, end) = best.filter(|(start, end)| end - start >= 3)?;
        // Keep the first items of the run and its last item; hide the fewest items.
        (1..end - start - 1)
            .rev()
            .map(|kept| (kept, end - start - 1 - kept))
            .map(|(kept, hidden)| {
                format!(
                    "{}, … ({hidden} items more; {}) …, {}",
                    parts[..start + kept].join(", "),
                    self.full,
                    parts[end - 1..].join(", ")
                )
            })
            .find(|text| count(text) <= LINE_MAX)
    }

    /// The cut mark of a count of hidden characters.
    fn marker(&self, hidden: usize) -> String {
        format!("… ({hidden} characters more; {}) …", self.full)
    }

    /// The longest text with no result and no cut mark: the cut hides characters in its
    /// middle, one text after another. `None` if the text stays too long.
    fn text_cut(&self) -> Option<String> {
        let mut text = self.line.to_string();
        for _ in 0..4 {
            if count(&text) <= LINE_MAX {
                return Some(text);
            }
            let Some(cut) = self.cut_gap(&text) else {
                break;
            };
            text = cut;
        }
        (count(&text) <= LINE_MAX).then_some(text)
    }

    /// The text with characters hidden in the middle of its longest gap, or `None` if the gap
    /// has no room for the cut mark.
    fn cut_gap(&self, text: &str) -> Option<String> {
        let full = self.full.as_str();
        let mut kept = result_ranges(text);
        let mut search = 0;
        while let Some(offset) = text[search..].find(full) {
            let at = search + offset;
            let from = text[..at].rfind("… (").unwrap_or(at);
            let to = text[at..].find(") …").map_or(at + full.len(), |end| at + end + ") …".len());
            kept.push((from, to));
            search = to;
        }
        kept.sort_unstable();
        let mut gaps: Vec<(usize, usize)> = Vec::new();
        let mut from = 0;
        for (a, b) in kept {
            if a > from {
                gaps.push((from, a));
            }
            from = from.max(b);
        }
        if from < text.len() {
            gaps.push((from, text.len()));
        }
        let (a, b) = gaps.into_iter().max_by_key(|(a, b)| count(&text[*a..*b]))?;
        let gap: Vec<usize> = text[a..b].char_indices().map(|(offset, _)| a + offset).collect();
        let need = count(text) - LINE_MAX + count(&self.marker(count(text)));
        // Keep 10 characters at each end of the text.
        let room = gap.len().checked_sub(20).filter(|room| *room > count(&self.marker(gap.len())))?;
        let hidden = need.min(room);
        let first = (gap.len() - hidden) / 2;
        let (cut_from, cut_to) = (gap[first], gap.get(first + hidden).copied().unwrap_or(b));
        Some(format!(
            "{}{}{}",
            &text[..cut_from],
            self.marker(count(&text[cut_from..cut_to])),
            &text[cut_to..]
        ))
    }
}

/// The byte ranges of the results of a check in a line (R66.10-6): a result word, "alone", and
/// the list of its configurations after " in " (to the start of the cause: ": ", "; ", or " (",
/// but not " (libraries and binaries only)").
fn result_ranges(line: &str) -> Vec<(usize, usize)> {
    // The mark of a configuration that builds only the libraries and the binaries.
    let only = semilla_core::report::ConfigNote::NARROW;
    let bytes = line.as_bytes();
    let mut found = Vec::new();
    for word in crate::equiv::result_words() {
        let mut search = 0;
        while let Some(offset) = line[search..].find(word) {
            let start = search + offset;
            search = start + word.len();
            if start > 0 && bytes[start - 1].is_ascii_alphanumeric() {
                continue;
            }
            let mut end = start + word.len();
            if line[end..].starts_with(" alone") {
                end += " alone".len();
            }
            let rest = &line[end..];
            let ends = rest.is_empty() || [" in ", ": ", "; ", " (", ")", ",", ";"].iter().any(|next| rest.starts_with(next));
            if !ends {
                continue;
            }
            if rest.starts_with(" in ") {
                end += " in ".len();
                while end < line.len() {
                    let rest = &line[end..];
                    if rest.starts_with(only) {
                        end += only.len();
                    } else if rest.starts_with(": ") || rest.starts_with("; ") || rest.starts_with(" (") || rest.starts_with(" …") {
                        break;
                    } else {
                        end += rest.chars().next().map_or(1, char::len_utf8);
                    }
                }
            }
            found.push((start, end));
        }
    }
    found
}
