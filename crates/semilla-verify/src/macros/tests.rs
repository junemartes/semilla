//! [R127-7] The tests of the stored outcome of the compare of the expanded code: each input of
//! the key, and the read of a stored outcome.

use std::path::{Path, PathBuf};

use semilla_syntax::Workspace;

use super::class::{At, Source};
use super::{CallResult, Class, Difference, Origin, Outcome, Versions, Virtuals};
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

/// The inputs of the compare of two sides of one unit each, with the renames `renames`.
fn inputs(units: [&ExpansionUnit; 2], trees: [&Workspace; 2], renames: &semilla_syntax::Renames) -> Vec<Vec<u8>> {
    Versions {
        units: units.map(std::slice::from_ref),
        trees,
        renames,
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
    let none = semilla_syntax::Renames::default();
    let renamed = semilla_syntax::Renames {
        items: [("crate::f".to_string(), "crate::g".to_string())].into(),
        ..Default::default()
    };
    let one = unit("dev", "demo.lib.1", &base);
    let found = inputs([&one, &one], [&old, &new], &none);
    // The same inputs give the same bytes; the hash of a target name depends on the folder of
    // the tree, and the compare does not read it.
    assert_eq!(found, inputs([&one, &unit("dev", "demo.lib.2", &base)], [&old, &new], &none));
    let no_record = ExpansionUnit { macros: None, ..one.clone() };
    let others = [
        inputs([&one, &unit("release", "demo.lib.1", &base)], [&old, &new], &none),
        inputs([&one, &unit("dev", "other.lib.1", &base)], [&old, &new], &none),
        inputs([&one, &unit("dev", "demo.lib.1", &other_index)], [&old, &new], &none),
        inputs([&one, &unit("dev", "demo.lib.1", &other_code)], [&old, &new], &none),
        inputs([&one, &no_record], [&old, &new], &none),
        inputs([&one, &one], [&old, &other_tree], &none),
        inputs([&one, &one], [&new, &new], &none),
        inputs([&one, &one], [&old, &new], &renamed),
    ];
    for (index, other) in others.iter().enumerate() {
        assert_ne!(&found, other, "input {index}");
    }
    // A change of the files of a record after the first read gives other bytes too.
    std::fs::write(base.with_extension("nodes"), "{\"m\":1,\"t\":\"z\"}\n").unwrap();
    assert_ne!(found, inputs([&one, &one], [&old, &new], &none));
}

#[test]
fn a_stored_outcome_reads_back_with_the_same_calls_and_the_same_virtual_crates() {
    let texts = ["mod c0 {\nfn region() {\n1\n}\n}\n", "mod c0 {\nfn region() {\n2\n}\n}\n"];
    let [old, new] = trees(texts[0], texts[1]);
    let edit = semilla_syntax::diff(&old, &new, &semilla_syntax::Renames::default())
        .into_iter()
        .find(|edit| edit.view != semilla_core::View::File)
        .expect("the two texts differ in one node");
    let names = super::Names {
        copies: [((10, 11), ("src/lib.rs".to_string(), 4, 5))].into(),
        made: [
            ((12, 13), super::Made::Def("demo::f".into(), Some(("src/lib.rs".into(), 3, "f".into())))),
            ((14, 15), super::Made::Local),
        ]
        .into(),
    };
    let virtuals = Virtuals {
        texts: texts.map(str::to_string),
        names: [names.clone(), super::Names::default()],
        parsed: std::sync::OnceLock::new(),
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
        }],
        definitions: vec!["demo::make".into()],
        virtuals: vec![virtuals],
    };
    let read: Outcome = serde_json::from_slice(&serde_json::to_vec(&outcome).unwrap()).unwrap();
    assert_eq!(format!("{:?}", read.calls), format!("{:?}", outcome.calls));
    assert_eq!(read.definitions, outcome.definitions);
    assert_eq!(read.text(), outcome.text());
    // The virtual crates of a read outcome: the trees of the texts, and the names.
    let at = read.calls[0].differences[0].at.as_ref().unwrap();
    let crates = read.crates(at).expect("the texts parse");
    assert_eq!(semilla_syntax::stored::encode(&crates.trees[0]), semilla_syntax::stored::encode(&old));
    assert_eq!(semilla_syntax::stored::encode(&crates.trees[1]), semilla_syntax::stored::encode(&new));
    assert_eq!(format!("{:?}", crates.names[0]), format!("{names:?}"));
}
