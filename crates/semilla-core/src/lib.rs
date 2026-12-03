//! The semilla data model.
//!
//! This crate is the contract between the parts of semilla:
//! - [`anchor`]: locations in the entity tree.
//! - [`ops`]: the rule table of all claim operations.
//! - [`claim`]: claims, steps, groups, subgroups, and the change set.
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
pub mod namerec;
pub mod names;
mod num;
pub mod ops;
pub mod report;
pub mod run;
pub mod stored;
pub mod tasks;
pub mod text;
pub mod timing;
pub mod treebodies;
pub mod treeform;
pub mod treejudge;
pub mod view;

pub use anchor::{Anchor, Segment};
pub use claim::{
    AfterCommit, AgentFacts, BuildCheck, ChangeSet, Claim, FailedConfig, Group, GroupKind, IntentFile, PairRefusal, Role, Step, Subgroup,
};
pub use ops::{Category, Compare, OpInfo, OpKind, OpLevel};
pub use report::{
    AgentFact, AstEntry, AstMap, AstState, BodyCover, ClaimResult, ClaimStatus, CommentState, CoverState, EntryKind, Fact, Gap, IntentClaim,
    IntentResult, LineCounts, NodeMir, PairBodies, PairWarning, Place, Position, RelatedComment, Report, SiteGroup, StepReport, Tag, Uncovered, View,
};
