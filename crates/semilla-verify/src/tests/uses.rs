//! The fixture of the tests of the facts of `use` lines: a crate with two modules and its
//! public `use` lines.

use super::*;

pub(super) const LIB: &str = "mod camel;\nmod snake;\npub use camel::{AsCamel, ToCamel, ToPascal};\npub use snake::ToSnake;\n";
pub(super) const CAMEL: &str =
    "use std::fmt;\npub struct AsCamel;\npub trait ToCamel {}\npub trait ToPascal {}\npub fn show(_: &dyn fmt::Debug) {}\n";
const SNAKE: &str = "pub trait ToSnake {}\npub trait Other {}\n";

/// The files of the crate with the root `lib` and the module `camel`.
fn files(lib: &'static str, camel: &'static str) -> [(&'static str, &'static str); 4] {
    [
        ("Cargo.toml", MANIFEST),
        ("src/lib.rs", lib),
        ("src/camel.rs", camel),
        ("src/snake.rs", SNAKE),
    ]
}

/// The report and the API level of the step from the fixture crate to the crate with the
/// root `lib` and the module `camel`.
/// Each tree has the record of the compiler: the library unit compiles each file, so each `use`
/// line of the crate root gives its names to a different crate.
pub(super) fn run_use_step(lib: &'static str, camel: &'static str) -> (StepReport, (&'static str, Vec<String>)) {
    let (_d1, before) = load_files(&files(LIB, CAMEL));
    let (_d2, after) = load_files(&files(lib, camel));
    let report = verify_compiled(
        [public(&[]), public(&[])],
        [&before, &after],
        &step(Vec::new()),
        &FakeBodies(BTreeMap::new()),
        true,
    );
    let level = crate::api_level(
        &semilla_syntax::diff(&before, &after, &semilla_syntax::Renames::default()),
        &before,
        &after,
    );
    (report, level)
}
