//! Tests of the verifier with fake oracles.

use std::collections::BTreeMap;

use semilla_core::Step;
use semilla_syntax::Workspace;

use super::*;

const MANIFEST: &str = "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n";

pub(crate) fn load(src: &str) -> (tempfile::TempDir, Workspace) {
    load_with(MANIFEST, src)
}

fn load_with(manifest: &str, src: &str) -> (tempfile::TempDir, Workspace) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("src")).unwrap();
    std::fs::write(dir.path().join("Cargo.toml"), manifest).unwrap();
    std::fs::write(dir.path().join("src/lib.rs"), src).unwrap();
    let ws = Workspace::load_for_tests(dir.path()).unwrap();
    // Design 52.1: each source text of the tests has the parts of each node.
    for item in ws.items.values() {
        assert_eq!(item.body.as_ref().and_then(|body| body.parts_fault(&mut 0)), None, "{}", item.path);
    }
    (dir, ws)
}

pub(crate) fn step() -> Step {
    // The tests of the compare results need a step with the compiled check (design 50).
    Step {
        index: 0,
        intent: "test".into(),
        claims: semilla_core::NoClaims,
        tree_before: "a".into(),
        tree_after: "b".into(),
        syntax_only: false,
        build_check: None,
        type_checks: Vec::new(),
        agent: semilla_core::AgentFacts::default(),
        configurations: None,
    }
}

fn equal(level: &str) -> BodyStatus {
    BodyStatus::Equal {
        level: level.into(),
        proof: Vec::new(),
    }
}

fn different(cfg: bool) -> BodyStatus {
    BodyStatus::Different { cfg_changed: cfg }
}

fn load_files(files: &[(&str, &str)]) -> (tempfile::TempDir, Workspace) {
    let dir = tempfile::tempdir().unwrap();
    for (path, text) in files {
        let full = dir.path().join(path);
        std::fs::create_dir_all(full.parent().unwrap()).unwrap();
        std::fs::write(full, text).unwrap();
    }
    let ws = Workspace::load_for_tests(dir.path()).unwrap();
    (dir, ws)
}

#[test]
fn each_twin_under_cfg_has_its_own_item() {
    // Batch 7b, part 4.4: two definitions of one name under `cfg` have one MIR name at two
    // places. The body at each place belongs to the item at that place.
    let (_d, ws) = load("#[cfg(unix)]\npub fn cut(a: u64) -> u64 {\n    a + 1\n}\n#[cfg(not(unix))]\npub fn cut(a: u64) -> u64 {\n    a\n}\n");
    let bodies = vec![
        body("demo::cut", "src/lib.rs", 2, different(false)),
        body("demo::cut", "src/lib.rs", 6, equal("n0")),
    ];
    let index = checks::BodyIndex::new(&bodies, &ws, &ws);
    assert_eq!(index.item_of(&bodies[0]).as_deref(), Some("demo::cut#0"));
    assert_eq!(index.item_of(&bodies[1]).as_deref(), Some("demo::cut#1"));
}

#[test]
fn the_final_assertion_finds_a_changed_body_with_no_owner() {
    // Invariant I1, checked on a result that a defect in the verifier could make.
    let (_d, ws) = load("pub fn g() -> u32 {\n    1\n}\n");
    let bodies = vec![BodyComparison {
        calls: Vec::new(),
        graphs: Vec::new(),
        name: "demo::g".into(),
        span: None,
        status: different(false),
        config: Vec::new(),
        range: None,
        places: Vec::new(),
        names: Vec::new(),
        elements: None,
    }];
    let index = checks::BodyIndex::new(&bodies, &ws, &ws);
    let input = owners::Input {
        bodies: &bodies,
        body_index: &index,
        before: &ws,
        after: &ws,
        callees: None,
        expansions: &[],
    };
    let mut report = StepFacts::default();
    assert_eq!(owners::check(&input, &report), ["demo::g"]);
    // A fact that does not list the body is not an owner.
    report.facts.push(semilla_core::Fact {
        id: "f1".into(),
        part: "visibility".into(),
        ..Default::default()
    });
    assert_eq!(owners::check(&input, &report), ["demo::g"]);
    report.facts[0].affected = vec!["demo::g".into()];
    assert_eq!(owners::check(&input, &report), [] as [std::string::String; 0]);
    // The assignment always gives an owner.
    let mut report = StepFacts::default();
    owners::assign(&input, &mut report);
    assert!(owners::check(&input, &report).is_empty(), "{:#?}", report.facts);
}

fn body(name: &str, file: &str, line: usize, status: BodyStatus) -> BodyComparison {
    BodyComparison {
        calls: Vec::new(),
        graphs: Vec::new(),
        name: name.into(),
        span: Some((file.into(), line)),
        status,
        config: Vec::new(),
        range: None,
        places: Vec::new(),
        names: Vec::new(),
        elements: None,
    }
}

// Batch 7c, part 2 (design 37.4).

#[test]
fn a_rename_key_with_a_twin_number_gets_the_name_of_the_body() {
    // [R128-15] A module and a function have the name `encode`: the items of the module have the
    // plain path of the compiler, and the function has a number.
    let module = "pub mod encode {\n    pub fn max_len(a: usize) -> usize {\n        a + 1\n    }\n    pub fn other() {}\n}\npub fn encode(a: usize) -> usize {\n    encode::max_len(a)\n}\n#[cfg(unix)]\npub fn twin() -> u8 {\n    1\n}\n#[cfg(windows)]\npub fn twin() -> u8 {\n    2\n}\n";
    let (_a, before) = load_files(&[("Cargo.toml", MANIFEST), ("src/lib.rs", module)]);
    let (_b, after) = load_files(&[("Cargo.toml", MANIFEST), ("src/lib.rs", &module.replace("max_len", "max_len_x"))]);
    assert!(
        before.items.contains_key("demo::encode::max_len") && before.items.contains_key("demo::encode#1"),
        "{:?}",
        before.items.keys().collect::<Vec<_>>()
    );
    let map = |pairs: &[(&str, &str)]| -> BTreeMap<String, String> { pairs.iter().map(|(old, new)| (old.to_string(), new.to_string())).collect() };
    let renames = map(&[("demo::encode::max_len", "demo::encode::max_len_x"), ("demo::plain", "demo::plain_x")]);
    assert_eq!(checks::body_renames(&renames, &before, &after, [None, None]), renames);
    // A twin of a `cfg` with a number and a plain path in one key: the number goes.
    let renames = map(&[("demo::twin#1", "demo::twin#1")]);
    let (_c, one) = load_files(&[("Cargo.toml", MANIFEST), ("src/lib.rs", "pub fn twin() -> u8 {\n    1\n}\n")]);
    assert_eq!(
        checks::body_renames(&map(&[("demo::twin", "demo::twin")]), &one, &one, [None, None]),
        map(&[("demo::twin", "demo::twin")])
    );
    // Two twins have one body name (`demo::twin`): the key is not unique, and it stays as it is.
    assert_eq!(checks::body_renames(&renames, &before, &before, [None, None]), renames);
    let renames = map(&[("demo::twin#0", "demo::twin_x")]);
    assert_eq!(checks::body_renames(&renames, &before, &before, [None, None]), renames);
    assert_eq!(checks::no_twin_numbers("a::b#0::c#12.d"), "a::b::c.d");
    assert_eq!(checks::no_twin_numbers("a::use#0x::b#"), "a::use#0x::b#");
}

/// Design 61.14 (R61.14-2): the file of a span wins over a file that only ends with it. Two
/// packages have the file `tests/lib.rs`: the span `zeta/tests/lib.rs` gives the item of its own
/// file. The wrong item comes first in each order that a search can use: it is smaller (line 1
/// to 2), its path is first (`alpha` before `zeta_x`), and its file is first (`tests/lib.rs`
/// before `zeta/tests/lib.rs`). So only the rule gives the right item. A span with no file of the
/// workspace still finds the item by the end of its path (line 3: only one item has it).
// rule+ R61.14-2
// rule- R61.14-2
#[test]
fn the_file_of_a_span_wins_over_a_file_that_ends_with_it() {
    let files = [
        (
            "Cargo.toml",
            "[package]\nname = \"alpha\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[workspace]\nmembers = [\"zeta\"]\n\n[[test]]\nname = \"integration\"\npath = \"tests/lib.rs\"\n",
        ),
        ("src/lib.rs", "pub fn size() -> usize {\n    1\n}\n"),
        ("tests/lib.rs", "fn suite() -> usize {\n    1 }\n"),
        (
            "zeta/Cargo.toml",
            "[package]\nname = \"zeta-x\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[[test]]\nname = \"integration\"\npath = \"tests/lib.rs\"\n",
        ),
        ("zeta/src/lib.rs", "pub fn count() -> usize {\n    1\n}\n"),
        ("zeta/tests/lib.rs", "fn suite() -> usize {\n    2\n}\n"),
    ];
    let (_dir, workspace) = load_files(&files);
    let index = &workspace.body_items().expect("the items did not change").by_file;
    let span = |file: &str, line: usize| Some((file.to_string(), line));
    let right = Some("zeta_x (test \"integration\")::suite".to_string());
    let wrong = Some("alpha (test \"integration\")::suite".to_string());
    let names = || workspace.items.keys().cloned().collect::<Vec<_>>();
    // Each line of the span is in the two items.
    for line in [1, 2] {
        let own = crate::checks::find_item_by("integration::suite::DATA", span("zeta/tests/lib.rs", line).as_ref(), &workspace);
        assert_eq!(own, right, "{:?}", names());
        assert_eq!(
            crate::checks::find_scan("integration::suite::DATA", span("zeta/tests/lib.rs", line).as_ref(), &workspace),
            right
        );
        assert_eq!(
            crate::checks::find_indexed("integration::suite::DATA", span("zeta/tests/lib.rs", line).as_ref(), &workspace, index),
            right
        );
        // The file `tests/lib.rs` gives its own item.
        assert_eq!(
            crate::checks::find_scan("integration::suite::DATA", span("tests/lib.rs", line).as_ref(), &workspace),
            wrong
        );
        assert_eq!(
            crate::checks::find_indexed("integration::suite::DATA", span("tests/lib.rs", line).as_ref(), &workspace, index),
            wrong
        );
    }
    // The negative case: an absolute path ends with a file of the workspace.
    let found = crate::checks::find_scan("x", span("/abs/repo/zeta/tests/lib.rs", 3).as_ref(), &workspace);
    assert_eq!(found, right);
    assert_eq!(
        crate::checks::find_indexed("x", span("/abs/repo/zeta/tests/lib.rs", 3).as_ref(), &workspace, index),
        found
    );
}

/// Batch 7c, part 6.1 (design 37.20): the index of the items by file gives the answer of the
/// full search for each name and each line. The fixture has a nested function, two files with
/// an equal last name, two functions on one line, and a constant of a bench target.
#[test]
fn the_item_index_gives_the_answer_of_the_full_search() {
    let files = [
        (
            "Cargo.toml",
            "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[[bench]]\nname = \"hex\"\nharness = false\n",
        ),
        (
            "src/lib.rs",
            "pub mod a;\npub mod b;\npub fn outer(x: u32) -> u32 {\n    fn inner(y: u32) -> u32 {\n        y + 1\n    }\n    inner(x)\n}\npub fn one() -> u32 { 1 } pub fn two() -> u32 { 2 }\npub const LIMIT: u32 = 3;\npub static NAME: &str = \"n\";\n",
        ),
        ("src/a/mod.rs", "pub fn get() -> u32 {\n    1\n}\npub const LIMIT: u32 = 4;\n"),
        (
            "src/b/mod.rs",
            "pub fn get() -> u32 {\n    2\n}\npub struct S;\nimpl S {\n    pub fn get(&self) -> u32 {\n        3\n    }\n}\n",
        ),
        ("benches/hex.rs", "const DATA: [u8; 2] = [1, 2];\nfn main() {\n    let _ = DATA;\n}\n"),
    ];
    let (_dir, workspace) = load_files(&files);
    let index = &workspace.body_items().expect("the items did not change").by_file;
    assert!(index.values().flatten().count() >= 10, "{index:?}");
    let mut names: Vec<String> = workspace.items.keys().cloned().collect();
    names.extend(["hex::DATA", "demo::outer::{closure#0}", "demo::LIMIT", "demo::none", "LIMIT", "main"].map(String::from));
    let mut spans: Vec<Option<(String, usize)>> = vec![None];
    for (file, text) in &files[1..] {
        for line in 0..text.lines().count() + 3 {
            spans.push(Some((file.to_string(), line)));
            spans.push(Some((format!("/abs/demo/{file}"), line)));
        }
    }
    spans.push(Some(("mod.rs".to_string(), 1)));
    spans.push(Some(("other.rs".to_string(), 1)));
    let mut found = 0;
    for name in &names {
        for span in &spans {
            let scan = crate::checks::find_scan(name, span.as_ref(), &workspace);
            assert_eq!(
                crate::checks::find_indexed(name, span.as_ref(), &workspace, index),
                scan,
                "{name} {span:?}"
            );
            // The first answer comes from the index, and the second answer from the kept answers.
            for _ in 0..2 {
                assert_eq!(
                    crate::checks::find_item_by(name, span.as_ref(), &workspace),
                    if crate::is_test_harness_main(name) { None } else { scan.clone() },
                    "{name} {span:?}"
                );
            }
            found += usize::from(scan.is_some());
        }
    }
    assert!(found > 100, "{found}");
    // A nested function is not an item. Its line gives the function around it.
    assert_eq!(
        crate::checks::find_item_by("x", Some(&("src/lib.rs".to_string(), 5)), &workspace).as_deref(),
        Some("demo::outer")
    );
    // A method is smaller than its `impl` block and has its own line range.
    assert_eq!(
        crate::checks::find_item_by("x", Some(&("src/b/mod.rs".to_string(), 7)), &workspace).as_deref(),
        Some("demo::b::S::get")
    );
    // The constant of the bench target: the name has no item, the span and the last name do.
    assert_eq!(
        crate::checks::find_item_by("hex::DATA", Some(&("benches/hex.rs".to_string(), 1)), &workspace),
        crate::checks::find_scan("hex::DATA", Some(&("benches/hex.rs".to_string(), 1)), &workspace)
    );
    // A file name that fits two files: the first path of the smallest items.
    assert_eq!(
        crate::checks::find_item_by("x", Some(&("mod.rs".to_string(), 1)), &workspace),
        crate::checks::find_scan("x", Some(&("mod.rs".to_string(), 1)), &workspace)
    );
    // A workspace with a different count of items does not use the old index.
    let mut changed = workspace.clone();
    let _ = changed.body_items();
    let item = changed.items.remove("demo::outer").expect("the outer function");
    assert!(changed.body_items().is_none());
    assert_eq!(
        crate::checks::find_item_by("x", Some(&("src/lib.rs".to_string(), 5)), &changed),
        None,
        "{}",
        item.path
    );
}

// Batch 7d, part 5.1 (design 38.10): a rename in a module with two files. A twin in a file that
// no checked unit reads gives no compiled body, so the key of the checked twin gets its name.
#[test]
fn a_rename_in_twin_module_files_maps_the_checked_twin() {
    let lib = "#[cfg(unix)]\n#[path = \"sys/unix.rs\"]\nmod sys;\n#[cfg(windows)]\n#[path = \"sys/windows.rs\"]\nmod sys;\npub fn page() -> usize {\n    sys::page_size()\n}\n";
    let files = |name: &str| {
        vec![
            ("Cargo.toml", MANIFEST.to_string()),
            ("src/lib.rs", lib.replace("page_size", name)),
            ("src/sys/unix.rs", format!("pub fn {name}() -> usize {{\n    4096\n}}\n")),
            ("src/sys/windows.rs", format!("pub fn {name}() -> usize {{\n    8192\n}}\n")),
        ]
    };
    let load = |name: &str| {
        let owned = files(name);
        let refs: Vec<(&str, &str)> = owned.iter().map(|(path, text)| (*path, text.as_str())).collect();
        load_files(&refs)
    };
    let ((_a, before), (_b, after)) = (load("page_size"), load("page_bytes"));
    assert!(
        before.items.contains_key("demo::sys#0::page_size") && before.items.contains_key("demo::sys#1::page_size"),
        "{:?}",
        before.items.keys().collect::<Vec<_>>()
    );
    let map = |pairs: &[(&str, &str)]| -> BTreeMap<String, String> { pairs.iter().map(|(old, new)| (old.to_string(), new.to_string())).collect() };
    let renames = map(&[
        ("demo::sys#0::page_size", "demo::sys#0::page_bytes"),
        ("demo::sys#1::page_size", "demo::sys#1::page_bytes"),
    ]);
    // With no list of the read files, each twin can give the body: the keys stay.
    assert_eq!(checks::body_renames(&renames, &before, &after, [None, None]), renames);
    let read: BTreeSet<String> = ["src/lib.rs", "src/sys/unix.rs"].iter().map(std::string::ToString::to_string).collect();
    assert_eq!(
        checks::body_renames(&renames, &before, &after, [Some(&read), Some(&read)]),
        map(&[
            ("demo::sys::page_size", "demo::sys::page_bytes"),
            ("demo::sys#1::page_size", "demo::sys#1::page_bytes")
        ])
    );
}

// Batch 8b (design 40): the exact map from each edit to the compiled code.

#[test]
fn a_body_range_finds_its_item_on_a_line_with_two_items() {
    // Design 40.2: the byte range replaces the search by lines.
    let src = "pub fn a() -> u32 { 1 } pub fn b() -> u32 { 2 }\n";
    let (_d, ws) = load(src);
    let start = src.find("pub fn b").unwrap();
    let found = |file: &str, range| checks::find_item_in(file, range, &ws, &mut checks::LineTables::default());
    assert_eq!(found("src/lib.rs", (start, src.len() - 1)).as_deref(), Some("demo::b"));
    assert_eq!(found("src/lib.rs", (0, 23)).as_deref(), Some("demo::a"));
    assert_eq!(found("src/other.rs", (0, 23)), None);
}

// Batch 8f (design 44): the symbol links.

#[test]
fn the_mir_map_parses_a_file_with_the_edition_of_its_package() {
    // Design 44, FIX 1: in a 2015 file, `async` is a name. The 2021 parse makes it a keyword,
    // and the node of `async + 5` is a different node.
    let text = "pub fn g(async: u32) -> u32 {\n    async + 5\n}\n";
    let start = text.find("async + 5").unwrap();
    let node = |edition: semilla_syntax::rs::Edition| {
        let mut ws = Workspace::default();
        ws.rust_files.insert("src/lib.rs".into(), text.into());
        ws.editions.insert("src/lib.rs".into(), edition);
        let mut map = mirmap::MirMap::new(&ws, &ws);
        map.node(1, &("src/lib.rs".to_string(), start, start + "async + 5".len()))
            .map(|node| node.text)
    };
    assert_eq!(node(semilla_syntax::rs::Edition::Edition2015).as_deref(), Some("async + 5"));
    assert_ne!(
        node(semilla_syntax::rs::Edition::Edition2015),
        node(semilla_syntax::rs::Edition::Edition2021)
    );
}

// rule+ R86.1-6
#[test]
fn a_second_look_up_of_a_place_in_the_mir_map_gives_the_first_result() {
    let text = "pub fn g(a: u32) -> u32 {\n    a + 5\n}\n";
    let mut ws = Workspace::default();
    ws.rust_files.insert("src/lib.rs".into(), text.into());
    let mut map = mirmap::MirMap::new(&ws, &ws);
    let start = text.find("a + 5").unwrap();
    let place = ("src/lib.rs".to_string(), start, start + "a + 5".len());
    let first = map.node(1, &place);
    assert_eq!(first.as_ref().map(|node| node.text.as_str()), Some("a + 5"));
    assert_eq!(map.node(1, &place), first);
}

// rule- R86.1-6
#[test]
fn a_second_look_up_of_a_bad_place_gives_no_node_too() {
    let text = "pub fn g(abc: u32) -> u32 {\n    abc + 5\n}\n";
    let mut ws = Workspace::default();
    ws.rust_files.insert("src/lib.rs".into(), text.into());
    let mut map = mirmap::MirMap::new(&ws, &ws);
    // A range that starts inside a name is a map error, also the second time.
    let start = text.find("bc + 5").unwrap();
    let place = ("src/lib.rs".to_string(), start, start + 2);
    assert_eq!(map.node(1, &place), None);
    assert_eq!(map.node(1, &place), None);
    // Another place is a new look-up.
    let good = text.find("abc + 5").unwrap();
    assert!(map.node(1, &("src/lib.rs".to_string(), good, good + 3)).is_some());
}
