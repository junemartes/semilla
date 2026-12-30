//! [R75.1-1] The suggested test of each sure difference (design 75). A child module of the
//! oracle.
//!
//! The decision of the user (2026-11-26): "I think the probe can suggest a test to write to
//! detect the difference. It should not manually do it." Semilla never builds or runs the code
//! of the user in a step: the model gives the input and the outcomes, and this module gives each
//! difference the text of a test (`semilla_core::run::suggest`) with its place and its command.

use super::NormalOracle;

impl NormalOracle {}
