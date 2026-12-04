//! [R127-7] The tests of the stored outcome of the compare of the expanded code: each input of
//! the key, and the read of a stored outcome.

use std::path::{Path, PathBuf};

use semilla_core::macros::MacroRecord;

use semilla_core::treejudge::{Lines, PairPlaces};
use semilla_core::treeorigins::{TokenOrigin, TokenOrigins};
use semilla_syntax::Workspace;

use super::class::{At, Source};
use super::compare::{Made, Names};
use super::{CallResult, Class, Difference, Direct, DirectKind, Origin, Outcome, TreeMap, Versions, Virtuals};
use crate::expand::{ExpansionUnit, Scratch};

/// The two trees of two texts of a library root.
fn trees(old: &str, new: &str) -> [Workspace; 2] {
    Virtuals::parse(&[old.to_string(), new.to_string()]).expect("the two texts parse")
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
    let others = [
        inputs([&one, &unit("release", "demo.lib.1", &base)], [&old, &new], none),
        inputs([&one, &unit("dev", "other.lib.1", &base)], [&old, &new], none),
        inputs([&one, &unit("dev", "demo.lib.1", &other_index)], [&old, &new], none),
        inputs([&one, &unit("dev", "demo.lib.1", &other_code)], [&old, &new], none),
        inputs([&one, &no_record], [&old, &new], none),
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
fn a_stored_outcome_reads_back_with_the_same_calls_and_the_same_virtual_crates() {
    let texts = ["mod c0 {\nfn region() {\n1\n}\n}\n", "mod c0 {\nfn region() {\n2\n}\n}\n"];
    let [old, new] = trees(texts[0], texts[1]);
    let edit = semilla_syntax::diff(&old, &new, &semilla_syntax::Renames::default())
        .into_iter()
        .find(|edit| edit.view != semilla_core::View::File)
        .expect("the two texts differ in one node");
    let names = Names {
        copies: [((10, 11), ("src/lib.rs".to_string(), 4, 5))].into(),
        made: [
            ((12, 13), Made::Def("demo::f".into(), Some(("src/lib.rs".into(), 3, "f".into())))),
            ((14, 15), Made::Local),
        ]
        .into(),
    };
    let virtuals = Virtuals {
        texts: texts.map(str::to_string),
        names: [names.clone(), Names::default()],
    };
    let source = Source {
        side: 1,
        file: "src/lib.rs".into(),
        range: (4, 5),
        target: Some("demo::g".into()),
    };
    let difference = Difference {
        texts: ["1".into(), "2".into()],
        origins: vec![Origin {
            side: 1,
            place: "src/lib.rs:3".into(),
            copy: true,
            changed: true,
        }],
        chain: vec!["demo::make".into()],
        definitions: vec!["demo::make (src/lib.rs:1)".into()],
        inputs: vec!["src/lib.rs:3".into()],
        made_at: vec![source.clone()],
        class: Class::FromEdit,
        sources: vec![source],
        reads: ["src/data.txt".to_string()].into(),
        copies: true,
        made: false,
        at: Some(At { unit: 0, edit }),
        call: 0,
    };
    let outcome = Outcome {
        calls: vec![CallResult {
            name: "make".into(),
            kind: "bang".into(),
            places: [Some("src/lib.rs:3".into()), Some("src/lib.rs:3".into())],
            differences: vec![difference],
            ranges: [None, Some(("src/lib.rs".into(), 20, 30))],
            direct: vec![Direct {
                statement: 2,
                kind: DirectKind::Definition("demo::make".into()),
            }],
        }],
        definitions: vec!["demo::make".into()],
        virtuals: vec![virtuals],
    };
    let read: Outcome = serde_json::from_slice(&serde_json::to_vec(&outcome).unwrap()).unwrap();
    assert_eq!(format!("{:?}", read.calls), format!("{:?}", outcome.calls));
    assert_eq!(read.definitions, outcome.definitions);
    assert_eq!(read.text(), outcome.text());
}

/// A side with one region for each call `(kind, name, start, end)` in `src/lib.rs`, with the
/// definition `demo::m` at the bytes `definition` of the same file.
fn side_of<'a>(tree: &'a Workspace, calls: &[(&str, &str, usize, usize)], definition: (usize, usize)) -> super::Side<'a> {
    let expansions: Vec<String> = calls
        .iter()
        .map(|(kind, name, start, end)| format!("{{\"k\":\"{kind}\",\"n\":\"{name}\",\"d\":0,\"c\":[0,{start},{end}]}}"))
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
    super::Side::new(MacroRecord::parse(&index, PathBuf::new()).expect("the index parses"), tree)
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
            pair(2, false, (c_new.0 + 3, c_new.0 + 4)),
            pair(4, true, (2, 8)),
            pair(5, false, (0, new_text.len())),
        ],
    );
    let calls = [Some(&sides[0].calls[1]), Some(&sides[1].calls[0])];
    let direct = |statement, kind| Direct { statement, kind };
    assert_eq!(
        changed.direct(&sides, calls),
        vec![direct(2, DirectKind::Input), direct(4, DirectKind::Definition("demo::m".into()))]
    );
}
