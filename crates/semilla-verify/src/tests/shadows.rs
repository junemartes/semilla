//! The scenarios of the test of a macro import of a different target and of a rename.

use super::*;

/// The manifest of a crate with the dependency `other`.
const MANIFEST_OTHER: &str = "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n\n[dependencies]\nother = \"1\"\n";

/// A library with a call of `item` and a `write!` call.
const LIB: &str = "use std::fmt::Write;\npub fn show(out: &mut String, n: u32) {\n    item(out, n);\n}\nfn item(out: &mut String, n: u32) {\n    let _ = write!(out, \"{n}\");\n}\n";

/// The lines that import each macro of the crate `other`.
const MACRO_USE: &str = "#[macro_use]\nextern crate other;\n";

/// A bench target with `#[macro_use] extern crate` and a path segment `format`.
const BENCH: [(&str, &str); 1] = [(
    "benches/speed.rs",
    "#[macro_use]\nextern crate other;\nuse other::format::Fixed::*;\nfn main() {}\n",
)];

/// The imports that shadow the standard `write!` macro in the library.
fn shadows() -> [&'static str; 6] {
    [
        "use other::write;\n",
        "use other::{gate, put as write};\n",
        "pub(crate) use other::write;\n",
        "mod inner {\n    use other::write;\n}\n",
        "use other::*;\n",
        MACRO_USE,
    ]
}

/// A function with a `write!` call before the rename of a local.
const EDIT_OLD: &str =
    "use std::fmt::Write;\npub fn f(out: &mut String, a: u32) -> u32 {\n    let b = a;\n    let _ = write!(out, \"{b}\");\n    b\n}\n";

/// The step that renames `item` to `piece` in `head` and `body`, with the files `extra`.
fn run(head: &str, body: &str, extra: &[(&str, &str)]) -> StepReport {
    let bodies = [("demo::piece", equal("n1")), ("demo::show", equal("n1"))];
    let old = format!("{head}{body}");
    let new = old.replace("item(", "piece(");
    let mut before = vec![("Cargo.toml", MANIFEST_OTHER), ("src/lib.rs", old.as_str())];
    let mut after = vec![("Cargo.toml", MANIFEST_OTHER), ("src/lib.rs", new.as_str())];
    before.extend(extra.iter().copied());
    after.extend(extra.iter().copied());
    run_derived_files(&before, &after, &bodies)
}

/// The report has the rename fact of `item` to `piece`.
fn renamed(report: &StepReport) -> bool {
    descriptions(report).iter().any(|d| d.starts_with("renamed `demo::item` → `demo::piece`"))
}

/// The notes of the report, one on each line.
fn notes(report: &StepReport) -> String {
    report.notes.join("\n")
}

/// The facts and the configuration causes of the rename of a local in `EDIT_OLD`.
fn edit(head: &str, extra: &[(&str, &str)]) -> (Vec<semilla_core::report::Fact>, String) {
    let edit_old = EDIT_OLD;
    let edit_new = edit_old
        .replace("let b = a;", "let c = a;")
        .replace("{b}", "{c}")
        .replace("    b\n", "    c\n");
    let (old, new) = (format!("{head}{edit_old}"), format!("{head}{edit_new}"));
    let mut before = vec![("Cargo.toml", MANIFEST_OTHER), ("src/lib.rs", old.as_str())];
    let mut after = vec![("Cargo.toml", MANIFEST_OTHER), ("src/lib.rs", new.as_str())];
    before.extend(extra.iter().copied());
    after.extend(extra.iter().copied());
    let (_d1, old_tree) = load_files(&before);
    let (_d2, new_tree) = load_files(&after);
    (
        run_derived_files(&before, &after, &[("demo::f", equal("n0"))]).facts,
        config_causes(&old_tree, &new_tree),
    )
}

/// A fact of `facts` has the result `code equal`.
fn proved(facts: &[semilla_core::report::Fact]) -> bool {
    facts.iter().any(|f| f.compare == Compare::CodeEqual)
}

/// The spotlight reasons of `facts`, one on each line.
fn spotlight(facts: &[semilla_core::report::Fact]) -> String {
    facts.iter().filter_map(|f| f.spotlight_why.clone()).collect::<Vec<_>>().join("\n")
}

/// A macro import of a different target does not stop a rename.
pub(super) fn an_import_of_a_different_target() {
    let lib = LIB;
    let bench = BENCH;
    // The trial: `#[macro_use] extern crate` in a bench target, and a path segment `format`.
    let report = run("", lib, &bench);
    assert!(renamed(&report), "{report:#?}");
    // The same in a test target, an example, and a binary.
    for file in ["tests/it.rs", "examples/demo.rs", "src/bin/tool.rs"] {
        let report = run("", lib, &[(file, "#[macro_use]\nextern crate other;\nuse other::write;\nfn main() {}\n")]);
        assert!(renamed(&report), "{file}: {report:#?}");
    }
    // A segment in the middle of a path brings no name. An alias and a group name bring one.
    let report = run("use other::format::Thing;\nuse other::write::{self as w, vec as list};\n", lib, &[]);
    assert!(renamed(&report), "{report:#?}");
}

/// A real shadow in the library stops the proof of an edit, with the cause.
pub(super) fn a_real_shadow_stops_the_proof_of_an_edit() {
    let bench = BENCH;
    let shadows = shadows();
    // A real shadow in the library continues to stop the proof of an edit, with the cause. An
    // import of a different target does not.
    for head in shadows {
        let (facts, causes) = edit(head, &[]);
        assert!(
            proved(&facts) && spotlight(&facts).is_empty() && causes.contains("`write!` in `demo::f` (Semilla cannot see into it)"),
            "{head}: {facts:#?}"
        );
    }
    let (facts, causes) = edit("use other::format::Thing;\n", &bench);
    assert!(proved(&facts) && spotlight(&facts).is_empty() && causes.is_empty(), "{facts:#?}");
    // A `pub use` of a different workspace target can give the name to each crate.
    let (facts, causes) = edit("", &[("src/bin/tool.rs", "pub use other::write;\nfn main() {}\n")]);
    assert!(proved(&facts) && !causes.is_empty(), "{facts:#?}");
}

/// A rename with a real shadow, and a call that Semilla cannot see into, has the rename fact.
pub(super) fn a_rename_with_a_real_shadow() {
    let lib = LIB;
    let shadows = shadows();
    // A rename with a real shadow. Design 35: the compare with the rename map is the result
    // for the checked configurations. A macro call that Semilla cannot see into, with the name
    // in its tokens, does not stop the derivation.
    for head in shadows {
        let report = run(head, lib, &[]);
        assert!(renamed(&report), "{head}: {report:#?}");
        let report = run(
            head,
            &lib.replace("    item(out, n);\n", "    let _ = write!(out, \"{}\", item(out, n) == ());\n"),
            &[],
        );
        assert!(renamed(&report) && notes(&report).is_empty(), "{head}: {report:#?}");
    }
}

/// A pair with a known cause says the cause.
pub(super) fn a_pair_says_its_cause() {
    // Batch 5x, part C: a pair with a known cause and no second change in its step does not
    // say "own step". It says the cause.
    let pair = semilla_core::PairWarning {
        old: "demo::item".into(),
        new: "demo::piece".into(),
        similarity: 0.9,
        claims: vec![],
        refusal: None,
        reviewer: None,
        resolves: vec![],
        stopped: Some("the cause".into()),
    };
    assert_eq!(
        pair.text(),
        "`demo::item` (removed) and `demo::piece` (added) are 90% similar: they can be one item with a new name and a second change. Semilla does not derive one item: the cause"
    );
}

/// A module file of two crate roots has the imports of the two roots. The caller keeps the
/// temporary folder.
pub(super) fn a_module_file_of_two_roots() -> tempfile::TempDir {
    let macro_use = MACRO_USE;
    // A module file of two crate roots has the imports of the two roots.
    let shared = "use std::fmt::Write;\npub fn show(out: &mut String, n: u32) {\n    item(out, n);\n}\nfn item(out: &mut String, n: u32) {\n    let _ = write!(out, \"{n}\");\n}\n";
    let files = |text: &str| -> Vec<(String, String)> {
        vec![
            ("Cargo.toml".to_string(), MANIFEST_OTHER.to_string()),
            ("src/lib.rs".to_string(), "pub mod util;\n".to_string()),
            ("src/main.rs".to_string(), format!("{macro_use}mod util;\nfn main() {{}}\n")),
            ("src/util.rs".to_string(), text.to_string()),
        ]
    };
    let (dir, both) = load_files(&files(shared).iter().map(|(a, b)| (a.as_str(), b.as_str())).collect::<Vec<_>>());
    let mut roots = BTreeMap::new();
    crate::srcconfig::file_roots(&both, &mut roots);
    let names = |file: &str| {
        roots
            .get(file)
            .map_or_default(|set: &std::collections::BTreeSet<String>| set.iter().cloned().collect::<Vec<_>>().join(" "))
    };
    assert_eq!(
        (names("src/lib.rs"), names("src/main.rs"), names("src/util.rs")),
        ("src/lib.rs".to_string(), "src/main.rs".to_string(), "src/lib.rs src/main.rs".to_string())
    );
    dir
}

/// A caller with a macro call or an attribute that Semilla cannot see into has the rename fact.
pub(super) fn a_caller_with_an_opaque_call() {
    let lib = LIB;
    // A caller with a macro call that Semilla cannot see into: a text with only the new name
    // has no edit. A renamed name in the tokens of the call does not stop the rename: the
    // compare of the compiled code decides (design 35).
    let caller = lib.replace("    item(out, n);\n", "    other::gate!(n);\n    item(out, n);\n");
    let report = run("", &caller, &[]);
    assert!(renamed(&report), "{report:#?}");
    let inside = lib.replace("    item(out, n);\n", "    other::gate!(item(out, n));\n");
    let report = run("", &inside, &[]);
    assert!(renamed(&report) && notes(&report).is_empty(), "{report:#?}");
    // An attribute that Semilla cannot see into, and a `cfg` attribute in the body: the
    // compare decides (design 35), so Semilla derives the rename.
    for form in [
        "    #[other::watch]\n    item(out, n);\n",
        "    #[cfg(windows)]\n    let piece = |_: &mut String, _: u32| {};\n    item(out, n);\n",
    ] {
        let report = run("", &lib.replace("    item(out, n);\n", form), &[]);
        assert!(renamed(&report), "{form}: {report:#?}");
    }
}

/// A condition in a body that has the name is in the note of the rename fact.
pub(super) fn a_condition_with_the_name() {
    // A condition in a body that has the name: the note of the rename fact names it.
    let before = "fn item() {}\npub fn run() {\n    #[cfg(windows)]\n    let _piece = 1;\n    item();\n}\n";
    let body = |name: &str, stopped: &[&str]| BodyComparison {
        graphs: Vec::new(),
        name: name.into(),
        span: None,
        status: equal("n1"),
        config: Vec::new(),
        differs_in: Vec::new(),
        equal_in: Vec::new(),
        stopped: stopped.iter().map(std::string::ToString::to_string).collect(),
        range: None,
        elements: None,
    };
    let report = run_derived_with(
        before,
        &before.replace("item", "piece"),
        &Comparisons(vec![body("demo::piece", &[]), body("demo::run", &["#[cfg(windows)]"])]),
    );
    assert_eq!(descriptions(&report), ["renamed `demo::item` → `demo::piece`"], "{report:#?}");
    assert_eq!(
        (report.facts[0].compare, report.facts[0].note.as_deref()),
        (
            Compare::CodeEqual,
            Some("this body uses `#[cfg(windows)]`, which Semilla did not check (`demo::run`)")
        ),
        "{report:#?}"
    );
}
