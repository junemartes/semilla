//! The fixture of the tests of a bench target with the name of the package: the bench reads
//! the text of the library file.

use super::*;

const BENCH: &str = "const DATA: &[u8] = include_bytes!(\"../src/lib.rs\");\nfn main() {\n    let _ = (DATA.len(), demo::f(1));\n}\n";

/// A package with the library `lib` and the bench `demo`, in a new temporary folder.
pub(super) fn bench_tree(lib: &str) -> (tempfile::TempDir, Workspace) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("src")).unwrap();
    std::fs::create_dir_all(dir.path().join("benches")).unwrap();
    std::fs::write(
        dir.path().join("Cargo.toml"),
        format!("{MANIFEST}\n[[bench]]\nname = \"demo\"\nharness = false\n"),
    )
    .unwrap();
    std::fs::write(dir.path().join("src/lib.rs"), lib).unwrap();
    std::fs::write(dir.path().join("benches/demo.rs"), BENCH).unwrap();
    let ws = Workspace::load_for_tests(dir.path()).unwrap();
    (dir, ws)
}

/// The report of the step from `old` to `new`, with the status `f` of the library function.
/// The MIR names of the bench start with its crate name, which is the name of the library.
pub(super) fn run_bench_step(old: &Workspace, new: &Workspace, f: BodyStatus) -> StepReport {
    let at = |line: usize| Some(("benches/demo.rs".to_string(), line));
    let facts = vec![
        BodyFacts {
            name: "demo::DATA".into(),
            span: at(1),
            ..Default::default()
        },
        BodyFacts {
            name: "demo::main".into(),
            span: at(2),
            ..Default::default()
        },
    ];
    let bodies = vec![("demo::f", f), ("demo::DATA", different(false)), ("demo::main", different(false))];
    let step = step(Vec::new());
    crate::verify_step_with(
        &StepInput {
            step: &step,
            before: old,
            after: new,
        },
        &StatusFacts(bodies, facts),
        &NoOracle,
        true,
    )
    .report
}
