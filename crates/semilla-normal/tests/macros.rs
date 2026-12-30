//! [R117.1-1] The macro record of the driver (design 117): the expanded code of each macro call,
//! with the origin and the chain of each node, and the identity of each macro definition.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use ra_ap_syntax::ast::HasModuleItem;
use ra_ap_syntax::{Edition, SourceFile, SyntaxKind, SyntaxNode, ast};
use semilla_normal::run_cargo_check;

/// The source of the crate: a call that passes its argument through, a `macro_rules!` macro
/// with two arms and three calls, a macro whose expansion calls a second macro, a built-in
/// derive, a macro that makes an item, `println!`, a derive of a proc macro of the workspace
/// that makes its tokens from text, and a macro whose whole output is `line!()`.
const LIB: &str = r#"pub fn f(x: u32) -> u32 {
    x + 1
}

pub fn pass_through(x: u32) {
    assert_eq!(f(x) * 2, 4);
}

macro_rules! pick {
    ($a:expr) => {
        $a + 10
    };
    ($a:expr, $b:expr) => {
        $a * $b
    };
}

pub fn arms() -> u32 {
    pick!(1) + pick!(2) + pick!(3, 4)
}

macro_rules! inner {
    ($v:expr) => {
        $v - 1
    };
}

macro_rules! outer {
    ($v:expr) => {
        inner!($v * 3)
    };
}

pub fn nested() -> u32 {
    outer!(5)
}

#[derive(Clone)]
pub struct Point {
    pub x: i32,
}

macro_rules! make_fn {
    ($name:ident) => {
        pub fn $name() -> &'static str {
            stringify!($name)
        }
    };
}

make_fn!(made);

pub fn say() {
    println!("{}", 1);
}

#[derive(pm::Named)]
pub struct Tagged;

macro_rules! here {
    () => {
        line!()
    };
}

pub fn here_line() -> u32 {
    here!()
}

macro_rules! call_f {
    ($a:expr) => {
        crate::f($a)
    };
}

pub fn via() -> u32 {
    call_f!(3)
}

pub struct Holder;

impl Holder {
    pub fn total(&self) -> u32 {
        macro_rules! local_sum {
            ($a:expr) => {
                $a + 2
            };
        }
        local_sum!(5)
    }
}
"#;

/// The proc macro crate: a derive that makes an impl from text.
const PM: &str = r#"use proc_macro::{TokenStream, TokenTree};

#[proc_macro_derive(Named)]
pub fn named(item: TokenStream) -> TokenStream {
    let name = item
        .into_iter()
        .filter_map(|tree| match tree {
            TokenTree::Ident(word) => Some(word.to_string()),
            _ => None,
        })
        .skip_while(|word| word != "struct")
        .nth(1)
        .unwrap();
    format!("impl {name} {{ pub fn name() -> &'static str {{ \"{name}\" }} }}").parse().unwrap()
}
"#;

const WORKSPACE: &str = "[workspace]\nmembers = [\"probe\", \"pm\"]\nresolver = \"2\"\n";
const PROBE_MANIFEST: &str = "[package]\nname = \"probe\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\npm = { path = \"../pm\" }\n";
const PM_MANIFEST: &str = "[package]\nname = \"pm\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[lib]\nproc-macro = true\n";

/// The macro record of the library of `probe`: the index and the code lines by their mark.
struct Record {
    index: serde_json::Value,
    /// The marked text of each region inside no other region, by its mark.
    texts: HashMap<u64, String>,
    /// The row of each node, by its mark.
    rows: HashMap<u64, serde_json::Value>,
}

/// A run of the driver on one tree, with its scratch folder.
struct Probe {
    scratch: PathBuf,
}

impl Probe {
    fn write(path: &Path, text: &str) {
        std::fs::create_dir_all(path.parent().expect("a file has a folder")).expect("the folder is made");
        std::fs::write(path, text).expect("the file is written");
    }

    /// Makes sure that the build of the workspace has a driver.
    fn ensure_driver() {
        if semilla_normal::cargo::find_driver().is_ok() {
            return;
        }
        let status = Command::new("cargo")
            .args(["build", "-p", "semilla-mir"])
            .current_dir(semilla_host::toolchain::semilla_workspace())
            .status()
            .expect("cargo runs");
        assert!(status.success(), "cannot build the driver");
    }

    /// The macro record of the library of `probe` after a check of the tree with `source`.
    fn record(&self, name: &str, source: &str) -> Record {
        let root = self.scratch.join(name);
        let _ = std::fs::remove_dir_all(&root);
        Self::write(&root.join("ws/Cargo.toml"), WORKSPACE);
        Self::write(&root.join("ws/probe/Cargo.toml"), PROBE_MANIFEST);
        Self::write(&root.join("ws/probe/src/lib.rs"), source);
        Self::write(&root.join("ws/pm/Cargo.toml"), PM_MANIFEST);
        Self::write(&root.join("ws/pm/src/lib.rs"), PM);
        let out = root.join("records");
        run_cargo_check(&root.join("ws"), "n0", &out, &root.join("target")).unwrap_or_else(|error| panic!("{error:#}"));
        let unit = std::fs::read_dir(&out)
            .expect("the records folder exists")
            .filter_map(Result::ok)
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .find(|file| file.starts_with("probe.lib.") && Path::new(file).extension().is_some_and(|extension| extension == "jsonl"))
            .expect("a record file of the library");
        let index_text = std::fs::read_to_string(out.join(semilla_normal::macros_file(&unit))).expect("the index of the macro record");
        let code_text = std::fs::read_to_string(out.join(semilla_normal::macros_file(&unit).replace(".json", ".nodes"))).expect("the code file");
        let lines: Vec<serde_json::Value> = code_text.lines().map(|line| serde_json::from_str(line).expect("a JSON line")).collect();
        let texts = lines
            .iter()
            .map(|line| (line["m"].as_u64().unwrap(), line["t"].as_str().unwrap().to_string()))
            .collect();
        let rows = lines
            .iter()
            .flat_map(|line| {
                let first = line["m"].as_u64().unwrap();
                line["n"].as_array().unwrap().iter().zip(first..).map(|(row, mark)| (mark, row.clone()))
            })
            .collect();
        Record {
            index: serde_json::from_str(&index_text).expect("the index is JSON"),
            texts,
            rows,
        }
    }
}

/// The syntax tree of a text of the kind `kind`, after a check that it parses with no error.
fn parse(kind: &str, text: &str) -> SyntaxNode {
    let (node, errors) = match kind {
        "e" | "b" => {
            let parse = ast::Expr::parse(text, Edition::Edition2021);
            (parse.syntax_node(), parse.errors())
        }
        "i" => {
            let parse = SourceFile::parse(text, Edition::Edition2021);
            assert_eq!(parse.tree().items().count(), 1, "one item: {text}");
            (parse.syntax_node(), parse.errors())
        }
        "p" => {
            let parse = ast::Expr::parse(&format!("match x {{ {text} => () }}"), Edition::Edition2021);
            (parse.syntax_node(), parse.errors())
        }
        "s" => {
            let parse = SourceFile::parse(&format!("impl X {{ {text} }}"), Edition::Edition2021);
            (parse.syntax_node(), parse.errors())
        }
        other => panic!("no region starts with a node of the kind {other}"),
    };
    assert!(errors.is_empty(), "the text of kind {kind} has errors {errors:?}: {text}");
    node
}

impl Record {
    fn list(&self, key: &str) -> &Vec<serde_json::Value> {
        self.index[key].as_array().expect("a list")
    }

    fn file(&self, place: &serde_json::Value) -> &str {
        self.list("f")[usize::try_from(place[0].as_u64().unwrap()).unwrap()].as_str().unwrap()
    }

    /// The marked text of a region: the code line of a region inside no other region, else the
    /// part of the text of its outer region between its two marks (the comment tokens of the
    /// parser).
    fn marked(&self, region: &serde_json::Value) -> String {
        let mark = region["m"].as_u64().unwrap();
        let Some(outer) = region["o"].as_u64() else {
            return self.texts[&mark].clone();
        };
        let outer = self
            .list("r")
            .iter()
            .find(|found| found["m"].as_u64() == Some(outer))
            .expect("the outer region");
        let tree = parse(outer["k"].as_str().unwrap(), &self.marked(outer));
        let comment = |text: String| {
            tree.descendants_with_tokens()
                .filter_map(ra_ap_syntax::NodeOrToken::into_token)
                .find(|token| token.kind() == SyntaxKind::COMMENT && token.text() == text)
                .unwrap_or_else(|| panic!("no mark {text}"))
                .text_range()
        };
        let (start, end) = (comment(format!("/*<{mark}*/")).end(), comment(format!("/*{mark}>*/")).start());
        let whole = tree.text().to_string();
        let offset = usize::from(tree.text_range().start());
        whole[usize::from(start) - offset..usize::from(end) - offset].trim().to_string()
    }

    /// The text of a region with no mark: each token of its tree but the mark comments.
    fn plain(&self, region: &serde_json::Value) -> String {
        parse(region["k"].as_str().unwrap(), &self.marked(region))
            .descendants_with_tokens()
            .filter_map(ra_ap_syntax::NodeOrToken::into_token)
            .filter(|token| !(token.kind() == SyntaxKind::COMMENT && token.text().ends_with("*/") && token.text().len() > 4))
            .filter(|token| token.kind() != SyntaxKind::WHITESPACE)
            .map(|token| token.text().to_string())
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// The regions of the expansions of the macro `name`.
    fn regions(&self, name: &str) -> Vec<&serde_json::Value> {
        self.list("r")
            .iter()
            .filter(|region| self.expansion(region["x"].as_u64()).is_some_and(|expansion| expansion["n"] == name))
            .collect()
    }

    fn expansion(&self, index: Option<u64>) -> Option<&serde_json::Value> {
        index.map(|index| &self.list("x")[usize::try_from(index).unwrap()])
    }

    /// The chain of an expansion from the outside to the inside: `kind:name` of each step.
    fn chain(&self, index: Option<u64>) -> Vec<String> {
        let mut chain: Vec<String> = std::iter::successors(self.expansion(index), |expansion| self.expansion(expansion["p"].as_u64()))
            .map(|expansion| format!("{}:{}", expansion["k"].as_str().unwrap(), expansion["n"].as_str().unwrap()))
            .collect();
        chain.reverse();
        chain
    }

    /// The rows of the marks in a region: its first node and each mark in its text.
    fn nodes(&self, region: &serde_json::Value) -> Vec<&serde_json::Value> {
        let text = self.marked(region);
        let tree = parse(region["k"].as_str().unwrap(), &text);
        let first = region["m"].as_u64().unwrap();
        let inner = tree
            .descendants_with_tokens()
            .filter_map(ra_ap_syntax::NodeOrToken::into_token)
            .filter(|token| token.kind() == SyntaxKind::COMMENT)
            .filter_map(|token| {
                token
                    .text()
                    .strip_prefix("/*")
                    .and_then(|rest| rest.strip_suffix(">*/"))
                    .and_then(|mark| mark.parse::<u64>().ok())
            });
        std::iter::once(first).chain(inner).map(|mark| &self.rows[&mark]).collect()
    }

    /// The source text of the place of a row in `lib.rs`, or `None` for another file.
    fn source<'a>(&self, row: &serde_json::Value, source: &'a str) -> Option<&'a str> {
        let place = &row[4];
        (place.is_array() && self.file(place).ends_with("probe/src/lib.rs"))
            .then(|| &source[usize::try_from(place[1].as_u64().unwrap()).unwrap()..usize::try_from(place[2].as_u64().unwrap()).unwrap()])
    }

    /// The identity of each definition by its def path.
    fn identities(&self) -> HashMap<String, String> {
        self.list("d")
            .iter()
            .map(|definition| {
                (
                    definition["p"].as_str().unwrap().to_string(),
                    definition["i"].as_str().unwrap().to_string(),
                )
            })
            .collect()
    }
}

#[test]
fn the_macro_record_has_the_text_the_origin_and_the_chain_of_each_node_and_each_definition() {
    Probe::ensure_driver();
    let probe = Probe {
        scratch: PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("semilla-normal-macros"),
    };
    let record = probe.record("base", LIB);
    // The text of each region parses into the kind of its first node, and the digest is there.
    for region in record.list("r") {
        assert!(!record.plain(region).is_empty(), "{region}");
        assert_eq!(region["h"].as_str().map(str::len), Some(32), "{region}");
    }
    // A node that is a copy of an argument has the range of the argument in the call.
    let assert_eq = record.regions("assert_eq");
    let copies: Vec<&str> = record
        .nodes(assert_eq[0])
        .into_iter()
        .filter(|row| row[3] == "a")
        .filter_map(|row| record.source(row, LIB))
        .collect();
    assert!(copies.contains(&"f(x) * 2") && copies.contains(&"4"), "{copies:?}");
    // A node from a `macro_rules!` arm has the range in the definition: two calls of the first
    // arm and one of the second.
    let arms: Vec<(String, &str)> = record
        .regions("pick")
        .into_iter()
        .map(|region| {
            let root = record.nodes(region)[0];
            assert_eq!(root[3], "d", "{root}");
            (record.plain(region), record.source(root, LIB).expect("a place in lib.rs"))
        })
        .collect();
    assert_eq!(
        arms,
        vec![
            ("1 + 10".to_string(), "$a + 10"),
            ("2 + 10".to_string(), "$a + 10"),
            ("3 * 4".to_string(), "$a * $b")
        ]
    );
    // The chain of a nested call has two steps in the order outside to inside.
    let inner = record.regions("inner");
    assert_eq!(record.chain(inner[0]["x"].as_u64()), ["bang:outer", "bang:inner"]);
    assert_eq!(record.plain(inner[0]), "5 * 3 - 1");
    // A node that a built-in derive makes has no copy as its origin: its span is the call site
    // (the relation `c`), and the derive and its attribute are in its chain. The name of the
    // item is a copy of the name in the item.
    let clone = record.regions("Clone");
    assert_eq!(record.chain(clone[0]["x"].as_u64()), ["attr:derive", "derive:Clone"]);
    let nodes = record.nodes(clone[0]);
    assert_eq!((&nodes[0][3], record.source(nodes[0], LIB)), (&serde_json::json!("c"), Some("Clone")));
    assert!(
        nodes.iter().any(|row| row[3] == "a" && record.source(row, LIB) == Some("Point")),
        "{nodes:?}"
    );
    // A proc macro that makes its tokens from text: each node has the call site.
    let named = record.regions("pm::Named");
    assert!(record.nodes(named[0]).iter().all(|row| row[3] == "c"), "{named:?}");
    // A built-in macro as the whole output of a call: the literal has the span of the call in the
    // source with no expansion, and it is the region of that call (not a copy: other text).
    let here = record.regions("here");
    assert_eq!(here.len(), 1, "{here:?}");
    assert_eq!(record.plain(here[0]), "67u32");
    let row = record.nodes(here[0])[0];
    assert_eq!((&row[3], record.source(row, LIB)), (&serde_json::json!("a"), Some("here!()")));
    // [R119-9] A path that the macro itself writes has the definition that the resolver gives:
    // the row of its last name names the entry `probe::f` of `n`.
    let via = record.regions("call_f");
    let named: Vec<&str> = record
        .nodes(via[0])
        .into_iter()
        .filter(|row| row[0] == "n" && row[3] == "d")
        .filter_map(|row| row[5].as_u64())
        .filter_map(|target| record.list("n")[usize::try_from(target).unwrap()]["p"].as_str())
        .collect();
    assert!(named.contains(&"probe::f"), "{named:?}");
    // The definition entries: the kind and the identity of each one. The path of an entry is the
    // path of the definition (`core::macros::assert_eq`), not the path by which this crate sees it.
    let kinds: HashMap<String, (String, String)> = record
        .list("d")
        .iter()
        .map(|definition| {
            let identity = definition["i"].as_str().unwrap().split(' ').next().unwrap().to_string();
            (
                definition["p"].as_str().unwrap().to_string(),
                (definition["k"].as_str().unwrap().to_string(), identity),
            )
        })
        .collect();
    let kind = |path: &str| kinds.get(path).map(|(kind, identity)| format!("{kind} {identity}"));
    assert_eq!(kind("pick").as_deref(), Some("rules text"), "{kinds:?}");
    assert_eq!(kind("outer").as_deref(), Some("rules text"), "{kinds:?}");
    assert_eq!(kind("core::macros::assert_eq").as_deref(), Some("rules tokens"), "{kinds:?}");
    assert_eq!(kind("core::clone::Clone").as_deref(), Some("builtin crate"), "{kinds:?}");
    assert_eq!(kind("pm::Named").as_deref(), Some("proc crate"), "{kinds:?}");
    // A macro of a method of an impl: the path has the impl of the def path data, and the driver
    // asks no query of the type check for it (the tree is not lowered at the end of the expansion).
    assert_eq!(kind("{impl#0}::total::local_sum").as_deref(), Some("rules text"), "{kinds:?}");
    assert_eq!(record.regions("local_sum").len(), 1);
    // One changed arm: a different identity for that definition, the same for each other one.
    // The tree is in the same folder: the hash of a proc macro crate depends on its path too.
    let changed = probe.record("base", &LIB.replace("$a * $b\n", "$a * $b + 0\n"));
    let (before, after) = (record.identities(), changed.identities());
    let differ: Vec<&String> = before.keys().filter(|path| before.get(*path) != after.get(*path)).collect();
    assert_eq!(differ, [&"pick".to_string()], "{before:?}\n{after:?}");
}
