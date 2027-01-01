//! [R127-7] The tests of the stored outcome of the compare of the expanded code: each input of
//! the key, and the read of a stored outcome. [R147-1] [R147-2] The pairs of the calls and their
//! direct changes.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use semilla_core::macros::MacroRecord;

use semilla_core::places::{Lines, PairPlaces};
use semilla_core::treeorigins::{TokenOrigin, TokenOrigins};
use semilla_syntax::Workspace;

use super::{CallResult, Direct, DirectKind, MadeItems, Outcome, TreeMap, Versions};
use crate::expand::ExpansionUnit;

/// A folder that a test removes at its end.
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The two trees of two texts of a library root.
fn trees(old: &str, new: &str) -> [Workspace; 2] {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let root = std::env::temp_dir().join(format!("semilla-macros-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
    let _scratch = Scratch(root.clone());
    [("old", old), ("new", new)].map(|(side, text)| {
        let dir = root.join(side);
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(dir.join("src/lib.rs"), text).unwrap();
        std::fs::write(
            dir.join("Cargo.toml"),
            "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        )
        .unwrap();
        Workspace::load_for_tests(&dir).expect("the text parses")
    })
}

/// A unit with the macro record `index` (and its code file next to it).
fn unit(config: &str, target: &str, index: &Path) -> ExpansionUnit {
    ExpansionUnit {
        config: config.into(),
        target: target.into(),
        macros: Some(index.to_path_buf()),
        ..Default::default()
    }
}

/// Writes the two files of a macro record and gives the path of the index file.
fn record(folder: &Path, name: &str, index: &str, code: &str) -> PathBuf {
    let path = folder.join(format!("{name}.macros.json"));
    std::fs::write(&path, index).unwrap();
    std::fs::write(path.with_extension("nodes"), code).unwrap();
    path
}

/// The inputs of the compare of two sides of one unit each, with the map of a tree intent file.
fn inputs(units: [&ExpansionUnit; 2], trees: [&Workspace; 2], map: Option<TreeMap<'_>>) -> Vec<Vec<u8>> {
    Versions {
        units: units.map(std::slice::from_ref),
        trees,
        map,
    }
    .inputs()
}

#[test]
fn each_input_of_the_stored_compare_gives_other_input_bytes() {
    let folder = std::env::temp_dir().join(format!("semilla-macros-key-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let _scratch = Scratch(folder.clone());
    let base = record(&folder, "a", "{\"x\":[]}", "{\"m\":1,\"t\":\"x\"}\n");
    let other_index = record(&folder, "b", "{\"x\":[1]}", "{\"m\":1,\"t\":\"x\"}\n");
    let other_code = record(&folder, "c", "{\"x\":[]}", "{\"m\":1,\"t\":\"y\"}\n");
    let [old, new] = trees("pub fn f() {}\n", "pub fn f() { g(); }\n");
    let [_, other_tree] = trees("", "pub fn f() { h(); }\n");
    let none = None;
    let pairs = [PairPlaces {
        statements: vec![1],
        places: vec![Lines {
            old: false,
            file: "src/lib.rs".into(),
            first: 1,
            last: 1,
        }],
        bytes: vec![(13, 17)],
        code: true,
        ..PairPlaces::default()
    }];
    let origins = TokenOrigins {
        files: [("src/lib.rs".to_string(), vec![((13, 14), TokenOrigin::Made(1))])].into(),
    };
    let empty = TokenOrigins::default();
    let one = unit("dev", "demo.lib.1", &base);
    let found = inputs([&one, &one], [&old, &new], none);
    // The same inputs give the same bytes; the hash of a target name depends on the folder of
    // the tree, and the compare does not read it.
    assert_eq!(found, inputs([&one, &unit("dev", "demo.lib.2", &base)], [&old, &new], none));
    let no_record = ExpansionUnit { macros: None, ..one.clone() };
    let listed = ExpansionUnit {
        list: vec![crate::expand::Expansion::default()],
        ..one.clone()
    };
    let others = [
        inputs([&one, &unit("release", "demo.lib.1", &base)], [&old, &new], none),
        inputs([&one, &unit("dev", "other.lib.1", &base)], [&old, &new], none),
        inputs([&one, &unit("dev", "demo.lib.1", &other_index)], [&old, &new], none),
        inputs([&one, &unit("dev", "demo.lib.1", &other_code)], [&old, &new], none),
        inputs([&one, &no_record], [&old, &new], none),
        inputs([&one, &listed], [&old, &new], none),
        inputs([&one, &one], [&old, &other_tree], none),
        inputs([&one, &one], [&new, &new], none),
        inputs([&one, &one], [&old, &new], Some(TreeMap { pairs: &[], origins: &empty })),
        inputs(
            [&one, &one],
            [&old, &new],
            Some(TreeMap {
                pairs: &pairs,
                origins: &origins,
            }),
        ),
        inputs(
            [&one, &one],
            [&old, &new],
            Some(TreeMap {
                pairs: &[],
                origins: &origins,
            }),
        ),
    ];
    for (index, other) in others.iter().enumerate() {
        assert_ne!(&found, other, "input {index}");
    }
    // A change of the files of a record after the first read gives other bytes too.
    std::fs::write(base.with_extension("nodes"), "{\"m\":1,\"t\":\"z\"}\n").unwrap();
    assert_ne!(found, inputs([&one, &one], [&old, &new], none));
}

#[test]
fn a_stored_outcome_reads_back_with_the_same_calls() {
    let outcome = Outcome {
        calls: vec![CallResult {
            name: "make".into(),
            kind: "bang".into(),
            places: [Some("src/lib.rs:4".into()), Some("src/lib.rs:5".into())],
            ranges: [Some(("src/lib.rs".into(), 30, 40)), Some(("src/lib.rs".into(), 31, 41))],
            lines: [Some((4, 4)), Some((5, 5))],
            direct: vec![Direct {
                statement: 2,
                kind: DirectKind::Definition("demo::make".into()),
            }],
            items: MadeItems {
                new: vec!["demo::g".into()],
                removed: vec!["demo::f".into()],
                kept: 1,
            },
            context: Some("only the context of the call changes: the line of the call".into()),
            moves: true,
            definitions: vec!["`demo::make`: the `macro_rules!` definition at src/lib.rs:1 changes".into()],
        }],
        definitions: vec!["demo::make".into()],
    };
    let read: Outcome = serde_json::from_slice(&serde_json::to_vec(&outcome).unwrap()).unwrap();
    assert_eq!(read, outcome);
    assert_eq!(read.text(), outcome.text());
}

/// A side with one region for each call `(kind, name, start, end)` in `src/lib.rs`, with the
/// definition `demo::m` at the bytes `definition` of the same file. A call of the kind `pass` (a
/// pass of the compiler) has no call site.
fn side_of<'a>(tree: &'a Workspace, calls: &[(&str, &str, usize, usize)], definition: (usize, usize)) -> super::Side<'a> {
    let expansions: Vec<String> = calls
        .iter()
        .map(|(kind, name, start, end)| {
            let site = if *kind == "pass" {
                String::new()
            } else {
                format!(",\"c\":[0,{start},{end}]")
            };
            format!("{{\"k\":\"{kind}\",\"n\":\"{name}\",\"d\":0{site}}}")
        })
        .collect();
    let regions: Vec<String> = (0..calls.len())
        .map(|index| format!("{{\"x\":{index},\"k\":\"i\",\"m\":{index},\"h\":\"h\"}}"))
        .collect();
    let index = format!(
        "{{\"v\":1,\"f\":[\"src/lib.rs\"],\"x\":[{}],\"d\":[{{\"k\":\"rules\",\"p\":\"demo::m\",\"c\":\"demo\",\"s\":[0,{},{}],\"i\":\"text 1\"}}],\"r\":[{}]}}",
        expansions.join(","),
        definition.0,
        definition.1,
        regions.join(",")
    );
    super::Side::new(MacroRecord::parse(&index, PathBuf::new()).expect("the index parses"), tree, &[])
}

/// A pair of the tree intent file with one place on one side.
fn pair(statement: usize, old: bool, bytes: (usize, usize)) -> PairPlaces {
    PairPlaces {
        statements: vec![statement],
        places: vec![Lines {
            old,
            file: "src/lib.rs".into(),
            first: 1,
            last: 1,
        }],
        bytes: vec![bytes],
        code: true,
        ..PairPlaces::default()
    }
}

#[test]
fn a_call_pairs_with_the_old_call_of_its_tokens_and_names_its_direct_changes() {
    // Old: `m!(a); m!(b);` with the definition at 0..10. New: the first call moves after the
    // second one, the input of the second one changes, and a third call is new.
    let old_text = "macro_rules! m {() => {}}\nfn f() { m!(a); m!(b); }\n";
    let new_text = "macro_rules! m {() => {}}\nfn f() { m!(c); m!(a); m!(d); }\n";
    let [old, new] = trees(old_text, new_text);
    let at = |text: &str, call: &str| {
        let start = text.find(call).unwrap();
        (start, start + call.len())
    };
    let (a_old, b_old) = (at(old_text, "m!(a)"), at(old_text, "m!(b)"));
    let (c_new, a_new, d_new) = (at(new_text, "m!(c)"), at(new_text, "m!(a)"), at(new_text, "m!(d)"));
    let sides = [
        side_of(&old, &[("bang", "m", a_old.0, a_old.1), ("bang", "m", b_old.0, b_old.1)], (0, 10)),
        side_of(
            &new,
            &[
                ("bang", "m", c_new.0, c_new.1),
                ("bang", "m", a_new.0, a_new.1),
                ("bang", "m", d_new.0, d_new.1),
            ],
            (0, 10),
        ),
    ];
    let token = |file_start: usize, (start, end): (usize, usize)| {
        (
            (start, end),
            TokenOrigin::Old {
                file: "src/lib.rs".into(),
                bytes: (file_start, file_start + end - start),
            },
        )
    };
    let origins = TokenOrigins {
        files: [(
            "src/lib.rs".to_string(),
            vec![
                token(b_old.0, (c_new.0, c_new.0 + 3)),
                ((c_new.0 + 3, c_new.0 + 4), TokenOrigin::Made(2)),
                token(b_old.1 - 1, (c_new.1 - 1, c_new.1)),
                token(a_old.0, a_new),
                ((d_new.0, d_new.1), TokenOrigin::Made(3)),
            ],
        )]
        .into(),
    };
    let pairs = super::CallMap { origins: Some(&origins) }.pair_calls(&sides);
    assert_eq!(pairs, vec![[Some(1), Some(0)], [Some(0), Some(1)], [None, Some(2)]]);
    assert_eq!(super::CallMap { origins: None }.pair_calls(&sides).len(), 5);
    let changed = super::class::Changed::new(
        [&old, &new],
        &[
            // The pair of statement 2 holds two calls: the token that it writes in the first
            // call names it.
            pair(2, false, (c_new.0, a_new.1)),
            pair(4, true, (2, 8)),
            pair(5, false, (0, new_text.len())),
        ],
        Some(&origins),
    );
    let calls = [Some(&sides[0].calls[1]), Some(&sides[1].calls[0])];
    let direct = |statement, kind| Direct { statement, kind };
    assert_eq!(
        changed.direct(&sides, calls),
        vec![direct(2, DirectKind::Input), direct(4, DirectKind::Definition("demo::m".into()))]
    );
}

#[test]
fn a_call_with_no_place_pairs_only_when_its_crate_has_one_call_of_its_kind_and_name_on_each_side() {
    let text = "fn f() {}\n";
    let [old, new] = trees(text, text);
    let pass = |name| ("pass", name, 0, 0);
    let sides = [
        side_of(&old, &[pass("test harness"), pass("imports"), pass("imports")], (0, 2)),
        side_of(&new, &[pass("imports"), pass("test harness"), pass("imports")], (0, 2)),
    ];
    let mut pairs = super::CallMap { origins: None }.pair_calls(&sides);
    pairs.sort();
    assert_eq!(
        pairs,
        vec![[None, Some(0)], [None, Some(2)], [Some(0), Some(1)], [Some(1), None], [Some(2), None]]
    );
}
