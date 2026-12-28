//! The lines of the comments and the docs of a source, and the text between two of them: a text
//! statement with a line break fits a run of such lines (see [`crate::texts`]).

use crate::lex::Class;
use crate::source::Source;

/// One line of a comment.
#[derive(Clone, Copy)]
struct Line<'t> {
    /// The byte range of its text after the marker and the spaces.
    body: (usize, usize),
    /// The byte range with the marker and with no white space at its ends.
    whole: (usize, usize),
    marker: &'t str,
}

impl Source {
    /// The text of a line break at byte `at` of the comment that starts at byte `lo`: the end
    /// of the line, the indent of the line, and the marker (`///`, `//!`, `//`, or `#` in
    /// Python) with its spaces. A comment `/* … */` of Rust keeps a plain line break; one of
    /// JavaScript gives the indent and the `*` of its lines.
    pub(crate) fn line_gap(&self, lo: usize, at: usize) -> String {
        let text = &self.tokens.text;
        let comment = &text[lo..];
        if self.lang.comments().stars && comment.starts_with("/*") {
            return self.block_gap(lo, at);
        }
        let marker = self.line_marker(comment);
        if marker.is_empty() {
            return "\n".to_string();
        }
        let rest = &comment[marker.len()..];
        let spaces = rest.len() - rest.trim_start_matches(' ').len();
        format!("\n{}{}", self.indent_at(lo), &comment[..marker.len() + spaces])
    }

    /// The white space before byte `at` on its line, or nothing when other text is there.
    fn indent_at(&self, at: usize) -> &str {
        let before = &self.tokens.text[self.tokens.text[..at].rfind('\n').map_or(0, |at| at + 1)..at];
        if before.chars().all(char::is_whitespace) { before } else { "" }
    }

    /// [`Source::line_gap`] in a comment `/* … */`: the start of the line that holds `at`. The
    /// first line of the comment has the start of its second line, else a ` * `.
    fn block_gap(&self, lo: usize, at: usize) -> String {
        let text = &self.tokens.text;
        let end = text[lo..].find("*/").map_or(text.len(), |len| lo + len);
        let own = text[lo..at].rfind('\n').map(|line| lo + line + 1);
        let next = || text[lo..end].find('\n').map(|line| lo + line + 1);
        let Some(line) = own.or_else(next) else {
            return format!("\n{} * ", self.indent_at(lo));
        };
        let line = &text[line..end];
        let head = line.trim_start_matches([' ', '\t']);
        let indent = &line[..line.len() - head.len()];
        let spaces = |rest: &str| rest.len() - rest.trim_start_matches(' ').len();
        match head.strip_prefix('*').map(spaces) {
            None => format!("\n{indent}"),
            // An empty line has no space after its `*`.
            Some(0) => format!("\n{indent}* "),
            Some(count) => format!("\n{indent}*{}", " ".repeat(count)),
        }
    }

    /// The marker of the comment line at the start of a text: `///`, `//!`, or `//`, and the run
    /// of `#` in Python. Empty for each other text.
    fn line_marker<'t>(&self, line: &'t str) -> &'t str {
        let marker = self.lang.comments().line;
        let rest = match marker.chars().next().filter(|_| line.starts_with(marker)) {
            Some('/') => line.trim_start_matches('/').trim_start_matches('!'),
            Some(first) => line.trim_start_matches(first),
            None => line,
        };
        &line[..line.len() - rest.len()]
    }

    /// The runs of comment lines: the lines with one marker on adjacent lines, and outside Rust
    /// the lines of one comment `/* … */` or of one docstring. Each line is the byte range of
    /// its text after the marker and its spaces.
    pub(crate) fn comment_runs(&self) -> Vec<Vec<(usize, usize)>> {
        let text = &self.tokens.text;
        let docs = self.tokens.toks.iter().filter(|tok| tok.class == Class::Doc);
        let docs = docs.map(|tok| (tok.start, tok.end));
        let plain = self.tokens.comments.iter().map(|comment| (comment.start, comment.end));
        let (blocks, lines): (Vec<_>, Vec<_>) = docs
            .chain(plain)
            .partition(|(lo, _)| self.lang.comments().stars && text[*lo..].starts_with("/*"));
        let mut marked: Vec<Line> = lines
            .into_iter()
            .flat_map(|range| self.lines_of(range))
            .filter(|line| !line.marker.is_empty())
            .collect();
        marked.sort_unstable_by_key(|line| line.whole);
        let next = |a: &Line, b: &Line| {
            let gap = &text[a.whole.1..b.whole.0];
            a.marker == b.marker && gap.trim().is_empty() && gap.matches('\n').count() == 1
        };
        let marked = marked.chunk_by(next).map(<[Line]>::to_vec);
        let blocks = blocks.into_iter().chain(self.docstrings()).map(|range| self.block_lines(range));
        let runs = marked.chain(blocks);
        runs.map(|run| run.iter().map(|line| line.body).collect()).collect()
    }

    /// The lines of a byte range with the marker of each.
    fn lines_of(&self, (lo, hi): (usize, usize)) -> Vec<Line<'_>> {
        let text = &self.tokens.text[lo..hi];
        let starts = text.split_inclusive('\n').scan(lo, |at, line| {
            *at += line.len();
            Some((*at - line.len(), line))
        });
        starts
            .map(|(at, line)| {
                let end = at + line.trim_end().len();
                let whole = (end.min(at + line.len() - line.trim_start().len()), end);
                let shown = &self.tokens.text[whole.0..end];
                let marker = self.line_marker(shown);
                Line {
                    body: (end - shown[marker.len()..].trim_start().len(), end),
                    whole,
                    marker,
                }
            })
            .collect()
    }

    /// The lines of a comment `/* … */` or of a docstring between its signs. The `*` at the start
    /// of a line of a comment is not in its text.
    fn block_lines(&self, (lo, hi): (usize, usize)) -> Vec<Line<'_>> {
        let text = &self.tokens.text;
        let signs = [("/**", "*/"), ("/*", "*/"), ("\"\"\"", "\"\"\""), ("'''", "'''")];
        let open = signs
            .iter()
            .find_map(|(open, close)| Some((lo + text[lo..hi].find(open)? + open.len(), *close)));
        let Some((start, close)) = open else { return Vec::new() };
        let end = start + text[start..hi].rfind(close).unwrap_or_default();
        let mut lines = self.lines_of((start, end));
        for line in &mut lines {
            let shown = &text[line.whole.0..line.whole.1];
            let rest = shown.strip_prefix('*').filter(|rest| close == "*/" && !rest.starts_with('*'));
            line.body.0 = line.whole.1 - rest.unwrap_or(shown).trim_start().len();
        }
        lines
    }
}
