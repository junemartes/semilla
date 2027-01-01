//! The semilla data model.
//!
//! This crate is the contract between the parts of semilla:
//! - [`anchor`]: locations in the entity tree.
//! - [`ops`]: the category of a fact, and its compare result.
//! - [`claim`]: steps, groups, and the change set.
//! - [`places`]: line ranges of a file of a tree, and the places of a pair of a tree intent mapping.
//! - [`treeform`] and [`treereview`]: checked tree intent statements and their review data.
//! - [`treebodies`]: body pairs derived from a tree intent mapping.
//! - [`report`]: the verification results.
//! - [`view`]: the data that the UI shows (change tree, flow graphs, workspace graph).

pub mod anchor;
pub mod budget;
pub mod causes;
pub mod claim;
pub mod front;
pub mod macros;
pub mod matcher;
pub mod methodflow;
pub mod namerec;
pub mod names;
mod num;
pub mod ops;
pub mod places;
pub mod report;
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
pub use claim::{AgentFacts, BuildCheck, ChangeSet, Group, GroupKind, IntentFile, NoClaims, Step, TypeCheck, TypeResult};
pub use ops::{Category, Compare};
pub use report::{
    AstEntry, AstMap, AstState, CommentState, EntryKind, Fact, PairBodies, Position, RelatedComment, Report, SiteGroup, StepFacts, StepReport,
};
