//! The shared name lists of the checks with no compiler data (batch 10n, design 65.4).
//!
//! Phase 1 of a step and the syntax-only check (R83.1-3) have no data of the compiler: they read
//! the text of the source. Before design 83 this was the default mode, and the registry of the
//! name lists keeps the kind name `default mode`. Some of the rules need the meaning of a name
//! that the language or the standard library gives: a crate of the standard library, a macro of
//! the standard prelude. Each such list is a fact of the language or of the tool chain, and it is
//! here, one list for each concept. Before batch
//! 10n, six macro lists in five files had different contents.
//!
//! Each list of the source (`&[&str]`, `[&str; N]`, and each `matches!` of three or more
//! names) has an entry in the registry `docs/name-lists.md` with its reason; the test
//! `crates/semilla/tests/names.rs` fails for a list with no entry (R65.5-1).

/// The crates of the standard library (a fact of the tool chain). The MIR driver does not use
/// this list: it asks the compiler for the crates of the sysroot (R65.3-1).
pub const STD_CRATES: &[&str] = &["core", "alloc", "std", "proc_macro", "test"];

/// True for the name of a crate of the standard library.
#[must_use]
pub fn is_std_crate(name: &str) -> bool {
    STD_CRATES.contains(&name)
}

/// The macros of the standard prelude whose input is a list of expressions (`println!("{}", x)`,
/// design 4.1). Each crate can call them with no `use` (design 38.7). A local `macro_rules!` with
/// one of these names replaces the macro for each call in its scope.
const EXPRESSION_MACROS: &[&str] = &[
    "assert",
    "assert_eq",
    "assert_ne",
    "debug_assert",
    "debug_assert_eq",
    "debug_assert_ne",
    "vec",
    "format",
    "format_args",
    "write",
    "writeln",
    "print",
    "println",
    "eprint",
    "eprintln",
    "panic",
    "unreachable",
    "unimplemented",
    "todo",
    "dbg",
];

/// The macros of the standard prelude that read a file at build time.
const FILE_MACROS: &[&str] = &["include", "include_str", "include_bytes"];

/// True for a macro of the standard prelude whose input is a list of expressions.
#[must_use]
pub fn has_expressions(name: &str) -> bool {
    EXPRESSION_MACROS.contains(&name)
}

/// True for a macro of the standard prelude that reads a file at build time.
#[must_use]
pub fn reads_file(name: &str) -> bool {
    FILE_MACROS.contains(&name)
}

#[cfg(test)]
mod tests {
    use super::*;

    // rule+ R65.4-1
    // rule- R65.4-1
    #[test]
    fn each_question_has_its_own_shared_list() {
        assert!(has_expressions("println") && !reads_file("println"));
        assert!(reads_file("include_str") && !has_expressions("include_str"));
        assert!(is_std_crate("alloc"));
        // The negative case: a standard macro with no such fact, and names that no list has.
        for name in ["concat", "my_assert", "serde", "hashbrown"] {
            assert!(!has_expressions(name) && !reads_file(name) && !is_std_crate(name), "{name}");
        }
    }
}
