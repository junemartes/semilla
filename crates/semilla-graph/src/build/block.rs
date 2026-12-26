//! The layout of some lines of a file, one below the other.

use super::layout::Laid;
use super::packages::SourcePath;
use super::text::SourceText;

/// The rule of the file for a line that is too long.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Language {
    /// The tokens give the places for a break.
    Rust,
    /// The page wraps the line.
    Other,
}

impl Language {
    pub(super) fn of(path: &str) -> Language {
        if path.extension() == "rs" { Language::Rust } else { Language::Other }
    }
}

/// The lines of a block and the state of the layout between two lines.
pub(super) struct Block {
    language: Language,
    /// The indent of the block in the file.
    base: usize,
    /// Each open bracket at the end of a long line: the level of the line, and the levels that
    /// its layout adds to the lines in the bracket.
    deeper: Vec<(usize, usize)>,
}

impl Block {
    /// The characters of one indent level of Rust.
    pub(super) const LEVEL: usize = 4;

    /// The lines of the page for each source line. A blank line has one empty line.
    pub(super) fn lay<T: AsRef<str>>(lines: &[T], language: Language) -> Vec<Vec<Laid>> {
        let mut block = Block {
            language,
            base: Self::base(lines),
            deeper: Vec::new(),
        };
        lines.iter().map(|line| block.line(line.as_ref())).collect()
    }

    /// The least indent of the lines after the first line. The first line counts when it has an
    /// indent: a text can start at the first token of an item.
    fn base<T: AsRef<str>>(lines: &[T]) -> usize {
        let mut filled = lines.iter().map(AsRef::as_ref).filter(|line| !line.trim().is_empty());
        let Some(first) = filled.next() else { return 0 };
        let base = filled.map(SourceText::indent).min().unwrap_or(0);
        if first.starts_with(' ') { base.min(first.indent()) } else { base }
    }

    fn line(&mut self, line: &str) -> Vec<Laid> {
        let text = line.trim();
        if text.is_empty() {
            return vec![Laid::whole(0, "")];
        }
        let level = line.indent().saturating_sub(self.base) / Self::LEVEL;
        if self.language == Language::Other {
            return vec![Laid::whole(level, text)];
        }
        let inside = self.deeper.partition_point(|(outer, _)| *outer < level);
        self.deeper.truncate(inside);
        let indent = level + self.deeper.last().map_or(0, |(_, added)| *added);
        let laid = Laid::of(line, indent);
        let last = laid.last().map_or(indent, |laid| laid.indent);
        if last > indent && text.ends_with(['(', '[', '{']) {
            self.deeper.push((level, last - level));
        }
        laid
    }
}

#[cfg(test)]
mod tests {
    use super::{Block, Language};

    fn rows(lines: &[&str], language: Language) -> Vec<(usize, String)> {
        Block::lay(lines, language)
            .into_iter()
            .flatten()
            .map(|laid| (laid.indent, laid.text))
            .collect()
    }

    #[test]
    fn the_lines_in_a_bracket_follow_the_last_row_of_a_long_line() {
        let lines = ["    let the_name_of_a_long_value = first.second(one, {", "        inside();", "    });"];
        let expected = [
            (0, "let the_name_of_a_long_value ="),
            (1, "first.second(one, {"),
            (2, "inside();"),
            (0, "});"),
        ];
        assert_eq!(rows(&lines, Language::Rust), expected.map(|(indent, text)| (indent, text.to_string())));
    }

    #[test]
    fn a_line_of_an_other_language_stays_whole() {
        let line = "    a line of text with a call(first, second, third) that is long";
        assert_eq!(rows(&[line], Language::Other), [(1, line.trim().to_string())]);
    }
}
