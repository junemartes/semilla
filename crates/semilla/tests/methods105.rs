//! Design 105: the method form of the intent file in the commands.
//!
//! - [R105.4-1] A method file and the attribute file of the same meaning give the same entries,
//!   the same states, and the same counts.
//! - [R105.7-1] `semilla remaining --intent FILE` on a stored step gives the result of
//!   `semilla step --intent FILE` for each statement (one check, one result), also for a false
//!   statement.
//! - [R110.4-1] In a step of `--fast` (no compiled code), a pair of code holds by the syntax:
//!   its lines are a form that holds, and only its judgment waits for the compiled code.
//! - [R106.30-1] `semilla step --early-map` prints the map of pass A on the error output before
//!   the compiled check, and the final text of the step does not change.

mod common;

use std::path::{Path, PathBuf};
use std::process::Command;

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap()
}

fn run(repo: &Path, args: &[&str]) -> (i32, String) {
    run_with(repo, args, &[])
}

/// [`run`] with more variables of the environment.
fn run_with(repo: &Path, args: &[&str], vars: &[(&str, &str)]) -> (i32, String) {
    let (code, out, err) = run_split(repo, args, vars);
    (code, format!("{out}{err}"))
}

/// [`run_with`] with the output and the error output apart.
fn run_split(repo: &Path, args: &[&str], vars: &[(&str, &str)]) -> (i32, String, String) {
    let root = workspace_root();
    let output = Command::new(env!("CARGO_BIN_EXE_semilla"))
        .current_dir(repo)
        .args(args)
        .envs(vars.iter().copied())
        .env("SEMILLA_MIR_DRIVER", root.join("target/debug/semilla-mir-driver"))
        .env("SEMILLA_CACHE_DIR", repo.parent().unwrap().join("cache"))
        .output()
        .unwrap();
    (
        output.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

fn git(repo: &Path, args: &[&str]) {
    let output = Command::new("git").current_dir(repo).args(args).output().unwrap();
    assert!(output.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&output.stderr));
}

fn write(repo: &Path, path: &str, text: &str) {
    let full = repo.join(path);
    std::fs::create_dir_all(full.parent().unwrap()).unwrap();
    std::fs::write(full, text).unwrap();
}

const OLD: &str = "pub fn pick(o: Option<u32>) -> u32 {\n    match o {\n        Some(v) => v,\n        None => 0,\n    }\n}\n\npub fn double(x: u32) -> u32 {\n    x.wrapping_mul(2)\n}\n\npub fn clamp(x: u32) -> u32 {\n    x.min(100)\n}\n\npub fn total(x: u32) -> u32 {\n    double(x)\n}\n\npub fn sum(x: u32) -> u32 {\n    x.wrapping_add(3)\n}\n";
const NEW: &str = "pub fn pick(o: Option<u32>) -> u32 {\n    o.unwrap_or(0)\n}\n\npub fn double(x: u32) -> u32 {\n    x.wrapping_mul(2)\n}\n\npub fn clamp(x: u32) -> u32 {\n    x.min(100)\n}\n\npub fn total(x: u32) -> u32 {\n    double(clamp(x))\n}\n\npub fn summe(x: u32) -> u32 {\n    x.wrapping_add(3)\n}\n";

const METHODS: &str = "/// Clamp first.\nfn clamp_first(s: &mut Step) {\n    s.rewritten_in(\n        after::shop::total,\n        |x: u32| before::shop::double(x),\n        |x: u32| after::shop::double(after::shop::clamp(x)),\n        \"A large input gives 200.\",\n    );\n    s.changed(after::shop::pick, \"Pick with unwrap_or.\");\n    s.became(before::shop::sum, after::shop::summe, \"A new name.\");\n}\n";
const ATTRIBUTES: &str = "use semilla_intent::prelude::*;\n\n#[rewrite(after::shop::total)]\nfn clamp_first() {\n    (|x: u32| before::shop::double(x), |x: u32| after::shop::double(after::shop::clamp(x)))\n}\n\n#[change(after::shop::pick, reason = \"Pick with unwrap_or.\")]\nfn pick() {}\n\n#[rename(before::shop::sum, after::shop::summe)]\nfn renamed() {}\n";

fn repo(dir: &Path) -> PathBuf {
    repo_with(dir, [OLD, NEW])
}

/// A repository whose commit has the text `texts[0]` of `src/lib.rs`, and whose work tree has
/// the text `texts[1]`.
fn repo_with(dir: &Path, texts: [&str; 2]) -> PathBuf {
    let repo = dir.join("repo");
    write(
        &repo,
        "Cargo.toml",
        "[package]\nname = \"shop\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[workspace]\n",
    );
    write(&repo, ".gitignore", "/target\n/.semilla/\n");
    write(&repo, "src/lib.rs", texts[0]);
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["add", "-A"]);
    git(&repo, &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-m", "base"]);
    write(&repo, "src/lib.rs", texts[1]);
    repo
}

/// The lines of the entries and their states, with the names of the statements and the places in
/// the intent file masked (the two files have other function names and other lines).
fn entries(text: &str) -> Vec<String> {
    let mask = |line: &str| {
        let mut out = String::new();
        let words = line.split('`').enumerate();
        for (at, part) in words {
            if at % 2 == 1 && part.starts_with("fn ") {
                out.push_str("`fn NAME`");
            } else if at % 2 == 1 {
                out.push('`');
                out.push_str(part);
                out.push('`');
            } else {
                out.push_str(part);
            }
        }
        out
    };
    text.lines()
        .filter(|line| {
            line.trim_start().starts_with("◆ ")
                || line.trim_start().starts_with("stated by ")
                || line.trim_start().starts_with("derived by ")
                || line.trim_start().starts_with("changed lines: ")
                || line.trim_start().starts_with("remaining: ")
        })
        .map(mask)
        .collect()
}

// rule+ R105.4-1
// rule- R105.4-1
// rule+ R105.6-4
#[test]
fn a_method_file_and_the_attribute_file_of_the_same_meaning_give_the_same_entries() {
    let dir = common::TestDir::new();
    let repo = repo(dir.path());
    write(&repo, ".semilla/intent/methods.rs", METHODS);
    write(&repo, ".semilla/intent/attributes.rs", ATTRIBUTES);
    let (code, first) = run(&repo, &["step", "clamp", "--intent", ".semilla/intent/methods.rs"]);
    assert_eq!(code, 0, "{first}");
    let (code, _) = run(&repo, &["undo"]);
    assert_eq!(code, 0);
    let (code, second) = run(&repo, &["step", "clamp", "--intent", ".semilla/intent/attributes.rs"]);
    assert_eq!(code, 0, "{second}");
    // The names of the generated statements and the file names are the only other texts.
    let first = first
        .replace("clamp_first__rewritten_in_1", "clamp_first")
        .replace("clamp_first__changed_2", "pick")
        .replace("clamp_first__became_3", "renamed")
        .replace("methods.rs", "attributes.rs");
    let (a, b) = (entries(&first), entries(&second));
    assert!(a.len() > 5, "{first}");
    let differ: Vec<String> = a
        .iter()
        .zip(&b)
        .filter(|(x, y)| x != y)
        .map(|(x, y)| format!("methods:    {x}\nattributes: {y}"))
        .collect();
    assert!(differ.is_empty() && a.len() == b.len(), "{}\n--- attributes\n{second}", differ.join("\n"));
    // [R105.6-4] The two files get the same block: the same result and the same judgment for
    // each statement (the head names the statement as each file writes it).
    let results = |text: &str| {
        proves(text)
            .iter()
            .filter_map(|line| {
                line.split_once(": ")
                    .map(|(_, rest)| rest.split("; only").next().unwrap_or("").to_string())
                    .filter(|_| line.contains(" at .semilla/"))
            })
            .collect::<Vec<_>>()
    };
    let judgments = |text: &str| proves(text).into_iter().filter(|line| line.starts_with("judgment:")).collect::<Vec<_>>();
    assert_eq!(results(&first), results(&second), "--- methods\n{first}\n--- attributes\n{second}");
    assert_eq!(judgments(&first), judgments(&second));
    // [R130-1] The sentence on `pick` is a note: it has no judgment.
    assert!(judgments(&first).len() == 2, "{first}");
    // Negative: a method file with another meaning (a sentence on `total` in place of the pair of
    // code) gives other entries.
    let (code, _) = run(&repo, &["undo"]);
    assert_eq!(code, 0);
    write(
        &repo,
        ".semilla/intent/other.rs",
        "/// Other.\nfn other(s: &mut Step) {\n    s.changed(after::shop::total, \"A sentence.\");\n    s.changed(after::shop::pick, \"Pick.\");\n    s.became(before::shop::sum, after::shop::summe, \"A new name.\");\n}\n",
    );
    let (_, third) = run(&repo, &["step", "clamp", "--intent", ".semilla/intent/other.rs"]);
    assert_ne!(entries(&third), b, "{third}");
}

/// The statement lines of the block "what it proves" (each line but the counts at the end).
fn proves(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut inside = false;
    for line in text.lines() {
        let line = line.trim();
        if line == "what each statement proves:" {
            inside = true;
            continue;
        }
        if inside && line.starts_with("no proposal: ") {
            break;
        }
        if inside {
            out.push(line.to_string());
        }
    }
    out
}

// rule+ R105.7-1
// rule- R105.7-1
// rule- R105.6-2
#[test]
fn the_check_on_a_stored_step_gives_the_result_of_the_step_for_each_statement() {
    let dir = common::TestDir::new();
    let repo = repo(dir.path());
    write(&repo, ".semilla/intent/step.rs", METHODS);
    let (code, step) = run(&repo, &["step", "clamp", "--intent", ".semilla/intent/step.rs"]);
    assert_eq!(code, 0, "{step}");
    let (code, _) = run(&repo, &["undo"]);
    assert_eq!(code, 0);
    let (code, plain) = run(&repo, &["step", "clamp"]);
    assert_eq!(code, 0, "{plain}");
    let (code, remaining) = run(&repo, &["remaining", "--intent", ".semilla/intent/step.rs"]);
    assert_eq!(code, 0, "{remaining}");
    let (a, b) = (proves(&step), proves(&remaining));
    assert!(a.len() >= 6 && a.iter().any(|line| line.starts_with("judgment: ")), "{step}");
    assert_eq!(a, b, "--- step\n{step}\n--- remaining\n{remaining}");
    assert!(remaining.contains("changed line(s) before the file, 0 after it"), "{remaining}");
    // Negative: a false statement is false in the two commands, with its cause; it never goes
    // away with no message (T2 of trial 2).
    let wrong = METHODS.replace("|x: u32| before::shop::double(x),", "|x: u32| before::shop::clamp(x),");
    write(&repo, ".semilla/intent/wrong.rs", &wrong);
    let (code, remaining) = run(&repo, &["remaining", "--intent", ".semilla/intent/wrong.rs"]);
    // [R107.6-1] A false statement gives the exit code 1 (design 107).
    assert_eq!(code, 1, "{remaining}");
    let (code, _) = run(&repo, &["undo"]);
    assert_eq!(code, 0);
    let (code, step) = run(&repo, &["step", "clamp", "--intent", ".semilla/intent/wrong.rs"]);
    assert_eq!(code, 1, "{step}");
    let (a, b) = (proves(&step), proves(&remaining));
    assert!(
        a.iter()
            .any(|line| line.starts_with("s.rewritten_in at .semilla/intent/wrong.rs:3 (group `clamp_first`, a1): false;")),
        "{step}"
    );
    assert_eq!(a, b, "--- step\n{step}\n--- remaining\n{remaining}");
}

#[test]
fn a_pair_of_code_waits_for_the_front_end_in_a_fast_step() {
    // [R112.2-1] With `--fast`, no background check, and no record in the store, the scope of
    // the pair of code needs the record of the compiler: the statement waits for the front end,
    // and the cause says so. [R112.2-5] A statement that waits has no result yet: the step is
    // accepted, and the line of the statement has the result "waits for the front end".
    for (file, text) in [("methods.rs", METHODS), ("attributes.rs", ATTRIBUTES)] {
        let dir = common::TestDir::new();
        let repo = repo(dir.path());
        let path = format!(".semilla/intent/{file}");
        write(&repo, &path, text);
        let (code, out) = run_with(&repo, &["step", "clamp", "--fast", "--intent", &path], &[("SEMILLA_NO_WORKER", "1")]);
        assert_eq!(code, 0, "{out}");
        assert!(out.starts_with("accepted (phase 1;"), "{out}");
        assert!(
            out.contains("waits for the front end: the name needs the record of the compiler"),
            "{out}"
        );
        assert!(out.contains("a1): waits for the front end;"), "{out}");
        assert!(!out.contains(", pending: "), "{out}");
    }
    // Negative: closures that the syntax fits to no node are false, and the cause says why.
    let dir = common::TestDir::new();
    let repo = repo(dir.path());
    let other = "use semilla_intent::prelude::*;\n\n#[rewrite]\nfn other() {\n    (|x: u32| x + 7, |x: u32| x + 8)\n}\n";
    write(&repo, ".semilla/intent/step.rs", other);
    let (code, out) = run_with(
        &repo,
        &["step", "clamp", "--fast", "--intent", ".semilla/intent/step.rs"],
        &[("SEMILLA_NO_WORKER", "1")],
    );
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("false: no site by the syntax (R110.1-1)"), "{out}");
}

#[test]
fn a_fast_step_reads_the_front_end_records_of_the_store() {
    // [R112.2-6] A full step builds the two versions; after `semilla undo`, the fast step of the
    // same trees reads the front end records and the name records of the store with no build:
    // the pair of code fits by the names of the compiler, and the statement holds.
    let dir = common::TestDir::new();
    let repo = repo(dir.path());
    write(&repo, ".semilla/intent/step.rs", ATTRIBUTES);
    let (code, out) = run_with(&repo, &["step", "clamp", "--intent", ".semilla/intent/step.rs"], &[]);
    assert_eq!(code, 0, "{out}");
    let (code, out) = run_with(&repo, &["undo"], &[]);
    assert_eq!(code, 0, "{out}");
    let (code, out) = run_with(
        &repo,
        &["step", "clamp", "--fast", "--intent", ".semilla/intent/step.rs"],
        &[("SEMILLA_NO_WORKER", "1")],
    );
    assert_eq!(code, 0, "{out}");
    assert!(!out.contains("waits for the front end"), "{out}");
    assert!(out.contains("fn clamp_first at .semilla/intent/step.rs:3 (a1): the form holds"), "{out}");
}

#[test]
fn the_map_of_pass_a_comes_first_on_the_error_output_and_the_final_text_does_not_change() {
    // [R106.30-1] With `--early-map`, the error output has the map of pass A (not final) before
    // the end of the step; the output of the step is the output with no option.
    let texts: Vec<(i32, String, String)> = [&["--early-map"][..], &[][..]]
        .iter()
        .map(|more| {
            let dir = common::TestDir::new();
            let repo = repo(dir.path());
            write(&repo, ".semilla/intent/step.rs", ATTRIBUTES);
            let mut args = vec!["step", "clamp", "--intent", ".semilla/intent/step.rs"];
            args.extend_from_slice(more);
            let (code, out, err) = run_split(&repo, &args, &[]);
            // The lines with a commit or a tree of the repository differ in each repository.
            let out: Vec<&str> = out
                .lines()
                .filter(|line| !line.contains("base `") && !line.contains("hunks: `"))
                .collect();
            (code, out.join("\n"), err)
        })
        .collect();
    let (early, plain) = (&texts[0], &texts[1]);
    assert_eq!(early.0, 0, "{}", early.1);
    assert!(
        early.2.starts_with("pass A: the map; the compiled check runs (this text is not final"),
        "{}",
        early.2
    );
    // [R112.2-1] Before the build, the scope of the statement waits for the front end.
    assert!(early.2.contains("waits for the front end"), "{}", early.2);
    assert!(early.2.contains("pass A: end of the map"), "{}", early.2);
    // Negative: with no option and no terminal, the error output has no map, and the two
    // outputs are one text.
    assert!(!plain.2.contains("pass A:"), "{}", plain.2);
    assert_eq!(early.1, plain.1);
}

#[test]
fn the_kind_of_a_changed_const_waits_for_the_name_record_in_a_fast_step() {
    // [R120.7-3] With `--fast` and no record in the store, the new version has no type by the
    // compiler: the kind of the changed `const` waits for the front end, and it is no guess.
    let dir = common::TestDir::new();
    let old = "pub const LIMIT: u32 = 1;\n\npub fn get() -> u32 {\n    LIMIT\n}\n";
    let new = "pub const LIMIT: u32 = 2;\n\npub fn get() -> u32 {\n    LIMIT\n}\n";
    let repo = repo_with(dir.path(), [old, new]);
    let (code, out) = run_with(&repo, &["step", "limit", "--fast"], &[("SEMILLA_NO_WORKER", "1")]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("waits for the front end (Semilla; R120.7-3"), "{out}");
    assert!(
        out.contains("it needs the name record of the compiler for the old version and the new version"),
        "{out}"
    );
    // [R123-9] The kind of a changed function signature needs the types by the compiler too.
    let dir = common::TestDir::new();
    let typed = "pub const LIMIT: u32 = 1;\n\npub fn get() -> u64 {\n    u64::from(LIMIT)\n}\n";
    let repo = repo_with(dir.path(), [old, typed]);
    let (code, out) = run_with(&repo, &["step", "limit", "--fast"], &[("SEMILLA_NO_WORKER", "1")]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("waits for the front end (Semilla; R120.7-3"), "{out}");
    // Negative: the kind of a changed body needs no record.
    let dir = common::TestDir::new();
    let body = "pub const LIMIT: u32 = 1;\n\npub fn get() -> u32 {\n    LIMIT + 1\n}\n";
    let repo = repo_with(dir.path(), [old, body]);
    let (code, out) = run_with(&repo, &["step", "limit", "--fast"], &[("SEMILLA_NO_WORKER", "1")]);
    assert_eq!(code, 0, "{out}");
    assert!(!out.contains("R120.7-3"), "{out}");
}

#[test]
fn an_added_item_named_by_a_string_is_in_the_new_tree_only() {
    // [R132-5] `s.added("PATH")` holds for an item of the new tree only; an item of the two trees
    // is false, and the cause names the old tree.
    let old = "pub fn double(x: u32) -> u32 {\n    x * 2\n}\n";
    let new = "pub fn double(x: u32) -> u32 {\n    x + x\n}\n\npub fn triple(x: u32) -> u32 {\n    x * 3\n}\n";
    let step = ["step", "added", "--intent", ".semilla/intent/step.rs"];
    let intent = |place: &str| format!("/// The item.\nfn item(s: &mut Step) {{\n    s.added(\"{place}\", \"A new item.\");\n}}\n");
    let dir = common::TestDir::new();
    let repo = repo_with(dir.path(), [old, new]);
    write(&repo, ".semilla/intent/step.rs", &intent("shop::triple"));
    let (code, out) = run_with(&repo, &step, &[]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("a1): the form holds;"), "{out}");
    let dir = common::TestDir::new();
    let repo = repo_with(dir.path(), [old, new]);
    write(&repo, ".semilla/intent/step.rs", &intent("shop::double"));
    let (code, out) = run_with(&repo, &step, &[]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("`shop::double` is in the old tree too"), "{out}");
}

#[test]
fn a_doc_test_form_waits_with_no_record_and_holds_with_the_record() {
    // [R132-11] A tree whose doc run fails has no doc test record of rustdoc: the doc test form
    // waits for the record with the cause, the step is accepted, and the form is not false.
    // `cfg(doc)` and `cfg(doctest)` hold only in rustdoc, so the check build passes.
    let old = "/// Doubles.\npub fn double(x: u32) -> u32 {\n    x.wrapping_mul(2)\n}\n";
    let new = "/// Doubles.\n///\n/// ```\n/// assert_eq!(shop::double(2), 4);\n/// ```\npub fn double(x: u32) -> u32 {\n    x.wrapping_mul(2)\n}\n";
    let gap = "#[cfg(any(doc, doctest))]\ncompile_error!(\"no doc run\");\n\n";
    let intent = "/// The doc test.\nfn docs(s: &mut Step) {\n    s.doc_test_added(after::shop::double, \"A doc test shows the double.\");\n}\n";
    let step = ["step", "docs", "--intent", ".semilla/intent/step.rs"];
    let dir = common::TestDir::new();
    let repo = repo_with(dir.path(), [&format!("{gap}{old}"), &format!("{gap}{new}")]);
    write(&repo, ".semilla/intent/step.rs", intent);
    let (code, out) = run_with(&repo, &step, &[]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("a1): waits for the doc test record of rustdoc;"), "{out}");
    assert!(out.contains("rustdoc has no doc test record for the tree"), "{out}");
    assert!(!out.contains("a1): false"), "{out}");
    // The control: the record of the step decides, and the form holds.
    let dir = common::TestDir::new();
    let repo = repo_with(dir.path(), [old, new]);
    write(&repo, ".semilla/intent/step.rs", intent);
    let (code, out) = run_with(&repo, &step, &[]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("a1): the form holds;"), "{out}");
    // Negative: the wrong kind is false with the record, and the step is rejected.
    let dir = common::TestDir::new();
    let repo = repo_with(dir.path(), [old, new]);
    write(&repo, ".semilla/intent/step.rs", &intent.replace("doc_test_added", "doc_test_changed"));
    let (code, out) = run_with(&repo, &step, &[]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("are added, not changed"), "{out}");
}

#[test]
fn the_doc_tests_of_a_fast_step_wait_for_the_record_or_come_from_the_store() {
    // [R123-12] With `--fast` and no record in the store, the doc tests of a doc edit wait for the
    // doc test record of rustdoc: no guess. After a full step and `semilla undo`, the fast step
    // of the same trees reads the record of the store.
    let old = "/// Doubles.\npub fn double(x: u32) -> u32 {\n    x.wrapping_mul(2)\n}\n";
    let new = "/// Doubles.\n///\n/// ```\n/// assert_eq!(shop::double(2), 4);\n/// ```\npub fn double(x: u32) -> u32 {\n    x.wrapping_mul(2)\n}\n";
    let fast = ["step", "docs", "--fast"];
    let dir = common::TestDir::new();
    let repo = repo_with(dir.path(), [old, new]);
    let (code, out) = run_with(&repo, &fast, &[("SEMILLA_NO_WORKER", "1")]);
    assert_eq!(code, 0, "{out}");
    assert!(
        out.contains("doc comment of `shop::double` changed; the doc tests wait for the doc test record of rustdoc"),
        "{out}"
    );
    assert!(!out.contains("doc test of `shop::double` added"), "{out}");
    let dir = common::TestDir::new();
    let repo = repo_with(dir.path(), [old, new]);
    let (code, out) = run_with(&repo, &["step", "docs"], &[]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("doc test of `shop::double` added [docs · no compare]"), "{out}");
    let (code, out) = run_with(&repo, &["undo"], &[]);
    assert_eq!(code, 0, "{out}");
    let (code, out) = run_with(&repo, &fast, &[("SEMILLA_NO_WORKER", "1")]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("doc test of `shop::double` added [docs · no compare]"), "{out}");
    assert!(!out.contains("wait for the doc test record"), "{out}");
}
