//! SMT checks for semilla.
//!
//! The crate checks the MIR of the compiler with a Z3 process:
//!
//! - [`mir`] compares two versions of a body, and checks the claims and the properties of an
//!   intent file on the MIR of each version.
//! - [`budget`] counts the solver steps of a check.
//! - [`Solver`] sends the queries to the Z3 process.

pub mod budget;
pub mod mir;
mod solver;

pub use solver::{DEFAULT_SEED, DEFAULT_TIMEOUT, SOLVER_ENV, Solver, TOOLS_PATH};
