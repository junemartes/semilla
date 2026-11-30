//! The fixture of the tests of the facts of `use` lines: a crate with two modules and its
//! public `use` lines.

use super::*;
use crate::records::testing::{Compiled, TestExport};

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

/// [R114-6] The name `name` of the crate root from the `use` line at `line` of `src/lib.rs`,
/// as the resolver gives it: the def path of its item, and the glob mark.
pub(super) fn root(name: &'static str, path: &'static str, line: usize, glob: bool) -> TestExport<'static> {
    TestExport {
        module: "demo",
        name,
        path,
        file: "src/lib.rs",
        line,
        glob,
        public: true,
    }
}

/// The names that the `use` lines of `LIB` give to the crate root.
pub(super) fn lib_exports() -> [TestExport<'static>; 4] {
    [
        root("AsCamel", "demo::camel::AsCamel", 3, false),
        root("ToCamel", "demo::camel::ToCamel", 3, false),
        root("ToPascal", "demo::camel::ToPascal", 3, false),
        root("ToSnake", "demo::snake::ToSnake", 4, false),
    ]
}

/// The report and the API level of the step from the fixture crate to the crate with the
/// root `lib` and the module `camel`; `exports`: the names of the `use` lines of `lib`.
/// Each tree has the record of the compiler: the library unit compiles each file, so each `use`
/// line of the crate root gives its names to a different crate.
pub(super) fn run_use_step(lib: &'static str, camel: &'static str, exports: &[TestExport]) -> (StepReport, (&'static str, Vec<String>)) {
    let (_d1, before) = load_files(&files(LIB, CAMEL));
    let (_d2, after) = load_files(&files(lib, camel));
    let old = lib_exports();
    let report = verify_compiled(
        [
            Compiled {
                exports: &old,
                ..public(&[])
            },
            Compiled { exports, ..public(&[]) },
        ],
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
