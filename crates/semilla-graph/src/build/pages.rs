//! The files of the page.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};

use anyhow::Result;

use super::cards::{Card, Cards};
use super::edges::Edges;
use super::groups::Weights;
use super::layout::COLUMNS;
use super::moves::{End, Move};
use super::packages::SourcePath;
use super::project::{File, Project};
use super::review::{Part, Review};
use super::row::Side;
use super::shares::Jobs;
use super::shown::{Show, Shown, SignedRows};
use super::wire::{FileOf, Index, MemberOf, MoveEnd, MoveEnds, NamesFile, NodeOf, PartOf, StepOf, SubstepOf};
use crate::page::PageFiles;

/// The full page before it has its JSON form.
pub(super) struct Pages<'a, 'r> {
    pub(super) title: &'a str,
    pub(super) review: &'r Review<'a>,
    pub(super) show: Show<'a, 'r>,
    pub(super) cards: &'r Cards,
    pub(super) edges: &'r Edges,
}

/// A JSON file: its name and its text.
type JsonFile = (String, String);

/// The changes of each node.
struct NodeChanges {
    lines: Vec<usize>,
    steps: Vec<BTreeSet<usize>>,
}

impl NodeChanges {
    fn of(project: &Project<'_>, cards: &Cards) -> Self {
        let empty = NodeChanges {
            lines: vec![0; project.nodes.len()],
            steps: vec![BTreeSet::new(); project.nodes.len()],
        };
        cards.iter().fold(empty, |mut changes, (&member, card)| {
            let node = project.members[member].node;
            changes.lines[node] += card.size();
            changes.steps[node].extend(card.steps());
            changes
        })
    }
}

/// One file of the map with its members that have no change.
struct FileJob {
    file: usize,
    unchanged: Vec<usize>,
}

impl FileJob {
    /// The jobs for all files. The file with the most lines is first.
    fn all(show: &Show<'_, '_>, cards: &Cards) -> Vec<Self> {
        let project = show.sources.project;
        let mut jobs: Vec<Self> = (0..project.files.len()).map(|file| FileJob { file, unchanged: Vec::new() }).collect();
        let members = project.members.iter().enumerate().filter(|(member, _)| !cards.contains_key(member));
        members.for_each(|(number, member)| jobs[member.file].unchanged.push(number));
        jobs.sort_by_cached_key(|job| Reverse(show.sources.trees.split(Side::New, project.files[job.file].path).len()));
        jobs
    }

    /// The full text of the file, and the text of its items with no change.
    fn run(&self, show: &Show<'_, '_>) -> Result<Vec<JsonFile>> {
        let path = show.sources.project.files[self.file].path;
        let source = SignedRows(show.file(path).into_iter().map(|row| (row, Vec::new())).collect());
        let rows = self.unchanged.iter().map(|&member| (member, show.sources.plain_rows(member)));
        let items: BTreeMap<usize, Shown<'_>> = rows
            .filter(|(_, rows)| !rows.is_empty())
            .map(|(member, rows)| (member, show.card(member, rows)))
            .collect();
        let items = if items.is_empty() {
            None
        } else {
            Some((format!("f{}.json", self.file), serde_json::to_string(&items)?))
        };
        Ok(items
            .into_iter()
            .chain([(format!("s{}.json", self.file), serde_json::to_string(&source)?)])
            .collect())
    }
}

impl<'a> Pages<'a, '_> {
    pub(super) fn files(&self) -> Result<PageFiles> {
        let texts = Jobs(&FileJob::all(&self.show, self.cards)).run(|job| job.run(&self.show));
        let texts: Vec<Vec<JsonFile>> = texts.into_iter().collect::<Result<_>>()?;
        let index = ("index.json".to_string(), serde_json::to_string(&self.index())?);
        let names = ("names.json".to_string(), serde_json::to_string(&self.names())?);
        Ok(PageFiles {
            files: texts.into_iter().flatten().chain([index, names]).collect(),
        })
    }

    fn index(&self) -> Index<'_> {
        let project = self.show.sources.project;
        let changes = NodeChanges::of(project, self.cards);
        Index {
            title: self.title,
            moves: self.show.moves.iter().map(|one| self.move_ends(one)).collect(),
            groups: self
                .weights(&changes)
                .into_groups((0..project.nodes.len()).filter(|&node| changes.lines[node] > 0)),
            cols: COLUMNS,
            steps: self.steps(),
            files: project.files.iter().map(|file| Self::file(file, &changes)).collect(),
            nodes: project
                .nodes
                .iter()
                .zip(changes.lines.iter().zip(&changes.steps))
                .map(|(node, (&changed, steps))| NodeOf {
                    file: node.file,
                    kind: node.kind.to_string(),
                    name: node.name,
                    members: &node.members,
                    changed,
                    steps: steps.clone(),
                })
                .collect(),
            members: (0..project.members.len()).map(|member| self.member(member)).collect(),
        }
    }

    fn move_ends(&self, one: &Move<'a>) -> MoveEnds<'a> {
        let end = |end: &End<'a>| MoveEnd(end.member, end.block.file, end.block.first, end.block.last, self.show.end(end));
        let [from, to] = [0, 1].map(|at| end(&one.0[at]));
        MoveEnds { from, to }
    }

    /// The steps of the intent file with the members that each step changes.
    fn steps(&self) -> Vec<StepOf<'a>> {
        let mut texts: BTreeMap<usize, &str> = BTreeMap::new();
        self.review.statements.iter().for_each(|statement| {
            let text = texts.entry(statement.step).or_default();
            if text.is_empty() {
                *text = statement.step_text.unwrap_or_default();
            }
        });
        let steps = texts.into_iter().map(|(number, text)| StepOf {
            number,
            text,
            members: self.members(number, &[]),
            substeps: self.substeps(number),
        });
        steps.collect()
    }

    /// The substeps of a step, each one after the one around it.
    fn substeps(&self, step: usize) -> Vec<SubstepOf<'a>> {
        let statements = self.review.statements.iter().filter(|statement| statement.step == step);
        let texts: BTreeMap<Vec<usize>, &str> = statements
            .flat_map(|statement| {
                let numbers = statement.part().substeps;
                let ends = statement.substeps.iter().enumerate();
                ends.map(move |(at, substep)| (numbers[..=at].to_vec(), substep.text.as_str()))
            })
            .collect();
        let substeps = texts.into_iter().map(|(numbers, text)| SubstepOf {
            members: self.members(step, &numbers),
            numbers,
            text,
        });
        substeps.collect()
    }

    /// The members that a substep changes, in the order of the first part that changes each one. No
    /// numbers give the full step.
    fn members(&self, step: usize, substeps: &[usize]) -> Vec<usize> {
        let first = |card: &Card| {
            let mut parts = card.parts.iter().filter(|part| part.step == step);
            parts.find(|part| part.substeps.starts_with(substeps)).cloned()
        };
        let members: BTreeSet<(Part, usize)> = self.cards.iter().filter_map(|(&member, card)| Some((first(card)?, member))).collect();
        members.into_iter().map(|(_, member)| member).collect()
    }

    fn file<'p>(file: &'p File<'a>, changes: &NodeChanges) -> FileOf<'p> {
        FileOf {
            path: file.path.shown(),
            region: &file.region,
            nodes: &file.nodes,
            changed: file.nodes.iter().map(|&node| changes.lines[node]).sum(),
            library: file.path.in_library().then_some(1),
        }
    }

    fn member(&self, number: usize) -> MemberOf<'_> {
        let member = &self.show.sources.project.members[number];
        let uses = &self.edges.members[number];
        let card = self.cards.get(&number);
        MemberOf {
            node: member.node,
            kind: member.kind.to_string(),
            name: &member.name,
            file: member.file,
            line: member.line,
            counts: card.map_or_default(Card::counts),
            steps: card.map_or_default(Card::steps),
            calls: &uses.calls,
            uses: &uses.others,
            new_calls: &uses.new,
            shown: card.map(|card| self.show.card(number, card.rows.clone())),
            status: member.status,
            implemented_trait: member.implemented_trait(),
        }
    }

    /// The weight of each pair of changed nodes. A new call has the weight of three uses. The
    /// free items of a file work with the types that have methods in the file.
    fn weights(&self, changes: &NodeChanges) -> Weights {
        let project = self.show.sources.project;
        let node = |member: usize| project.members[member].node;
        let uses = self.edges.members.iter().enumerate().flat_map(|(user, uses)| {
            let used = uses.calls.iter().chain(&uses.others);
            used.map(move |used| (node(user), node(*used), if uses.new.contains(used) { 3 } else { 1 }))
        });
        let free = self
            .cards
            .keys()
            .filter_map(|&member| Some((*project.free.get(&project.members[member].file)?, node(member), 1)));
        let pairs = uses
            .chain(free)
            .filter(|&(a, b, _)| a != b && changes.lines[a] > 0 && changes.lines[b] > 0);
        pairs.fold(Weights::default(), |mut weights, (a, b, uses)| {
            weights.add(a, b, uses);
            weights
        })
    }

    fn names(&self) -> NamesFile<'a> {
        let names = self.show.sources.names;
        let texts = self.show.sources.texts(self.show.flows);
        let parts = names.parts.iter().zip(texts.parts).zip(&self.edges.parts);
        NamesFile {
            notes: texts.notes,
            heads: texts.heads,
            parts: parts
                .map(|((part, text), users)| PartOf(part.name, text, part.home, users.clone()))
                .collect(),
        }
    }
}
