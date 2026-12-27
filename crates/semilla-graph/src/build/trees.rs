//! The texts of the files, by line.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};

use semilla_transform::Files;

use super::block::Language;
use super::project::{Project, Text};
use super::row::Side;
use super::text::SourceText;
use crate::facts::Facts;

/// The lines of the files that the page can show.
pub(super) struct Trees<'a> {
    old: HashMap<&'a str, Vec<&'a str>>,
    new: HashMap<&'a str, Vec<&'a str>>,
    /// The old path and the new path of each moved file.
    moved: Vec<FilePair<'a>>,
}

/// The two paths of one file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct FilePair<'a> {
    pub(super) old: &'a str,
    pub(super) new: &'a str,
}

/// The lines of a member, each with its number in the file.
pub(super) struct MemberText<'a>(pub(super) Vec<(u32, &'a str)>);

impl<'a> FilePair<'a> {
    pub(super) fn of(self, side: Side) -> &'a str {
        match side {
            Side::Old => self.old,
            Side::New => self.new,
        }
    }
}

impl<'a> Trees<'a> {
    /// The two texts of each file of the project and of the library. `moved` has the new path of
    /// each moved file by its old path.
    pub(super) fn of(old: &'a Files, new: &'a Files, facts: &'a Facts, moved: &'a BTreeMap<String, String>) -> Self {
        let library = facts.library.files.iter().map(|(path, file)| (path.as_str(), file.text.as_str()));
        let texts = |files: &'a Files| {
            let texts = files.texts().chain(library.clone());
            texts.map(|(path, text)| (path, Self::split_lines(text))).collect()
        };
        let moved = moved.iter().map(|(old, new)| FilePair { old, new });
        Trees {
            old: texts(old),
            new: texts(new),
            moved: moved
                .filter(|pair| new.text(pair.old).is_none() && old.text(pair.new).is_none())
                .collect(),
        }
    }

    /// The path of a file of the old tree in the new tree.
    pub(super) fn new_path(&self, old: &'a str) -> &'a str {
        self.moved.iter().find(|pair| pair.old == old).map_or(old, |pair| pair.new)
    }

    /// The path of a file of the new tree in the old tree.
    pub(super) fn old_path(&self, new: &'a str) -> &'a str {
        self.moved.iter().find(|pair| pair.new == new).map_or(new, |pair| pair.old)
    }

    /// Each file with a change, in the order of the new paths. A new file and a removed file
    /// have one path and one text.
    pub(super) fn changed(&self) -> BTreeMap<&'a str, FilePair<'a>> {
        let paths = self.new.keys().map(|&new| FilePair {
            old: self.old_path(new),
            new,
        });
        let removed = self.old.keys().map(|&old| FilePair {
            old,
            new: self.new_path(old),
        });
        let pairs = paths.chain(removed).filter(|pair| self.old.get(pair.old) != self.new.get(pair.new));
        pairs.map(|pair| (pair.new, pair)).collect()
    }

    /// The text after the last line break is a line too. Its text can be empty.
    fn split_lines(text: &'a str) -> Vec<&'a str> {
        text.split('\n').map(|line| line.strip_suffix('\r').unwrap_or(line)).collect()
    }

    /// The lines of a file as the split at each line break gives them. A file that the tree
    /// does not have has no line.
    pub(super) fn split(&self, side: Side, path: &str) -> &[&'a str] {
        let tree = match side {
            Side::Old => &self.old,
            Side::New => &self.new,
        };
        tree.get(path).map_or(&[], Vec::as_slice)
    }

    /// The lines of a file, with no empty line after the last line break.
    pub(super) fn lines_of(&self, side: Side, path: &str) -> &[&'a str] {
        match self.split(side, path) {
            [lines @ .., last] if last.is_empty() && !lines.is_empty() => lines,
            lines => lines,
        }
    }

    /// One line of a tree.
    pub(super) fn line(&self, side: Side, path: &str, line: u32) -> Option<&'a str> {
        let at = (line as usize).checked_sub(1)?;
        self.split(side, path).get(at).copied()
    }

    /// True when each line between the two lines is blank.
    pub(super) fn has_blank(&self, side: Side, path: &str, [first, last]: [u32; 2]) -> bool {
        first <= last && (first + 1..last).all(|line| self.line(side, path, line).is_none_or(|text| text.trim().is_empty()))
    }

    /// The first line of an item with the comments and the attributes above it.
    pub(super) fn first_line(&self, side: Side, path: &str, line: u32) -> u32 {
        let above = (1..line)
            .rev()
            .take_while(|&line| self.line(side, path, line).is_some_and(Self::is_above_item));
        above.last().unwrap_or(line)
    }

    /// The full text of a member. A card for only the changed lines has none.
    pub(super) fn member(&self, project: &Project<'a>, member: usize) -> Option<MemberText<'a>> {
        let path = project.path(member);
        let member = &project.members[member];
        let [first, last] = member.lines;
        let numbered = |first: u32, lines: &[&'a str]| Some(MemberText((first..).zip(lines.iter().copied()).collect()));
        let file = self.split(Side::New, path);
        match member.text {
            Text::Known(text) => numbered(first, &Self::split_lines(text)),
            Text::InFile if Language::of(path) == Language::Rust && !file.is_empty() => {
                let first = self.first_line(Side::New, path, first);
                let end = file.len().min(last as usize);
                numbered(first, file.get((first as usize).checked_sub(1)?..end)?)
            }
            Text::InFile | Text::ChangedLines => None,
        }
    }

    /// A comment or an attribute on a line above an item belongs to the item.
    fn is_above_item(line: &str) -> bool {
        let line = line.trim_start();
        line.starts_with("//") || line.starts_with("#[")
    }
}

impl<'a> MemberText<'a> {
    /// The lines with the first line at the indent of the last line: the text of a function
    /// starts at its first token.
    pub(super) fn texts(&self) -> Vec<Cow<'a, str>> {
        let mut texts: Vec<Cow<str>> = self.0.iter().map(|&(_, text)| Cow::Borrowed(text)).collect();
        if let [first, .., last] = &mut texts[..] {
            *first = Cow::Owned(format!("{}{}", " ".repeat(last.indent()), first.trim_start()));
        }
        texts
    }
}

#[cfg(test)]
mod tests {
    use super::Trees;

    #[test]
    fn a_line_has_no_carriage_return_at_its_end() {
        assert_eq!(Trees::split_lines("a\r\n\rb\n"), ["a", "\rb", ""]);
    }
}
