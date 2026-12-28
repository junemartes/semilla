//! The graph view of a review.
//!
//! The view has a map of the project and one card for each item. A card shows the code as boxes
//! that follow the control flow, with less text than the source. The view never decides a fact
//! of the check: it shows the checked diff of an intent file.
//!
//! - [`facts`]: what the language servers know about the names and the types of the two trees.
//! - [`flow`]: the boxes and the signs of one source file, from its syntax tree.
//! - [`flows`]: the flow of each file of a step, on all threads.
//! - [`build`]: the data of the page from the checked diff, the trees, the facts, and the flows.
//! - [`page`]: the files that the web page reads.
//!
//! The view works with no facts: then a name has no link and each call shows.

pub mod build;
pub mod facts;
pub mod flow;
pub mod flows;
pub mod page;
mod paths;
mod tree;
