//! [R146-1] Two trees of a session differ only in their formatting when the check of the
//! library accepts the empty mapping from the tree of the last step to the other tree. The
//! tests run `semilla status` and `semilla tag` after a commit with one more edit.

mod common;

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// The text of `src/lib.rs` before the step.
const LIB_V0: &str = "pub mod cart;\n\npub use cart::fee;\npub use cart::price;\n\npub fn total(items: &[u32]) -> u32 {\n    let mut s = 0;\n    for x in items {\n        s += x;\n    }\n    s\n}\n";

/// The text of `src/lib.rs` after the step.
const LIB_V1: &str = "pub mod cart;\n\npub use cart::fee;\npub use cart::price;\n\npub fn total(items: &[u32]) -> u32 {\n    let mut s = 0;\n    for x in items {\n        if *x > 2 {\n            s += x;\n        }\n    }\n    s\n}\n";

/// The text of `src/cart.rs` in each tree of a test, before the last edit.
const CART: &str = "// The price of n items.\npub fn price(n: u32) -> u32 {\n    n * 2\n}\n\npub fn fee(n: u32, m: u32) -> u32 {\n    n + m\n}\n";

/// The tree intent file of the edit from `LIB_V0` to `LIB_V1`.
const SKIP: &str = "step \"Skip the small items.\" {\n    in fn total { wrap { s += x; } => { if *x > 2 { … } } }\n}\n";

/// The start of the message of a tree that differs from the tree of the last step.
const FIRST: &str = "The first difference to the tree of the last step: file \"";

/// A repository with one crate `shop`, one commit, and the tree intent file of one step.
struct Session {
    dir: common::TestDir,
}

impl Session {
    /// The base commit, then the step, then a commit with the step and the edit `path` = `text`.
    fn after_commit(path: &str, text: &str) -> Session {
        let session = Session { dir: common::TestDir::new() };
        session.write("Cargo.toml", "[package]\nname = \"shop\"\nversion = \"0.1.0\"\nedition = \"2021\"\n");
        session.write(".gitignore", "/target\n/.semilla/\n");
        session.write("README.md", "The shop.\n");
        session.write("src/lib.rs", LIB_V0);
        session.write("src/cart.rs", CART);
        session.git(&["init", "-q", "-b", "main"]);
        session.commit("base");
        session.write("src/lib.rs", LIB_V1);
        session.write(".semilla/intent/step.intent", SKIP);
        session.run(&["step", "skip small items"], 0);
        session.write(path, text);
        session.commit("skip small items");
        session
    }

    fn repo(&self) -> PathBuf {
        self.dir.path().join("repo")
    }

    fn write(&self, path: &str, text: &str) {
        let full = self.repo().join(path);
        std::fs::create_dir_all(full.parent().unwrap()).unwrap();
        std::fs::write(full, text).unwrap();
    }

    fn git(&self, args: &[&str]) {
        let output = Command::new("git").current_dir(self.repo()).args(args).output().unwrap();
        assert!(output.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&output.stderr));
    }

    fn commit(&self, message: &str) {
        self.git(&["add", "-A"]);
        self.git(&["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-m", message]);
    }

    /// Runs semilla (the build, the MIR, and the build check).
    fn semilla(&self, args: &[&str]) -> Output {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap();
        Command::new(env!("CARGO_BIN_EXE_semilla"))
            .current_dir(self.repo())
            .args(args)
            .env("SEMILLA_MIR_DRIVER", root.join("target/debug/semilla-mir-driver"))
            .env("SEMILLA_CACHE_DIR", self.dir.path().join("cache"))
            .output()
            .unwrap()
    }

    /// Runs semilla and returns its exit code and its stdout and stderr.
    fn output(&self, args: &[&str]) -> (Option<i32>, String) {
        let output = self.semilla(args);
        let text = format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
        (output.status.code(), text)
    }

    /// Runs semilla and returns stdout and stderr. Panics with the output if the exit code is
    /// not `expect`.
    #[track_caller]
    fn run(&self, args: &[&str], expect: i32) -> String {
        let (code, text) = self.output(args);
        assert_eq!(code, Some(expect), "semilla {args:?}\n{text}");
        text
    }

    /// `status` and `tag` accept the commit: its tree differs from the tree of the last step
    /// only in its formatting.
    #[track_caller]
    fn equal(&self) {
        let status = self.run(&["status"], 0);
        assert!(!status.contains("rejects this state"), "{status}");
        let tag = self.run(&["tag"], 0);
        assert!(tag.starts_with("result: accepted · 1 step · "), "{tag}");
    }

    /// `status` and `tag` reject the commit, and each message names the first difference:
    /// `file "PATH" DIFFERS: …` with the text `detail` in it.
    #[track_caller]
    fn differs(&self, path: &str, detail: &str) {
        let line = format!("{FIRST}{path}\" DIFFERS: ");
        let (_, status) = self.output(&["status"]);
        let problem = status
            .lines()
            .find(|text| text.contains("an edit after the last step has no step"))
            .unwrap_or_default();
        assert!(problem.contains(&line) && problem.contains(detail), "{status}");
        let tag = self.run(&["tag"], 2);
        assert!(
            tag.contains("an edit after the last step has no step. ") && tag.contains(&line) && tag.contains(detail),
            "{tag}"
        );
    }
}

#[test]
fn only_indentation_and_line_breaks_are_equal() {
    let cart = "// The price of n items.\npub fn price(n: u32) -> u32 { n * 2 }\n\npub fn fee(\n  n: u32,\n  m: u32\n) -> u32 {\n        n + m\n}\n";
    Session::after_commit("src/cart.rs", cart).equal();
}

#[test]
fn an_added_end_comma_is_equal() {
    Session::after_commit("src/cart.rs", &CART.replace("m: u32)", "m: u32,)")).equal();
}

#[test]
fn a_changed_comment_differs_at_its_line() {
    let session = Session::after_commit("src/cart.rs", &CART.replace("n items", "all items"));
    session.differs("src/cart.rs", "`// The price of all items.` (new line 1)");
    // `verify` names the same difference.
    let (_, verify) = session.output(&["verify"]);
    let line = format!("{FIRST}src/cart.rs\" DIFFERS: ");
    assert!(
        verify.contains("the working files are different too")
            && verify.contains(&line)
            && verify.contains("`// The price of all items.` (new line 1)"),
        "{verify}"
    );
}

#[test]
fn a_new_order_of_use_items_differs() {
    let lib = LIB_V1.replace("pub use cart::fee;\npub use cart::price;", "pub use cart::price;\npub use cart::fee;");
    Session::after_commit("src/lib.rs", &lib).differs("src/lib.rs", "first token that differs");
}

#[test]
fn a_changed_file_that_is_not_source_code_differs() {
    Session::after_commit("README.md", "The shop of the town.\n").differs("README.md", "the file is not source code");
}

#[test]
fn a_changed_token_differs() {
    Session::after_commit("src/cart.rs", &CART.replace("n * 2", "n * 3")).differs("src/cart.rs", "first token that differs");
}
