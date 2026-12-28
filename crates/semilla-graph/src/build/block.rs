//! The layout of some lines of a file, one below the other.

use std::cmp::Reverse;
use std::collections::BTreeMap;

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

/// The indent of the lines of a block.
#[derive(Clone, Copy, Debug)]
pub(super) struct Indent {
    /// The least indent of the lines with a text.
    base: usize,
    /// The characters of one level.
    level: usize,
    /// The level of a line with a larger indent: an argument below the bracket of its call can be far
    /// from the start of the line.
    most: usize,
}

impl Indent {
    /// The characters of one level in the format of Rust. A block with no deeper line has no level
    /// of its own, so it also gets this one.
    const LEVEL: usize = 4;
    /// The levels between the deepest block and a line with a larger indent.
    const HANGING: usize = 2;

    pub(super) fn of<T: AsRef<str>>(lines: &[T], language: Language) -> Indent {
        let filled = || lines.iter().map(AsRef::as_ref).filter(|line| !line.trim().is_empty());
        let base = filled().map(SourceText::indent).min().unwrap_or(0);
        match language {
            Language::Rust => Indent {
                base,
                level: Self::LEVEL,
                most: usize::MAX,
            },
            Language::Other => {
                let level = Self::step(filled()).unwrap_or(Self::LEVEL);
                let indents: Vec<usize> = filled().map(SourceText::indent).collect();
                let blocks = indents.array_windows().filter(|[above, below]| above.checked_add(level) == Some(*below));
                let deepest = blocks.map(|[_, below]| (below - base) / level).max().unwrap_or(0);
                Indent {
                    base,
                    level,
                    most: deepest.saturating_add(Self::HANGING),
                }
            }
        }
    }

    /// The most common step from a line to a deeper line. The smaller step is first when two are as
    /// common. A line that starts with `*` continues a comment, and its indent has one more space.
    fn step<'t>(lines: impl Iterator<Item = &'t str>) -> Option<usize> {
        let indents: Vec<usize> = lines.filter(|line| !line.trim_start().starts_with('*')).map(SourceText::indent).collect();
        let steps = indents.array_windows().filter_map(|[above, below]| below.checked_sub(*above));
        let mut counts: BTreeMap<usize, usize> = BTreeMap::new();
        steps.filter(|step| *step > 0).for_each(|step| *counts.entry(step).or_default() += 1);
        let most = counts.into_iter().min_by_key(|(step, count)| (Reverse(*count), *step));
        most.map(|(step, _)| step)
    }

    /// The level of a line.
    pub(super) fn level(self, line: &str) -> usize {
        self.most.min(line.indent().saturating_sub(self.base) / self.level)
    }
}

/// The lines of a block and the state of the layout between two lines.
pub(super) struct Block {
    language: Language,
    indent: Indent,
    /// Each open bracket at the end of a long line: the level of the line, and the levels that
    /// its layout adds to the lines in the bracket.
    deeper: Vec<(usize, usize)>,
}

impl Block {
    /// The lines of the page for each source line. A blank line has one empty line.
    pub(super) fn lay<T: AsRef<str>>(lines: &[T], language: Language) -> Vec<Vec<Laid>> {
        let mut block = Block {
            language,
            indent: Indent::of(lines, language),
            deeper: Vec::new(),
        };
        lines.iter().map(|line| block.line(line.as_ref())).collect()
    }

    fn line(&mut self, line: &str) -> Vec<Laid> {
        let text = line.trim();
        if text.is_empty() {
            return vec![Laid::whole(0, "")];
        }
        let level = self.indent.level(line);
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
        assert_eq!(rows(&[line], Language::Other), [(0, line.trim().to_string())]);
        let rows = rows(&["first", line], Language::Other);
        assert_eq!(rows, [(0, "first".to_string()), (1, line.trim().to_string())]);
    }

    #[test]
    fn the_most_common_step_is_one_level() {
        let levels = |lines: &[&str]| -> Vec<usize> { rows(lines, Language::Other).into_iter().map(|(level, _)| level).collect() };
        assert_eq!(levels(&["a {", "  b {", "    c", "  }", "}"]), [0, 1, 2, 1, 0]);
        assert_eq!(levels(&["func a() {", "\tif b {", "\t\tc()", "\t}", "}"]), [0, 1, 2, 1, 0]);
        // A comment has one more space, and an argument can be below the bracket of its call.
        assert_eq!(levels(&["/**", " * a", " */", "a(", "  b(c,", "    d))"]), [0, 0, 0, 0, 1, 2]);
        assert_eq!(levels(&["def a():", "    b(c,", "      d)", "    if e:", "        f()"]), [0, 1, 1, 1, 2]);
        assert_eq!(levels(&["int a() {", "  the_long_name(b,", "                c);", "}"]), [0, 1, 3, 0]);
    }
}
