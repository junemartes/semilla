//! The data of the page from the checked diff, the two trees, the facts, and the flows.
//!
//! 1. `project`: the map with a number for each file, node, and member.
//! 2. `names`: the definition of each name.
//! 3. `cards`: the rows of each member with a changed line, and `moves`: the blocks that go
//!    from one member to a different member.
//! 4. `visible`: the check that each changed line has a row.
//! 5. `shown`: the signs and the boxes of a card.
//! 6. `edges` and `groups`: the uses between the members.
//! 7. `wire`: the JSON form.
//!
//! The build reads no file of the computer. It fails when a changed line has no row.

mod block;
mod boxes;
mod cards;
mod diff;
mod edges;
mod groups;
mod layout;
mod library;
mod members;
mod moves;
mod names;
mod packages;
mod pages;
mod places;
mod project;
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

use std::collections::BTreeMap;

use anyhow::Result;
use semilla_transform::Files;
use semilla_view::IntentView;

use self::cards::Sources;
use self::edges::Edges;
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
    /// [R155-2] A changed line has no row on the page. Or a move has an end with no changed item.
    pub fn page(&self) -> Result<PageFiles> {
        let packages = Packages::of(&[self.old, self.new]);
        let review = Review::of(self.view, self.step)?;
        let (mut project, places) = Project::of(&review, &packages);
        let library = LibraryMembers::add(&self.facts.library, &mut project, &packages);
        let trees = Trees::of(self.old, self.new, self.facts, &project);
        let names = Names::of(self.facts, self.flows, &project, &library);
        let sources = Sources {
            project: &project,
            trees: &trees,
            names: &names,
        };
        let mut cards = sources.cards(&review, &places);
        let moves = sources.moves(&review, &places, &mut cards)?;
        sources.check(&review, &places, &cards, &moves)?;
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
