//! The result words of a check of two bodies. A line of the text output shows one word for each
//! result, and the cut of a long line keeps each word.

/// The word of a proof: the two bodies are equivalent.
pub const EQUIVALENT: &str = "equivalent";

/// The word of an exact input with two different outcomes.
pub const DIFFERENT: &str = "different";

/// The word of a check with no proof and no exact input.
pub const NOT_DECIDED: &str = "not decided";

/// The word of a body with no check.
pub const NOT_CHECKED: &str = "not checked";

/// The word of a change that the equal-MIR check finds.
pub const MIR_CHANGES: &str = "MIR changes";

/// The result words of a check, one for each kind of result (R66.10-6: a cut of a line keeps
/// them).
pub const RESULT_WORDS: [&str; 5] = [EQUIVALENT, DIFFERENT, NOT_DECIDED, NOT_CHECKED, MIR_CHANGES];
