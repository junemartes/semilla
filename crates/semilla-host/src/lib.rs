//! What Semilla needs from the machine to start a program: the sandbox of each build, type check,
//! and language server ([`sandbox`]), the toolchain and the environment of a build command
//! ([`toolchain`]), and the cargo commands that need no driver ([`cargo`]). It knows nothing about
//! the records of a compiler.

pub mod cargo;
pub mod sandbox;
pub mod toolchain;
