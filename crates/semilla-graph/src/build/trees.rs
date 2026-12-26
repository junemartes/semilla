//! The texts of the files, by line.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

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
}

/// The lines of a member, each with its number in the file.
pub(super) struct MemberText<'a>(pub(super) Vec<(u32, &'a str)>);

impl<'a> Trees<'a> {
    /// The two texts of each file of the map, and the new text of each file with names.
    pub(super) fn of(old: &'a Files, new: &'a Files, facts: &'a Facts, project: &Project<'a>) -> Self {
        let library = facts.library.files.iter().map(|(path, file)| (path.as_str(), file.text.as_str()));
        let paths: HashSet<&str> = project
            .files
            .iter()
            .map(|file| file.path)
            .chain(facts.files.keys().map(String::as_str))
            .collect();
        let texts = |files: &'a Files| {
            let texts = paths.iter().filter_map(|&path| Some((path, files.text(path)?)));
            texts.chain(library.clone()).map(|(path, text)| (path, Self::split_lines(text))).collect()
        };
        Trees {
            old: texts(old),
            new: texts(new),
        }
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

    /// One line of the new tree.
    pub(super) fn line(&self, path: &str, line: u32) -> Option<&'a str> {
        let at = (line as usize).checked_sub(1)?;
        self.split(Side::New, path).get(at).copied()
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
                let before = &file[..file.len().min((first as usize).saturating_sub(1))];
                let comments = before.iter().rev().take_while(|line| Self::is_above_item(line)).count();
                let start = before.len() - comments;
                let end = file.len().min(last as usize);
                // `comments` is at most the count of the lines before `first`.
                numbered(first - u32::try_from(comments).ok()?, file.get(start..end)?)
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
