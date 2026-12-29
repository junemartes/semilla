//! The programs of the languages that cargo does not build.
//!
//! A program of a language is on the computer of the user, and Semilla starts it in the sandbox of a
//! check build. Two parts of Semilla use such programs: the graph page asks the language servers for
//! names and types, and the check of a step asks the compilers for errors.
//!
//! - [`wanted`]: the search for a program.
//! - [`setup`]: how a program runs, and what it can read and write.
//! - [`go`], [`python`], [`typescript`]: what the two parts know about one language.
//! - [`check`]: the type check of a step.
//! - [`paths`]: the rules for a path in a tree.

pub mod check;
pub mod go;
pub mod paths;
pub mod python;
pub mod setup;
mod standard;
pub mod typescript;
pub mod wanted;
