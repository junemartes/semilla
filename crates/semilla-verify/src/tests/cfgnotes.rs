//! The scenarios of the test of a `cfg` attribute in a changed body.

use super::*;

/// The function of the step before an edit.
const BASE: &str = "pub fn f(a: u64) -> u64 {\n    let b = a;\n    b\n}\n";

/// A fact of `facts` has the result `code equal`.
fn proved(facts: &[semilla_core::report::Fact]) -> bool {
    facts.iter().any(|f| f.compare == Compare::CodeEqual)
}

/// The spotlight reasons of `facts`, one on each line.
fn spotlight(facts: &[semilla_core::report::Fact]) -> String {
    facts.iter().filter_map(|f| f.spotlight_why.clone()).collect::<Vec<_>>().join("\n")
}

/// A `cfg` attribute on a statement or a block of a changed body is a note, and an edit
/// in a comment keeps the proof.
pub(super) fn statement_attributes() {
    // An honest rewrite, with a free attribute and macros of the standard library.
    let (facts, causes) = source_config_facts(
        BASE,
        "pub fn f(a: u64) -> u64 {\n    #[allow(unused)]\n    let c = a;\n    debug_assert!(c == a, \"{}\", format!(\"{c}\"));\n    c\n}\n",
    );
    assert!(
        proved(&facts) && spotlight(&facts).is_empty() && causes.is_empty() && fact_notes(&facts).is_empty(),
        "{facts:#?}"
    );

    // A statement with a `cfg` attribute.
    let (facts, causes) = source_config_facts(
        BASE,
        "pub fn f(a: u64) -> u64 {\n    #[cfg(not(debug_assertions))]\n    return 0;\n    let b = a;\n    b\n}\n",
    );
    assert!(
        proved(&facts) && spotlight(&facts).is_empty() && causes.contains("`#[cfg(not(debug_assertions))]` in `demo::f`"),
        "{facts:#?}"
    );
    // The use is a note under each fact of the body. The note asks for no reason.
    assert!(
        facts
            .iter()
            .all(|f| f.note.as_deref() == Some("this body uses `#[cfg(not(debug_assertions))]`, which Semilla did not check (`demo::f`)")),
        "{facts:#?}"
    );

    // A `cfg` attribute with no edit, in a body with an edit: the proof of the edit is for one
    // configuration only.
    let old = "pub fn f(a: u64) -> u64 {\n    let mut b = a;\n    #[cfg(windows)]\n    {\n        b += 1;\n    }\n    b\n}\n";
    let (facts, causes) = source_config_facts(old, &old.replace("    b\n}", "    a\n}"));
    assert!(proved(&facts) && spotlight(&facts).is_empty() && !causes.is_empty(), "{facts:#?}");
    // The spotlight is only for an edit in the statement with the attribute (batch 5o, A4).
    let (facts, causes) = source_config_facts(old, &old.replace("b += 1;", "b += 2;"));
    assert!(
        proved(&facts) && spotlight(&facts).is_empty() && causes.contains("`#[cfg(windows)]` in `demo::f`"),
        "{facts:#?}"
    );
    let (facts, causes) = source_config_facts(old, &old.replace("    #[cfg(windows)]\n", "    b += 0;\n    #[cfg(windows)]\n"));
    assert!(proved(&facts) && spotlight(&facts).is_empty() && !causes.is_empty(), "{facts:#?}");
    // An attribute above the changed block. The note names each condition of the body.
    let old = "pub fn f(a: u64) -> u64 {\n    #[cfg(unix)]\n    let quick = 1;\n    #[cfg(windows)]\n    {\n        let b = a;\n        return b;\n    }\n    let c = a;\n    c\n}\n";
    let (facts, causes) = source_config_facts(old, &old.replace("        let b = a;\n        return b;\n", "        return a;\n"));
    assert!(
        proved(&facts) && spotlight(&facts).is_empty() && causes.contains("`#[cfg(windows)]` in `demo::f`"),
        "{facts:#?}"
    );
    assert!(
        facts
            .iter()
            .all(|f| f.note.as_deref() == Some("this body uses `#[cfg(unix)]`, `#[cfg(windows)]`, which Semilla did not check (`demo::f`)")),
        "{facts:#?}"
    );
    let (facts, causes) = source_config_facts(old, &old.replace("    let c = a;\n    c\n", "    a\n"));
    assert!(proved(&facts) && spotlight(&facts).is_empty() && !causes.is_empty(), "{facts:#?}");
    // An edit only in a comment: the tokens are the same, so the proof stays.
    let (facts, causes) = source_config_facts(old, &old.replace("    let c = a;\n", "    // A note.\n    let c = a;\n"));
    assert!(
        spotlight(&facts).is_empty() && causes.is_empty() && fact_notes(&facts).is_empty(),
        "{facts:#?}"
    );
}

/// A `cfg` or a `cfg_attr` attribute on the function selects the full function.
pub(super) fn function_attributes() {
    // A `cfg` attribute on the function selects the full function: each build with the body has
    // the same body.
    let (facts, causes) = source_config_facts(
        &format!("#[cfg(unix)]\n{BASE}"),
        "#[cfg(unix)]\npub fn f(a: u64) -> u64 {\n    let c = a;\n    c\n}\n",
    );
    assert!(proved(&facts) && causes.is_empty() && fact_notes(&facts).is_empty(), "{facts:#?}");
    let (facts, causes) = source_config_facts(
        &format!("#[cfg_attr(unix, inline)]\n{BASE}"),
        "#[cfg_attr(unix, inline)]\npub fn f(a: u64) -> u64 {\n    let c = a;\n    c\n}\n",
    );
    // `inline` under `cfg_attr` is in the allow list (batch 5o, A5). `no_mangle` is not.
    assert!(
        proved(&facts) && spotlight(&facts).is_empty() && causes.is_empty() && fact_notes(&facts).is_empty(),
        "{facts:#?}"
    );
    let (facts, causes) = source_config_facts(
        &format!("#[cfg_attr(unix, no_mangle)]\n{BASE}"),
        "#[cfg_attr(unix, no_mangle)]\npub fn f(a: u64) -> u64 {\n    let c = a;\n    c\n}\n",
    );
    assert!(proved(&facts) && !causes.is_empty(), "{facts:#?}");
}

/// A macro of the workspace with a `cfg` attribute is a cause, and a free macro is not.
pub(super) fn workspace_macros() {
    // A macro of the workspace with a `cfg` attribute in its definition, also through a second
    // macro.
    let macros = "macro_rules! rel { ($e:expr) => { #[cfg(not(debug_assertions))] { $e } }; }\nmacro_rules! outer { ($e:expr) => { rel!($e) }; }\n";
    let (facts, causes) = source_config_facts(
        &format!("{macros}{BASE}"),
        &format!("{macros}pub fn f(a: u64) -> u64 {{\n    outer!(return 0);\n    let b = a;\n    b\n}}\n"),
    );
    assert!(
        proved(&facts) && spotlight(&facts).is_empty() && causes.contains("`outer! (rel! (#[cfg(not(debug_assertions))]))` in `demo::f`"),
        "{facts:#?}"
    );
    // A free macro of the workspace does not stop the proof.
    let free = "macro_rules! twice { ($e:expr) => { $e + $e }; }\n";
    let (facts, causes) = source_config_facts(
        &format!("{free}pub fn f(a: u64) -> u64 {{\n    let b = twice!(a);\n    b\n}}\n"),
        &format!("{free}pub fn f(a: u64) -> u64 {{\n    let c = twice!(a);\n    c\n}}\n"),
    );
    assert!(proved(&facts) && causes.is_empty() && fact_notes(&facts).is_empty(), "{facts:#?}");
}

/// Semilla cannot see into a macro or an attribute of another crate.
pub(super) fn foreign_macros() {
    // Semilla cannot see into a macro or an attribute of another crate.
    let (facts, causes) = source_config_facts(BASE, "pub fn f(a: u64) -> u64 {\n    other::gate!(return 0);\n    let b = a;\n    b\n}\n");
    assert!(
        proved(&facts)
            && spotlight(&facts).is_empty()
            && causes.contains("`gate!` in `demo::f` (Semilla cannot see into it)")
            && fact_notes(&facts).is_empty(),
        "{facts:#?}"
    );
    let (facts, causes) = source_config_facts(
        BASE,
        "pub fn f(a: u64) -> u64 {\n    cfg_select! { debug_assertions => {} _ => { return 0; } }\n    let b = a;\n    b\n}\n",
    );
    assert!(
        proved(&facts) && spotlight(&facts).is_empty() && causes.contains("`cfg_select!` in `demo::f`"),
        "{facts:#?}"
    );
    let (facts, causes) = source_config_facts(BASE, "pub fn f(a: u64) -> u64 {\n    #[other::gate]\n    let c = a;\n    c\n}\n");
    assert!(
        proved(&facts) && spotlight(&facts).is_empty() && causes.contains("`#[other::gate]` in `demo::f` (Semilla cannot see into it)"),
        "{facts:#?}"
    );
    // A macro of another crate can have the name of a standard macro.
    let glob = "use other::*;\n";
    let (facts, causes) = source_config_facts(
        &format!("{glob}{BASE}"),
        &format!("{glob}pub fn f(a: u64) -> u64 {{\n    let c = a;\n    println!(\"{{c}}\");\n    c\n}}\n"),
    );
    assert!(
        proved(&facts) && spotlight(&facts).is_empty() && causes.contains("`println!` in `demo::f` (Semilla cannot see into it)"),
        "{facts:#?}"
    );
    let import = "use other::gate as vec;\n";
    let (facts, causes) = source_config_facts(
        &format!("{import}{BASE}"),
        &format!("{import}pub fn f(a: u64) -> u64 {{\n    let c = a;\n    let _ = vec![c];\n    c\n}}\n"),
    );
    assert!(
        proved(&facts) && spotlight(&facts).is_empty() && causes.contains("`vec!` in `demo::f` (Semilla cannot see into it)"),
        "{facts:#?}"
    );

    // A body with no text edit keeps its status.
    let old = "pub fn f(a: u64) -> u64 {\n    #[cfg(windows)]\n    return 0;\n    a\n}\npub fn g() {}\n";
    let (facts, causes) = source_config_facts(old, &old.replace("pub fn g() {}", "pub fn g() {\n}"));
    assert!(
        spotlight(&facts).is_empty() && causes.is_empty() && fact_notes(&facts).is_empty(),
        "{facts:#?}"
    );
}
