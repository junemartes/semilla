//! The copy, the digest, and the key of the source trees.

use std::path::Path;

use crate::facts::FactKey;
use crate::facts::program::Workplace;
use crate::facts::trees::Tree;

/// Writes the files into a new folder.
pub(in crate::facts) fn tree(files: &[(&str, &str)]) -> tempfile::TempDir {
    let folder = tempfile::tempdir().unwrap();
    for (path, text) in files {
        write(&folder.path().join(path), text);
    }
    folder
}

pub(in crate::facts) fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// The files of the copy that [`Tree::copy`] makes.
fn copied(folder: &Path, project_code: bool) -> Vec<String> {
    let to = tempfile::tempdir().unwrap();
    Tree::read(folder).unwrap().copy(&to.path().join("copy"), project_code).unwrap();
    let copy = Tree::read(&to.path().join("copy")).unwrap();
    copy.files().map(|path| path.display().to_string()).collect()
}

/// Each file that can name a program for rust-analyzer stays out of the copy.
#[test]
fn a_copy_has_no_settings_of_rust_analyzer() {
    let folder = tree(&[
        ("rust-analyzer.toml", ""),
        ("rust-project.json", ""),
        (".rust-project.json", ""),
        ("member/rust-analyzer.toml", ""),
        (".git/HEAD", ""),
        ("src/lib.rs", ""),
        (".cargo/config.toml", ""),
    ]);
    assert_eq!(copied(folder.path(), true), [".cargo/config.toml", "src/lib.rs"]);
}

#[test]
fn a_copy_for_a_run_with_no_project_code_has_no_cargo_configuration() {
    let folder = tree(&[(".cargo/config.toml", ""), ("member/.cargo/config", ""), ("member/src/lib.rs", "")]);
    assert_eq!(copied(folder.path(), false), ["member/src/lib.rs"]);
}

/// A lock file that is a link stays a link, and nothing writes to the place that it names.
#[test]
fn a_copy_gets_an_empty_lock_file_only_when_the_tree_has_none() {
    let (folder, to) = (tree(&[("Cargo.toml", "")]), tempfile::tempdir().unwrap());
    let copy = |name: &str| Workplace::copy(&Tree::read(folder.path()).unwrap(), &to.path().join(name), true).unwrap();
    copy("none");
    assert_eq!(std::fs::read_to_string(to.path().join("none/Cargo.lock")).unwrap(), "");
    let outside = to.path().join("outside");
    std::os::unix::fs::symlink(&outside, folder.path().join("Cargo.lock")).unwrap();
    copy("link");
    assert_eq!(std::fs::read_link(to.path().join("link/Cargo.lock")).unwrap(), outside);
    assert!(!outside.exists());
}

/// The digest changes with a name and with a content, and not with the place of the folder.
#[test]
fn the_digest_is_the_identity_of_the_files() {
    let digest = |files: &[(&str, &str)]| Tree::read(tree(files).path()).unwrap().digest().unwrap();
    let first = digest(&[("a.rs", "one"), ("b.rs", "two")]);
    assert_eq!(digest(&[("a.rs", "one"), ("b.rs", "two")]), first);
    assert_ne!(digest(&[("a.rs", "one"), ("b.rs", "tw")]), first);
    assert_ne!(digest(&[("a.rs", "one"), ("c.rs", "two")]), first);
    assert_ne!(digest(&[("a.rs", "two"), ("b.rs", "one")]), first);
    assert_ne!(digest(&[("a.rs", "one")]), first);
}

/// A result of one mode is never the result of the other mode.
#[test]
fn the_key_has_the_trees_the_version_and_the_mode() {
    let key = |trees: &str, analyzer: &str, project_code| {
        let (trees, analyzer) = (trees.to_string(), analyzer.to_string());
        FactKey {
            trees,
            analyzer,
            project_code,
        }
        .to_string()
    };
    let first = key("a", "1.0", true);
    assert!(
        first.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-'),
        "a file name: {first}"
    );
    assert_ne!(key("a", "1.0", false), first);
    assert_ne!(key("b", "1.0", true), first);
    assert_ne!(key("a", "1.1", true), first);
}
