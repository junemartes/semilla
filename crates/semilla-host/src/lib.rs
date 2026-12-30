//! What Semilla needs from the machine to start a program: the sandbox of each build, type check,
//! and language server ([`sandbox`]), the toolchain and the environment of a build command
//! ([`toolchain`]), and the cargo commands that need no driver ([`cargo`]). The crate also holds
//! the digests that name a stored value ([`digest`]). It knows nothing about the records of a
//! compiler.

pub mod cargo;
pub mod digest;
pub mod sandbox;
pub mod toolchain;
