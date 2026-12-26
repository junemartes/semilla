//! The uses between the members: the calls, the other names, and the names of files.

use std::collections::{BTreeMap, BTreeSet};

use super::cards::{Card, Cards};
use super::names::Names;
use super::packages::SourcePath;
use super::project::{MemberKind, NodeKind, Project};
use super::row::{Class, Side, Target};
use super::text::{Joins, SourceText, WordChar};
use super::trees::Trees;
use crate::facts::Meaning;

/// The members that one member uses, in the order of their first use.
#[derive(Clone, Default)]
pub(super) struct Uses {
    pub(super) calls: Vec<usize>,
    /// The uses that are not a call.
    pub(super) others: Vec<usize>,
    /// The calls that only added lines have.
    pub(super) new: Vec<usize>,
}

/// The uses of each member, and the members that use each part.
pub(super) struct Edges {
    pub(super) members: Vec<Uses>,
    pub(super) parts: Vec<BTreeSet<usize>>,
}

impl Uses {
    fn add(list: &mut Vec<usize>, member: usize) {
        if !list.contains(&member) {
            list.push(member);
        }
    }
}

impl Edges {
    pub(super) fn of(project: &Project<'_>, names: &Names<'_>, trees: &Trees<'_>, cards: &Cards) -> Self {
        let mut edges = Edges {
            members: vec![Uses::default(); project.members.len()],
            parts: vec![BTreeSet::new(); names.parts.len()],
        };
        let lines = names
            .uses
            .iter()
            .filter_map(|line| Some((names.lines.around(line.path, line.line)?, line)));
        let uses = lines.flat_map(|(member, line)| line.names.iter().map(move |name| (member, name.meaning)));
        uses.for_each(|(member, meaning)| edges.add(project, names, meaning, member));
        for (user, used) in FileUses::of(project, trees, cards).pairs() {
            Uses::add(&mut edges.members[user].others, used);
        }
        for (&member, card) in cards {
            let uses = &mut edges.members[member];
            let calls = uses.calls.iter().copied();
            uses.new = calls.filter(|&call| card.has_new_call(call, &project.members[call].name)).collect();
        }
        edges
    }

    /// Adds the use of an item in a member.
    fn add(&mut self, project: &Project<'_>, names: &Names<'_>, meaning: Meaning, member: usize) {
        let Meaning::Item(symbol) = meaning else { return };
        if let Some(part) = names.part(symbol) {
            self.parts[part].insert(member);
        }
        if let Some(target) = names.member(symbol) {
            let uses = &mut self.members[member];
            let is_call = project.members[target].kind == MemberKind::Function;
            Uses::add(if is_call { &mut uses.calls } else { &mut uses.others }, target);
        }
    }
}

impl Card {
    /// True when only added lines have a call. A call in the text of a deleted line is not new.
    fn has_new_call(&self, member: usize, name: &str) -> bool {
        let target = Target::Item { member, library: false };
        let calls = self
            .rows
            .iter()
            .filter(|row| row.code.links().any(|link| link.target == target && !link.definition));
        let mut classes = calls.map(|row| row.class).peekable();
        let is_added = classes.peek().is_some() && classes.all(|class| class == Class::Added);
        let name = name.rsplit(" > ").next().unwrap_or_default();
        is_added
            && !self
                .rows
                .iter()
                .any(|row| row.class == Class::Deleted && row.code.text.has_alone(name, Joins::Word))
    }
}

/// The files with no names in the index, and the texts that can name them.
///
/// A text uses a file when it has the name of the file, or a value that the file puts in the
/// global object `window` of a browser.
struct FileUses<'a> {
    texts: BTreeMap<usize, String>,
    /// The path of each file of a different language, by its member.
    files: BTreeMap<usize, &'a str>,
}

impl<'a> FileUses<'a> {
    fn of(project: &Project<'a>, trees: &Trees<'a>, cards: &Cards) -> Self {
        let is_file = |member: &usize| project.nodes[project.members[*member].node].kind == NodeKind::File;
        let members = (0..project.members.len()).filter(is_file);
        let files: BTreeMap<usize, &str> = members.map(|member| (member, project.path(member))).collect();
        let shown = cards.iter().filter(|(member, _)| !files.contains_key(member)).map(|(&member, card)| {
            let rows: Vec<&str> = card.rows.iter().map(|row| row.code.text.as_str()).collect();
            (member, rows.join(" "))
        });
        // An intent file has the name of each changed file, so a name in it is not a use.
        let full = files.iter().filter(|(_, path)| path.extension() != "intent");
        let full = full.map(|(&member, path)| (member, trees.split(Side::New, path).join("\n")));
        FileUses {
            texts: shown.chain(full).collect(),
            files,
        }
    }

    /// Each text with each file that it uses.
    fn pairs(&self) -> BTreeSet<(usize, usize)> {
        let globals = self.globals();
        let globals: Vec<(String, usize)> = globals.into_iter().map(|(name, file)| (format!("window.{name}"), file)).collect();
        let users = self.texts.iter().flat_map(|(&user, text)| {
            let named = self.files.iter().filter(|(_, path)| text.has_alone(path.file_name(), Joins::FileName));
            let global = globals.iter().filter(|(name, _)| text.has_alone(name, Joins::Word));
            let used = named.map(|(&file, _)| file).chain(global.map(|(_, file)| *file));
            used.map(move |used| (user, used)).collect::<Vec<_>>()
        });
        users.filter(|(user, used)| user != used).collect()
    }

    /// The file that gives a value to each name of the global object.
    fn globals(&self) -> BTreeMap<&str, usize> {
        let texts = self.files.keys().filter_map(|&file| Some((file, self.texts.get(&file)?)));
        let names = texts.flat_map(|(file, text)| {
            let places = text.split("window.").skip(1);
            places.filter_map(Self::assigned).map(move |name| (name, file))
        });
        names.collect()
    }

    /// The name at the start of a text, if a `=` is after it.
    fn assigned(text: &str) -> Option<&str> {
        let name = text.runs().next().filter(|run| run.starts_with(WordChar::in_word))?;
        let after = text[name.len()..].trim_start();
        (after.starts_with('=') && !after.starts_with("==")).then_some(name)
    }
}
