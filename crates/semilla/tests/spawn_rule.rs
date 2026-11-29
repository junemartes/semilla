//! The rule of the start of a child process (design 108): no code of Semilla and no handler of
//! a library runs between `fork` and `exec` in a process with more than one thread.
//!
//! The standard library starts a command with `posix_spawn` when the command has no closure, no
//! user or group change, and no `chroot`. That path runs no code of Semilla and no
//! `pthread_atfork` handler in the child. A build gets its set-up from the launcher
//! `semilla-sandbox`, a process with one thread. So the source of Semilla has no closure for the
//! child, no change of the user or the group of a child, and no direct call of `fork`.
//!
//! The test fails for each line of `crates/*/src` with one of the forbidden texts.

use std::path::{Path, PathBuf};

/// The texts that start a child with code between `fork` and `exec`.
const FORBIDDEN: &[&str] = &[
    "pre_exec",
    "before_exec",
    "libc::fork",
    "libc::vfork",
    "libc::clone",
    "SYS_clone",
    "SYS_fork",
];

/// The methods of `CommandExt` that change the user, the group, or the root folder of a child.
/// A call with an argument is forbidden (`meta.uid()` of a file is not a call of them).
const CALLS: &[&str] = &[".uid(", ".gid(", ".groups(", ".chroot("];

/// True if `line` has a forbidden text or a call of a forbidden method.
fn forbidden(line: &str) -> bool {
    FORBIDDEN.iter().any(|text| line.contains(text))
        || CALLS
            .iter()
            .any(|call| line.match_indices(call).any(|(at, _)| !line[at + call.len()..].starts_with(')')))
}

fn rust_files(dir: &Path) -> Vec<PathBuf> {
    let entries = std::fs::read_dir(dir).map(|entries| entries.flatten().map(|entry| entry.path()).collect::<Vec<_>>());
    entries
        .unwrap_or_default()
        .into_iter()
        .flat_map(|path| {
            if path.is_dir() {
                rust_files(&path)
            } else {
                path.extension()
                    .is_some_and(|extension| extension == "rs")
                    .then_some(path)
                    .into_iter()
                    .collect()
            }
        })
        .collect()
}

/// The check finds each form of the rule.
#[test]
fn the_check_finds_each_forbidden_form() {
    assert!(forbidden("unsafe { command.pre_exec(|| Ok(())) };"));
    assert!(forbidden("let pid = unsafe { libc::fork() };"));
    assert!(forbidden("command.uid(1000);"));
    assert!(!forbidden("let owner = meta.uid();"));
    assert!(!forbidden("command.process_group(0).spawn()?;"));
}

#[test]
fn no_child_starts_with_code_between_fork_and_exec() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").canonicalize().unwrap();
    let files: Vec<PathBuf> = std::fs::read_dir(&crates)
        .unwrap()
        .flatten()
        .flat_map(|entry| rust_files(&entry.path().join("src")))
        .collect();
    assert!(
        files.iter().any(|file| file.ends_with("semilla-normal/src/sandbox/launch.rs")),
        "the scan reads the launcher"
    );
    let hits: Vec<String> = files
        .iter()
        .flat_map(|file| {
            let text = std::fs::read_to_string(file).unwrap();
            let hits: Vec<String> = text
                .lines()
                .enumerate()
                .filter(|(_, line)| forbidden(line))
                .map(|(number, line)| format!("{}:{}: {}", file.display(), number + 1, line.trim()))
                .collect();
            hits
        })
        .collect();
    assert!(hits.is_empty(), "code between fork and exec (design 108):\n{}", hits.join("\n"));
}
