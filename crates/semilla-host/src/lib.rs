//! What Semilla needs from the machine to start a program: the sandbox of each build, type check,
//! and language server ([`sandbox`]), and the toolchain and the environment of a build command
//! ([`toolchain`]). Each language uses this crate. It knows nothing about the records of a
//! compiler.

pub mod sandbox;
pub mod toolchain;
