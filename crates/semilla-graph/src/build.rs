//! The data of the page from the checked diff, the two trees, the facts, and the flows.
//!
//! 1. `project`: the map with a number for each file, node, and member.
//! 2. `names`: the definition of each name.
//! 3. `found`: the places of the lines that go from one member to a different member, and
//!    `missing`: the changed lines that the checked diff does not show.
//! 4. `cards`: the rows of each member with a changed line, and `moves`: the rows of a move.
//! 5. `visible`: the check that the page shows each changed line.
//! 6. `shown`: the signs and the boxes of a card.
//! 7. `edges` and `groups`: the uses between the members.
//! 8. `wire`: the JSON form.
//!
//! The build reads no file of the computer. It fails when a changed line has no row.

mod block;
mod boxes;
mod cards;
mod compare;
mod diff;
mod edges;
mod found;
mod groups;
mod layout;
mod library;
mod linediff;
mod lines;
mod marks;
mod members;
mod missing;
mod moves;
mod names;
mod packages;
mod pages;
mod places;
mod project;
mod renames;
mod review;
mod row;
mod shares;
mod shown;
mod signs;
mod strings;
mod structure;
mod text;
mod texts;
mod tokens;
mod trees;
mod types;
mod visible;
mod wire;
mod words;

use std::collections::BTreeMap;

use anyhow::Result;
use semilla_transform::Files;
use semilla_view::IntentView;

use self::cards::{Record, Sources};
use self::edges::Edges;
use self::found::Found;
use self::library::LibraryMembers;
use self::names::Names;
use self::packages::Packages;
use self::pages::Pages;
use self::project::Project;
use self::review::Review;
use self::shown::Show;
use self::signs::Formats;
use self::trees::Trees;
use crate::facts::Facts;
use crate::flow::FileFlow;
use crate::page::PageFiles;

/// The flow of the files, by the path of the file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Flows {
    /// Each changed Rust file of the old tree.
    pub old: BTreeMap<String, FileFlow>,
    /// Each Rust file of the new tree, and each library file with an item by its absolute path.
    pub new: BTreeMap<String, FileFlow>,
}

/// All that the page of one step shows.
#[derive(Clone, Copy, Debug)]
pub struct GraphSource<'a> {
    pub title: &'a str,
    /// The recorded step of the change set whose trees these are.
    pub step: usize,
    pub view: &'a IntentView,
    pub old: &'a Files,
    pub new: &'a Files,
    pub facts: &'a Facts,
    pub flows: &'a Flows,
}

impl GraphSource<'_> {
    /// The files of the page.
    ///
    /// # Errors
    ///
    /// [R155-2] The page does not show a changed line, or it shows a wrong text.
    pub fn page(&self) -> Result<PageFiles> {
        let packages = Packages::of(&[self.old, self.new]);
        let no_moves = BTreeMap::new();
        let new_paths = self.view.projects.get(&self.step).map_or(&no_moves, |project| &project.moved_files);
        let trees = Trees::of(self.old, self.new, self.facts, new_paths);
        let mut review = Review::of(self.view, self.step, &trees)?;
        review.add_meanings(self.facts, &trees);
        let (mut project, places) = Project::of(&review, &packages, &trees);
        let mut found = Found::all(&review, &places, &trees);
        let kept = review.complete(&places, &mut found);
        let records = Record::all(&review, &places, &mut project, &packages);
        let library = LibraryMembers::add(&self.facts.library, &mut project, &packages);
        let names = Names::of(self.facts, self.flows, &project, &library);
        let sources = Sources {
            project: &project,
            trees: &trees,
            names: &names,
            kept: &kept,
        };
        let mut cards = sources.cards(&records);
        let moves = sources.moves(&review, &found, &mut cards);
        sources.check(&places, &cards, &moves)?;
        let edges = Edges::of(&project, &names, &trees, &cards);
        let pages = Pages {
            title: self.title,
            review: &review,
            show: Show {
                sources,
                flows: self.flows,
                formats: &Formats::of(self.flows),
                moves: &moves,
            },
            cards: &cards,
            edges: &edges,
        };
        pages.files()
    }
}

#[cfg(test)]
mod tests;
