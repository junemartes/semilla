//! The folds of the review view (see `viewbody.rs`): a run of removed lines above a limit and
//! moved code above a limit fold; each new line prints.

/// The lines that the review view folds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ViewFold {
    /// The default: removed code above a limit, and old code that a statement carries with no
    /// change. Each new line prints.
    #[default]
    Removed,
    /// Only old code that a statement carries with no change: each removed line prints too.
    Carried,
    /// The short form: also new code above a limit, long new doc texts, and new tables of
    /// literals.
    Large,
}

impl ViewFold {
    /// True if the view folds the lines of one side (`old`) of new or removed code.
    pub(crate) fn folds(self, old: bool) -> bool {
        match self {
            ViewFold::Removed => old,
            ViewFold::Carried => false,
            ViewFold::Large => true,
        }
    }

    /// The words after the count of a fold of removed lines: the command that prints them.
    pub(crate) fn tail(self, old: bool) -> &'static str {
        if old && self == ViewFold::Removed {
            " (`review --full` prints them)"
        } else {
            ""
        }
    }
}
