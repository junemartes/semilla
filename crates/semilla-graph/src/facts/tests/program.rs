//! The search for the program.

use std::ffi::OsStr;
use std::path::Path;

use super::fake::script;
use crate::facts::Program;

/// Makes a program that gives a version, and a proxy that has no program behind it.
fn programs(root: &Path) {
    script(&root.join("named/analyzer"), "#!/bin/sh\necho named $1\n");
    script(&root.join("toolchain/bin/rust-analyzer"), "#!/bin/sh\necho component\n");
    script(&root.join("proxy/rust-analyzer"), "#!/bin/sh\necho 'no component' >&2; exit 1\n");
    script(&root.join("path/rust-analyzer"), "#!/bin/sh\necho path\n");
}

#[test]
fn the_named_program_comes_before_the_component_and_the_search_path() {
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path();
    programs(root);
    let folders = std::env::join_paths([root.join("proxy"), root.join("path")]).unwrap();
    let version = |named: Option<&str>, toolchain: &str| {
        let named = named.map(|path| root.join(path).into_os_string());
        Program::search(named.as_deref(), &root.join(toolchain), &folders).map(|program| program.version)
    };
    assert_eq!(version(Some("named/analyzer"), "toolchain").unwrap(), "named --version");
    assert_eq!(version(None, "toolchain").unwrap(), "component");
    assert_eq!(version(None, "other").unwrap(), "path", "the proxy gives no version");
    let error = version(Some("proxy/rust-analyzer"), "toolchain").unwrap_err();
    assert!(error.to_string().starts_with("SEMILLA_RUST_ANALYZER names the program"), "{error}");
}

#[test]
fn a_missing_program_gives_the_command_that_adds_it() {
    let folder = tempfile::tempdir().unwrap();
    let error = Program::search(None, folder.path(), OsStr::new("")).unwrap_err().to_string();
    assert!(
        error.starts_with("cannot find rust-analyzer. Run `rustup component add rust-analyzer "),
        "{error}"
    );
}
