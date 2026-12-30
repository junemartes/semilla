//! The commands of `semilla` on a repository of JavaScript, TypeScript, and Python: a tree with no
//! `Cargo.toml` has no compiled level, and each output says so. A repository with Rust code too
//! keeps the compiled level for that code, when the program has one (the feature `compiled`).

mod common;

use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const CART: &str = "export function total(items) {\n  let s = 0\n  for (const x of items) {\n    s += x\n  }\n  return s\n}\n";
const CART_NEW: &str =
    "export function total(items) {\n  let s = 0\n  for (const x of items) {\n    if (x > 2) {\n      s += x\n    }\n  }\n  return s\n}\n";
const SHOW: &str = "import { total } from \"./cart\"\n\nexport const show = (items: number[]): string => String(total(items))\n";
const SHOW_NEW: &str = "import { total } from \"./cart\"\n\nexport const show = (items: readonly number[]): string => String(total(items))\n";
const PRICE: &str = "def fee(n):\n    return n + 1\n\n\ndef price(n):\n    return fee(n) * 2\n";
const PRICE_NEW: &str = "def fee(n, rate=1):\n    return n + rate\n\n\ndef price(n):\n    return fee(n) * 2\n";

/// The intent file of the edit of the three files.
const EDIT: &str = "step \"Skip the small items.\" {
    file \"web/cart.js\" {
        wrap { s += x } => { if (x > 2) { … } }
    }
    file \"web/show.ts\" {
        replace { number[] } => { readonly number[] }
    }
    file \"app/price.py\" {
        in fn fee {
            add { rate=1 } after { n }
            replace { 1 } => { rate }
        }
    }
}
";

/// The part of a message that says what a tree with no package does not have.
const NO_PACKAGE: &str = "the tree has no `Cargo.toml` at its root";

/// A repository with one commit.
struct Repo {
    dir: common::TestDir,
}

impl Repo {
    fn new(files: &[(&str, &str)]) -> Repo {
        let repo = Repo { dir: common::TestDir::new() };
        repo.write(&[(".gitignore", "/target\n/.semilla/\n")]);
        repo.write(files);
        repo.git(&["init", "-q", "-b", "main"]);
        repo.commit("base");
        repo
    }

    /// The repository of the three languages, with its edit and its intent file.
    fn edited() -> Repo {
        let repo = Repo::new(&[("web/cart.js", CART), ("web/show.ts", SHOW), ("app/price.py", PRICE)]);
        repo.write(&[("web/cart.js", CART_NEW), ("web/show.ts", SHOW_NEW), ("app/price.py", PRICE_NEW)]);
        repo.intent(EDIT);
        repo
    }

    fn folder(&self) -> PathBuf {
        self.dir.path().join("repo")
    }

    fn write(&self, files: &[(&str, &str)]) {
        for (path, text) in files {
            let full = self.folder().join(path);
            std::fs::create_dir_all(full.parent().unwrap()).unwrap();
            std::fs::write(full, text).unwrap();
        }
    }

    fn intent(&self, text: &str) {
        self.write(&[(".semilla/intent/step.intent", text)]);
    }

    fn git(&self, args: &[&str]) {
        let output = Command::new("git").current_dir(self.folder()).args(args).output().unwrap();
        assert!(output.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&output.stderr));
    }

    fn commit(&self, message: &str) {
        self.git(&["add", "-A"]);
        self.git(&["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-m", message]);
    }

    fn command(&self, args: &[&str]) -> Command {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap();
        let mut command = Command::new(env!("CARGO_BIN_EXE_semilla"));
        command
            .current_dir(self.folder())
            .args(args)
            .env("SEMILLA_MIR_DRIVER", root.join("target/debug/semilla-mir-driver"))
            .env("SEMILLA_CACHE_DIR", self.dir.path().join("cache"));
        command
    }

    /// Runs semilla and returns stdout and stderr. Panics with the output if the exit code is
    /// not `expect`.
    #[track_caller]
    fn run(&self, args: &[&str], expect: i32) -> String {
        let output: Output = self.command(args).output().unwrap();
        let text = format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
        assert_eq!(output.status.code(), Some(expect), "semilla {args:?}\n{text}");
        text
    }

    /// The answer of the review UI to a request for `path`.
    fn ui(&self, path: &str) -> String {
        let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let mut child = self.command(&["ui", "--port", &port.to_string()]).stdout(Stdio::null()).spawn().unwrap();
        let get = || -> Option<String> {
            let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).ok()?;
            write!(stream, "GET {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n").ok()?;
            let mut text = String::new();
            stream.read_to_string(&mut text).ok()?;
            Some(text)
        };
        let answer = (0..600).find_map(|_| {
            std::thread::sleep(std::time::Duration::from_millis(100));
            get()
        });
        child.kill().unwrap();
        child.wait().unwrap();
        answer.expect("the UI answers")
    }
}

#[track_caller]
fn holds(text: &str, parts: &[&str]) {
    for part in parts {
        assert!(text.contains(part), "no {part:?} in:\n{text}");
    }
}

#[test]
fn each_command_reads_a_repository_with_no_rust_code() {
    let repo = Repo::edited();
    let step = repo.run(&["step", "skip small items"], 0);
    holds(
        &step,
        &[
            "accepted: step 0",
            "build check: no compiled code",
            NO_PACKAGE,
            "result: EQUAL: 4 statements, 0 false",
            "not compiled: 3 files (JavaScript, Python, TypeScript): only their syntax trees are compared",
            "web/cart.js:4-6 fn total",
            "def fee(n«, rate=1»):",
        ],
    );
    let status = repo.run(&["status", "--wait"], 0);
    holds(&status, &["result: accepted · 1 step · 4 statements", NO_PACKAGE]);
    repo.commit("skip small items");
    holds(&repo.run(&["tag"], 0), &["result: accepted · 1 step · 4 statements", NO_PACKAGE]);
    let checked = repo.run(&["status", "HEAD", "--verbose"], 0);
    holds(&checked, &["phase 2 (computed on this machine)", "the statements get no judgment"]);
    // No command gives a judgment later, so no output says "yet".
    assert!(
        !checked.contains("no judgment yet") && !step.contains("the judgment of each statement"),
        "{checked}\n{step}"
    );
    let review = repo.run(&["review", "HEAD", "--md", "review.md", "--print"], 0);
    holds(&review, &["wrap { s += x }", "def fee(n«, rate=1»):"]);
    let report = std::fs::read_to_string(repo.folder().join("review.md")).unwrap();
    holds(&report, &["readonly number[]", "web/cart.js"]);
}

#[test]
fn the_review_ui_shows_a_repository_with_no_rust_code() {
    let repo = Repo::edited();
    repo.run(&["step", "skip small items"], 0);
    let changes = repo.ui("/api/changeset");
    holds(
        &changes,
        &[
            "HTTP/1.1 200",
            "web/cart.js",
            "app/price.py",
            NO_PACKAGE,
            "+ web/cart.js:4  fn total → for (const x of items) → if (x > 2)",
        ],
    );
}

/// A command that reads only compiled code names the cause, and it starts no build.
#[test]
fn a_command_on_compiled_code_says_that_there_is_none() {
    let repo = Repo::edited();
    let commands: [&[&str]; 2] = [&["index"], &["expand", "web/cart.js:4"]];
    for command in commands {
        holds(&repo.run(command, 2), &["reads the compiled code of Rust packages", NO_PACKAGE]);
    }
}

#[test]
fn a_wrong_intent_of_each_language_is_not_stored() {
    let wrong = [
        ("x > 2", "x > 3", "file \"web/cart.js\" DIFFERS"),
        ("{ readonly number[] }", "{ Set<number> }", "file \"web/show.ts\" DIFFERS"),
        ("=> { rate }", "=> { n }", "file \"app/price.py\" DIFFERS"),
        ("replace { 1 } => { rate }", "", "file \"app/price.py\" DIFFERS"),
    ];
    let repo = Repo::edited();
    for (from, to, message) in wrong {
        repo.intent(&EDIT.replace(from, to));
        let step = repo.run(&["step", "skip small items"], 1);
        holds(&step, &["rejected: step 0", "NOT EQUAL", message]);
    }
}

#[test]
fn an_edit_of_the_layout_after_the_step_is_equal_and_an_edit_of_the_code_differs() {
    let commit = |path: &str, text: &str| {
        let repo = Repo::edited();
        repo.run(&["step", "skip small items"], 0);
        repo.write(&[(path, text)]);
        repo.commit("skip small items");
        repo
    };
    let layout = commit("web/cart.js", &CART_NEW.replace("s += x\n", "s += x;\n").replace("      ", "\t\t"));
    holds(&layout.run(&["tag"], 0), &["result: accepted"]);
    let python = commit("app/price.py", &PRICE_NEW.replace("    ", "  "));
    holds(&python.run(&["tag"], 0), &["result: accepted"]);
    // The indent of a statement of Python is code: this one leaves its function.
    let code = commit("app/price.py", &PRICE_NEW.replace("    return fee(n) * 2", "    pass\nprint(price)"));
    holds(
        &code.run(&["tag"], 2),
        &["an edit after the last step has no step", "file \"app/price.py\" DIFFERS"],
    );
}

#[cfg(feature = "compiled")]
#[test]
fn the_rust_code_of_a_mixed_repository_keeps_its_compiled_level() {
    let manifest = "[package]\nname = \"shop\"\nversion = \"0.1.0\"\nedition = \"2021\"\n";
    let (rust, script) = ("pub fn fee(n: u32) -> u32 {\n    n + 1\n}\n", "export const fee = (n) => n + 1\n");
    let repo = Repo::new(&[("Cargo.toml", manifest), ("src/lib.rs", rust), ("web/fee.js", script)]);
    repo.write(&[("src/lib.rs", &rust.replace('1', "2")), ("web/fee.js", &script.replace('1', "2"))]);
    // A statement in no `file` entry reads the Rust files, and the answer says so.
    repo.intent("step \"Raise the fee.\" {\n    replace { n + 1 } => { n + 2 }\n}\n");
    holds(&repo.run(&["step", "raise the fee"], 1), &["file \"web/fee.js\" DIFFERS"]);
    repo.intent(
        "step \"Raise the fee.\" {\n    in fn fee { replace { 1 } => { 2 } }\n    file \"web/fee.js\" { replace { n + 1 } => { n + 2 } }\n}\n",
    );
    let step = repo.run(&["step", "raise the fee"], 0);
    holds(
        &step,
        &[
            "build check: passes",
            "not compiled: 1 file (JavaScript): only its syntax trees are compared",
        ],
    );
    let status = repo.run(&["status", "--wait", "--verbose"], 0);
    holds(
        &status,
        &[
            "[1] 1 body: 0 with equal compiled code, 1 with a compiled difference",
            "[2] no code: no pair of the statement is in Rust code",
        ],
    );
}

/// [R160-9] A program that is built with no `compiled` feature has no compiled level: the Rust
/// code of a step gets its build check and no judgment, and the result says so.
// rule+ R160-9
#[cfg(not(feature = "compiled"))]
#[test]
fn a_program_with_no_compiled_level_gives_the_rust_code_no_judgment() {
    let manifest = "[package]\nname = \"shop\"\nversion = \"0.1.0\"\nedition = \"2021\"\n";
    let (rust, script) = ("pub fn fee(n: u32) -> u32 {\n    n + 1\n}\n", "export const fee = (n) => n + 1\n");
    let repo = Repo::new(&[("Cargo.toml", manifest), ("src/lib.rs", rust), ("web/fee.js", script)]);
    repo.write(&[("src/lib.rs", &rust.replace('1', "2")), ("web/fee.js", &script.replace('1', "2"))]);
    repo.intent(
        "step \"Raise the fee.\" {\n    in fn fee { replace { 1 } => { 2 } }\n    file \"web/fee.js\" { replace { n + 1 } => { n + 2 } }\n}\n",
    );
    let step = repo.run(&["step", "raise the fee"], 0);
    holds(
        &step,
        &[
            "build check: passes",
            "not compiled: 1 file (JavaScript): only its syntax trees are compared",
        ],
    );
    let status = repo.run(&["status", "--wait", "--verbose"], 0);
    holds(&status, &["this result has no compiled level"]);
    assert!(!status.contains("with a compiled difference"), "{status}");
}

/// The result of each type check is in the step output, in the stored step, and in the check of the
/// commit. A missing program does not stop the step.
#[test]
fn a_step_with_no_program_for_its_type_check_is_stored_with_a_marked_line() {
    let repo = Repo::edited();
    let mut command = repo.command(&["step", "skip small items"]);
    let output = command.env("SEMILLA_TY", "/no/such/ty").output().unwrap();
    let step = String::from_utf8(output.stdout).unwrap();
    holds(
        &step,
        &[
            "accepted: step 0",
            "type check with tsc: not run\n  ! type check: the tree has no `tsconfig.json`",
            "type check with ty: not run\n  ! type check: ",
            "/no/such/ty",
        ],
    );
    let lines = [
        "! type check with tsc of step 0: not run: the tree has no `tsconfig.json`",
        "! type check with ty of step 0: not run: ",
    ];
    holds(&repo.run(&["status", "--wait"], 0), &lines);
    repo.commit("skip small items");
    holds(&repo.run(&["tag"], 0), &lines);
}

/// The program of TypeScript for the tests: the setting, or the one in the search path. The tests of
/// the CI require it.
fn has_tsc() -> bool {
    let name = std::env::var("SEMILLA_TSC").unwrap_or_else(|_| "tsc".to_string());
    let found = Command::new(name).arg("--version").output().is_ok_and(|output| output.status.success());
    let required = std::env::var("SEMILLA_LANGUAGE_SERVER_TESTS").is_ok_and(|value| value == "required");
    assert!(found || !required, "the tests require tsc");
    found
}

#[test]
fn a_step_that_makes_a_type_error_is_not_stored() {
    if !has_tsc() {
        return;
    }
    let size = "export const size = (n: number): number => n + 1\n";
    let repo = Repo::new(&[("tsconfig.json", "{}\n"), ("web/size.ts", size)]);
    let step = |new: &str, code| {
        repo.write(&[("web/size.ts", &size.replace("n + 1", new))]);
        repo.intent(&format!(
            "step \"Change the size.\" {{\n    file \"web/size.ts\" {{ replace {{ n + 1 }} => {{ {new} }} }}\n}}\n"
        ));
        repo.run(&["step", "change the size"], code)
    };
    holds(
        &step("String(n)", 1),
        &[
            "rejected: step 0",
            "  ✗ type check with tsc ",
            "the step makes 1 error\n\n    web/size.ts:1:44: TS2322: Type 'string' is not assignable to type 'number'.\n",
            "not stored: the type check fails: the step makes an error",
        ],
    );
    holds(&step("n + 2", 0), &["accepted: step 0", "\ntype check with tsc ", ": passes ("]);
    let status = repo.run(&["status", "--wait"], 0);
    holds(&status, &["\ntype check with tsc ", " of step 0: passes\n"]);
}

#[test]
fn the_syntax_command_reads_the_language_from_the_path() {
    let repo = Repo::new(&[("web/cart.js", CART)]);
    let syntax = |path: &str, text: &str| {
        let mut child = (repo
            .command(&["intent", "syntax", "--file", path])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped()))
        .spawn()
        .unwrap();
        child.stdin.take().unwrap().write_all(text.as_bytes()).unwrap();
        String::from_utf8(child.wait_with_output().unwrap().stdout).unwrap()
    };
    let script = syntax("web/cart.js", CART);
    let python = syntax("app/price.py", PRICE);
    // The tree of a file in the wrong language has an error, and the tree of the right one has none.
    assert!(!script.contains("ERROR") && !python.contains("ERROR"), "{script}\n{python}");
    assert!(syntax("web/cart.js", PRICE).contains("ERROR"));
    // The marks of the layout are no text of the file.
    let marks = ['\u{10FFFE}', '\u{EFFFE}', '\u{EFFFF}'];
    assert!(![script, python].iter().any(|tree| tree.contains(marks)));
}
