//! The semilla data model.
//!
//! This crate is the contract between the parts of semilla:
//! - [`anchor`]: locations in the entity tree.
//! - [`ops`]: the rule table of all claim operations.
//! - [`claim`]: claims, steps, groups, subgroups, and the change set.
//! - [`places`]: line ranges of a file of a tree, and the places of a pair of a tree intent mapping.
//! - [`treeform`] and [`treereview`]: checked tree intent statements and their review data.
//! - [`treebodies`]: body pairs derived from a tree intent mapping.
//! - [`report`]: the verification results.
//! - [`view`]: the data that the UI shows (change tree, flow graphs, workspace graph).

pub mod anchor;
pub mod budget;
pub mod causes;
pub mod claim;
pub mod doctests;
pub mod explain;
pub mod front;
pub mod frontnames;
pub mod macros;
pub mod matcher;
pub mod methodflow;
pub mod namerec;
pub mod names;
mod num;
pub mod ops;
pub mod places;
pub mod report;
pub mod run;
pub mod stored;
pub mod tasks;
pub mod text;
pub mod timing;
pub mod treebodies;
pub mod treedefs;
pub mod treeform;
mod treegraph;
pub mod treeimages;
pub mod treejudge;
pub mod treeorigins;
pub mod treereview;
pub mod view;

pub use anchor::{Anchor, Segment};
pub use claim::{AgentFacts, BuildCheck, ChangeSet, Claim, Group, GroupKind, IntentFile, Role, Step, Subgroup, TypeCheck, TypeResult};
pub use ops::{Category, Compare, OpInfo, OpKind, OpLevel};
pub use report::{
    AgentFact, AstEntry, AstMap, AstState, BodyCover, ClaimResult, ClaimStatus, CommentState, CoverState, EntryKind, Fact, Gap, IntentResult,
    LineCounts, PairBodies, Place, Position, RelatedComment, Report, SiteGroup, StepReport, Tag, Uncovered, View,
};
