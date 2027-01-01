//! The tests of batch 10u (design 68).

const U12_OLD: &str = "#[cfg(target_feature = \"sse2\")]\npub fn width() -> u32 {\n    16\n}\n\n#[cfg(not(any(target_feature = \"sse2\", target_feature = \"avx2\")))]\npub fn width() -> u32 {\n    8\n}\n\n#[cfg(all(feature = \"simd\", target_os = \"windows\"))]\npub fn wide() -> u32 {\n    1\n}\n\n#[cfg(feature = \"simd\")]\npub fn simd() -> u32 {\n    2\n}\n\n#[cfg(unix)]\npub fn host() -> u32 {\n    3\n}\n\nmacro_rules! pick { ($($t:tt)*) => { $($t)* }; }\npick! {\n    #[cfg(target_os = \"windows\")]\n    pub fn made() -> u32 { 4 }\n}\n";

fn host() -> std::collections::BTreeSet<String> {
    crate::print_cfg_atoms("debug_assertions\npanic=\"unwind\"\ntarget_arch=\"x86_64\"\ntarget_feature=\"sse2\"\ntarget_os=\"linux\"\nunix\n")
}

// rule+ R68.12-1
#[test]
fn changed_code_under_a_false_target_condition_is_not_checked() {
    let new = U12_OLD.replace("    8\n", "    8 + missing\n").replace("    1\n", "    1 + other\n");
    let (_a, old) = crate::tests::load(U12_OLD);
    let (_b, new) = crate::tests::load(&new);
    let found = crate::target_hidden([&old, &new], &host());
    let lines: Vec<(usize, Vec<usize>)> = found.iter().map(|hidden| (hidden.line, hidden.changed.clone())).collect();
    // The default block (sse2 is true), and a feature with a false target condition.
    assert_eq!(lines, [(6, vec![8]), (11, vec![13])], "{found:?}");
    assert!(
        found[0]
            .text("`x86_64-unknown-linux-gnu`")
            .contains("under `#[cfg(not(any(target_feature = \"sse2\", target_feature = \"avx2\")))]` at src/lib.rs:6 (changed lines: src/lib.rs:8)"),
        "{}",
        found[0].text("x")
    );
}

// rule- R68.12-1
#[test]
fn changed_code_under_a_true_target_condition_or_a_feature_has_no_line() {
    // A true target condition, a feature condition (the check does not decide it), and the
    // input of a macro call.
    let new = U12_OLD
        .replace("    16\n", "    17\n")
        .replace("    2\n", "    5\n")
        .replace("    3\n", "    6\n")
        .replace("{ 4 }", "{ 7 }");
    let (_a, old) = crate::tests::load(U12_OLD);
    let (_b, new) = crate::tests::load(&new);
    assert_eq!(crate::target_hidden([&old, &new], &host()), Vec::new());
}
