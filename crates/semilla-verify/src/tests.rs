//! Tests of the verifier with fake oracles.

use std::collections::BTreeMap;

use semilla_core::{Category, ChangeSet, Claim, ClaimStatus, Compare, Fact, Group, GroupKind, Role, Step, Subgroup};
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

fn claim(id: &str, op: &str, at: Option<&str>, args: serde_json::Value) -> Claim {
    Claim {
        id: id.into(),
        op: op.into(),
        at: at.map(|a| a.parse().unwrap()),
        args: match args {
            serde_json::Value::Object(map) => map,
            _ => serde_json::Map::default(),
        },
    }
}

fn step(claims: Vec<Claim>) -> Step {
    // The tests of the compare results need a step with the compiled check (design 50).
    Step {
        index: 0,
        intent: "test".into(),
        claims,
        tree_before: "a".into(),
        tree_after: "b".into(),
        reasons: BTreeMap::default(),
        syntax_only: false,
        build_check: None,
        agent: semilla_core::AgentFacts::default(),
        tags: Vec::new(),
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

#[test]
fn new_claims_go_to_their_suggested_subgroup() {
    let mut set = ChangeSet {
        steps: vec![step(vec![
            claim("c1", "add-if", Some("demo::f/S0"), serde_json::json!({})),
            claim("c2", "rename", Some("demo::g"), serde_json::json!({"to": "h"})),
        ])],
        groups: vec![Group {
            id: "G1".into(),
            title: "t".into(),
            kind: GroupKind::Fix,
            why: String::new(),
            steps: vec![0],
        }],
        subgroups: vec![Subgroup {
            id: "G1:x".into(),
            group: "G1".into(),
            role: Role::Custom,
            title: "Mine".into(),
            why: String::new(),
            claims: vec!["c1".into()],
            edited: true,
            new_claims: Vec::new(),
        }],
        ..Default::default()
    };
    organize::place_new_claims(&mut set, "G1", &BTreeSet::default());
    assert_eq!(set.subgroups.len(), 2);
    assert_eq!(set.subgroups[0].claims, ["c1"], "the agent's subgroup stays the same");
    assert_eq!(set.subgroups[1].role, Role::Mechanical);
    assert_eq!(set.subgroups[1].new_claims, ["c2"]);
}

#[test]
fn the_claim_list_of_a_rejected_step_has_a_short_cause() {
    // Brief 5g, item 4: the first lines of a rejected step have the full text of a failed claim.
    // The claim list has only the status and the short cause.
    use semilla_core::ClaimResult;
    let result = |claim: &str, status: ClaimStatus| ClaimResult {
        build_code: None,
        claim: claim.into(),
        step: 0,
        status,
        category: None,
        effect: None,
        witness: None,
        hint: Some("the hint".into()),
        before: None,
        after: None,
        affected: Vec::new(),
        complete_calls: Vec::new(),
    };
    let report = semilla_core::StepReport {
        claims: vec![
        result(
            "c1",
            ClaimStatus::Refuted {
                reason:
                    "external calls outside the list of `calls`: `std::fs::write` in `demo::save` (calls to `core` and `alloc` are always allowed)"
                        .into(),
            },
        ),
        result(
            "c2",
            ClaimStatus::Refuted {
                reason: "implicit panic sites: division by zero in `demo::share`".into(),
            },
        ),
        result(
            "c3",
            ClaimStatus::Refuted {
                reason: "the test `demo::tests::t` does not call `demo::a::b`".into(),
            },
        ),
        result(
            "c4",
            ClaimStatus::Malformed {
                reason: "the entry `` of `calls` is not a path. Each entry is a path of full segments".into(),
            },
        ),
        result(
            "c5",
            ClaimStatus::Refuted {
                reason: "the MIR of `demo::f` is different (the first difference is in the block 2); split the step".into(),
            },
        ),
        result("c6", ClaimStatus::Verified { proof: "mir".into() }),
        result("c7", ClaimStatus::Empty),
        ],
        ..Default::default()
    };
    let short = views::text_report_with(std::slice::from_ref(&report), true);
    let lines: Vec<&str> = short.lines().skip(1).filter(|line| !line.is_empty()).collect();
    assert_eq!(
        lines,
        [
            "  ✗ c1 refuted: external calls outside the list of `calls`",
            "  ✗ c2 refuted: implicit panic sites",
            "  ✗ c3 refuted: the test `demo::tests::t` does not call `demo::a::b`",
            "  ✗ c4 malformed: the entry `` of `calls` is not a path",
            "  ✗ c5 refuted: the MIR of `demo::f` is different",
            "  ✓ c6 verified (mir)",
            "      hint: the hint",
            "  ✗ c7 empty",
        ]
    );
    // The usual report keeps the full text.
    let full = views::text_report(std::slice::from_ref(&report));
    assert!(
        full.contains("  ✗ c1 refuted: external calls outside the list of `calls`: `std::fs::write` in `demo::save`"),
        "{full}"
    );
    assert!(full.contains("  ✗ c7 empty: the claim explains no change"), "{full}");
}

#[test]
fn each_file_spotlight_text_fits_its_fact() {
    // Brief 5g, item 4: a mode change of a parsed `.rs` file had the text for Rust code that
    // Semilla does not parse.
    use crate::files::file_spotlight;
    let why = |file: &str, note: &str, content_changed: bool, parsed: bool| {
        file_spotlight(file, note, content_changed, parsed, file.as_bytes().ends_with(b".rs"), None, || false).unwrap_or_default()
    };
    let (mode, link, submodule) = ("a file mode", "a symbolic link", "a submodule");
    let (unparsed, manifest, list) = (
        "Rust code that Semilla does not parse",
        "a manifest whose keys Semilla cannot compare",
        "not on the allow list of files",
    );
    let texts = [mode, link, submodule, unparsed, manifest, list];
    // The file, the note, "the content changed", "the loader parses the file", the causes.
    let cases: [(&str, &str, bool, bool, &[&str]); 14] = [
        ("src/lib.rs", "mode 100644 → 100755", false, true, &[mode]),
        ("build.rs", "", true, false, &[unparsed]),
        ("build.rs", "mode 100644 → 100755", false, false, &[mode]),
        ("build.rs", "mode 100644 → 100755", true, false, &[mode, unparsed]),
        ("src/gen.rs", "new symbolic link", true, false, &[link, unparsed]),
        ("run.sh", "mode 100644 → 100755", false, false, &[mode]),
        ("run.sh", "mode 100644 → 100755", true, false, &[mode, list]),
        ("run.sh", "", true, false, &[list]),
        ("logo.bin", "binary file changed", true, false, &[list]),
        ("README.md", "mode 100755 → 100644", false, false, &[mode]),
        ("vendor/lib", "new submodule", true, false, &[submodule, list]),
        ("docs/link.md", "symbolic link changed", true, false, &[link]),
        ("Cargo.toml", "", true, false, &[manifest]),
        ("Cargo.toml", "new symbolic link", true, false, &[link, manifest]),
    ];
    for (file, note, content_changed, parsed, causes) in cases {
        let text = why(file, note, content_changed, parsed);
        for cause in texts {
            assert_eq!(text.contains(cause), causes.contains(&cause), "{file} ({note}): `{cause}` in `{text}`");
        }
    }
    // A file on the allow list with no special note: no spotlight, but for a doc include.
    assert_eq!(file_spotlight("README.md", "", true, false, false, None, || false), None);
    assert!(
        file_spotlight("README.md", "", true, false, false, None, || true).is_some_and(|text| text.starts_with("a doc attribute includes this file"))
    );
    // A Rust file never goes without a text.
    assert!(file_spotlight("src/lib.rs", "", true, true, true, None, || false).is_some());
}

#[test]
fn no_io_decides_by_the_crate_that_defines_the_function() {
    use crate::scope::{Io, io_class};
    // `core` and `alloc`: no I/O. The printed path of a re-export does not count.
    assert_eq!(io_class("core", "core::iter::traits::iterator::Iterator::sum"), Io::No);
    assert_eq!(io_class("alloc", "alloc::fmt::format"), Io::No);
    // `std`: an allow list of modules. Each `std` path of the name must be in the list.
    assert_eq!(io_class("std", "std::collections::hash::map::HashMap::<K, V>::new"), Io::No);
    assert_eq!(io_class("std", "std::fs::write"), Io::Yes);
    assert_eq!(io_class("std", "std::io::stdio::_print"), Io::Yes);
    assert_eq!(io_class("std", "std::time::Instant::now"), Io::Yes);
    assert_eq!(io_class("std", "std::collectionsx::f"), Io::Yes, "a full segment");
    assert_eq!(io_class("std", "<std::fs::File as core::fmt::Debug>::fmt"), Io::Yes);
    assert_eq!(
        io_class("std", "<std::collections::hash::map::HashMap<K, V> as std::io::Write>::write"),
        Io::Yes,
        "each path counts"
    );
    // Each other crate: not examined.
    assert_eq!(io_class("serde_json", "serde_json::ser::to_string"), Io::NotExamined);
}

#[test]
fn the_mir_asserts_are_panic_sites() {
    let text = "fn _(_1: u64, _2: u64) -> u64 {\n    bb0: {\n        assert(!move _3, division_by_zero(_1)) -> [success: bb1, unwind continue];\n    }\n    bb1: {\n        assert(move _4, bounds_check(len: _5, index: _6)) -> [success: bb2, unwind continue];\n        assert(!move _7, overflow Add(_1, _2)) -> [success: bb3, unwind continue];\n    }\n}";
    assert_eq!(assert_sites(text), ["division by zero", "bounds check", "overflow"]);
    // B3 (trial 3, D6): the zero check of a division by a constant that is not zero never fails.
    let by_100 = "fn _(_1: u64) -> u64 {\n    let _7: bool;\n    bb1: {\n        _7 = Eq(const u64 = 100, const u64 = 0);\n        assert(!_7, division_by_zero(_1)) -> [success: bb2, unwind continue];\n    }\n}";
    assert_eq!(assert_sites(by_100), [] as [std::string::String; 0]);
    let by_zero = by_100.replace("const u64 = 100", "const u64 = 0");
    assert_eq!(assert_sites(&by_zero), ["division by zero"]);
    // `x / -1` on `i64`: the zero check never fails, the overflow check stays.
    let by_minus_one = "fn _(_1: i64) -> i64 {\n    bb1: {\n        _3 = Eq(const i64 = -1, const i64 = 0);\n        assert(!_3, division_by_zero(_1)) -> [success: bb2, unwind continue];\n    }\n    bb2: {\n        _4 = Eq(const i64 = -1, const i64 = -1);\n        _5 = Eq(_1, const i64 = -9223372036854775808);\n        _6 = BitAnd(move _4, move _5);\n        assert(!move _6, overflow Div(_1, const i64 = -1)) -> [success: bb3, unwind continue];\n    }\n}";
    assert_eq!(assert_sites(by_minus_one), ["overflow"]);
}

const PAIR_BEFORE: &str = "pub fn scale(v: &[u32], k: u32) -> Vec<u32> {\n    let out: Vec<u32> = v.iter().map(|x| x * k).collect();\n    out\n}\n\npub fn twice(v: &[u32]) -> Vec<u32> {\n    scale(v, 2)\n}\n";

#[test]
fn similarity_ignores_the_item_name() {
    let (_d1, old) = load(PAIR_BEFORE);
    let (_d2, new) =
        load("pub fn multiply(v: &[u32], k: u32) -> Vec<u32> {\n    let out: Vec<u32> = v.iter().map(|x| x * k).collect();\n    out\n}\n");
    let score = hints::similarity(&old.items["demo::scale"], &new.items["demo::multiply"]);
    assert!((score - 1.0).abs() < 1e-9, "{score}");
    let (_d3, other) = load("pub fn unrelated(a: &str) -> bool {\n    a.is_empty() || a.starts_with('#')\n}\n");
    assert!(hints::similarity(&old.items["demo::scale"], &other.items["demo::unrelated"]) < PAIR_THRESHOLD);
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
fn a_const_is_not_a_free_variable_of_a_condition() {
    let src = "pub const LIMIT: u64 = 50_000;\npub fn over(a: u64) -> bool {\n    if a > LIMIT {\n        return true;\n    }\n    false\n}\n";
    let (_d, ws) = load(src);
    assert_eq!(checks_const(&ws, "a > LIMIT"), "a > 50_000");
}

#[test]
fn the_type_map_has_the_fields_of_a_struct_parameter() {
    // B3 (trial 3, D7): the SMT check needs the width of `account.cents`.
    let src = "pub struct Account {\n    pub cents: u64,\n    pub id: u32,\n}\npub fn over(account: &mut Account, cost: u64) -> bool {\n    cost > account.cents + 100\n}\n";
    let (_d, ws) = load(src);
    let types = checks::local_types(&ws, "demo::over");
    assert_eq!(types.get("account . cents").map(String::as_str), Some("u64"), "{types:?}");
    assert_eq!(types.get("account . id").map(String::as_str), Some("u32"), "{types:?}");
}

fn checks_const(ws: &Workspace, text: &str) -> String {
    checks::const_values_for_tests(ws, text)
}

#[test]
fn each_twin_under_cfg_has_its_own_item_and_its_own_status() {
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
    assert!(index.changed("demo::cut#0") && !index.changed("demo::cut#1"));
    // The MIR name is the name of the two twins: a twin that is not equal wins.
    assert!(index.changed("demo::cut"));
    let swapped = vec![bodies[1].clone(), bodies[0].clone()];
    let index = checks::BodyIndex::new(&swapped, &ws, &ws);
    assert!(index.changed("demo::cut") && index.changed("demo::cut#0") && !index.changed("demo::cut#1"));
}

#[test]
fn the_final_assertion_finds_a_changed_body_with_no_owner() {
    // Invariant I1, checked on a result that a defect in the verifier could make.
    let (_d, ws) = load("pub fn g() -> u32 {\n    1\n}\n");
    let step = step(vec![]);
    let bodies = vec![BodyComparison {
        calls: Vec::new(),
        graphs: Vec::new(),
        name: "demo::g".into(),
        span: None,
        status: different(false),
        config: Vec::new(),
        differs_in: Vec::new(),
        equal_in: Vec::new(),
        stopped: Vec::new(),
        range: None,
        places: Vec::new(),
        names: Vec::new(),
        elements: None,
    }];
    let index = checks::BodyIndex::new(&bodies, &ws, &ws);
    let none = BTreeSet::new();
    let maps = semilla_syntax::BodyMaps::default();
    let input = owners::Input {
        maps: &maps,
        step: &step,
        edits: &[],
        owners: &[],
        fact_of: &[],
        bodies: &bodies,
        body_index: &index,
        before: &ws,
        after: &ws,
        identity_owned: &none,
        identity_derived: &none,
        rename_targets: &none,
        identity_claim: None,
        identity_pairs: &[],
        callees: None,
        defs: &Default::default(),
        renames: &BTreeMap::new(),
        expansions: &[],
    };
    let mut report = StepReport::default();
    assert_eq!(owners::check(&input, &report), ["demo::g"]);
    // A fact that does not list the body is not an owner.
    report.facts.push(semilla_core::Fact {
        id: "f1".into(),
        part: "visibility".into(),
        category: Category::Visibility,
        compare: Compare::CodeEqual,
        ..Default::default()
    });
    assert_eq!(owners::check(&input, &report), ["demo::g"]);
    report.facts[0].affected = vec!["demo::g".into()];
    assert_eq!(owners::check(&input, &report), [] as [std::string::String; 0]);
    // The assignment always gives an owner.
    let mut report = StepReport::default();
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
        differs_in: Vec::new(),
        equal_in: Vec::new(),
        stopped: Vec::new(),
        range: None,
        places: Vec::new(),
        names: Vec::new(),
        elements: None,
    }
}

#[test]
fn the_mir_text_gives_the_casts_and_the_layouts() {
    let text = "    _3 = discriminant(_2) cast of k::Kind values [k::Kind::Large = 1, k::Kind::Small = 0];\n    _4 = discriminant((*_1)) of k::Other values [k::Other::A = 0];\n    _5 = const k::Pair = [01] align 8 Not layout {layout-of k::Pair: k::Pair (a, b) LayoutShape { .. }; layout-of k::Wrap<u32>: k::Wrap (0) LayoutShape { .. }};\n    _6 = f(_1) reads the values of k::Third [k::Third::X = 0] -> [return: bb1, unwind continue];\n";
    assert_eq!(crate::discriminant_casts(text), ["k::Kind"]);
    assert_eq!(crate::layout_types(text), ["k::Kind", "k::Other", "k::Pair", "k::Third", "k::Wrap"]);
    assert!(crate::discriminant_casts("_3 = discriminant(_2);").is_empty() && crate::layout_types("_3 = discriminant(_2);").is_empty());
}

// R76.1-1: a cut list of a fact names the command of the fact, also in a line of equal facts.
// Two facts whose lines differ only in the number of the command fold into one line (design
// 38.1), and the line names the first fact. The negative case: two facts with different
// lists do not fold, and each one names its own command.
// rule+ R76.1-1
// rule- R76.1-1
#[test]
fn equal_facts_fold_and_the_command_of_the_line_names_the_first_fact() {
    let bodies: Vec<String> = (0..21).map(|index| format!("demo::body_{index:02}")).collect();
    let fact = |id: &str, at: &str, affected: &[String]| semilla_core::Fact {
        id: id.into(),
        part: "edit".into(),
        description: "changed literal `1` → `2`".into(),
        status: "derived".into(),
        category: Category::Semantics,
        compare: Compare::CodeDifferent,
        affected: affected.to_vec(),
        at: Some(semilla_core::Anchor::item(at)),
        ..Default::default()
    };
    let report = StepReport {
        step: 3,
        facts: vec![fact("f1", "demo::a", &bodies), fact("f2", "demo::b", &bodies)],
        ..Default::default()
    };
    let text = crate::views::text_report_with(std::slice::from_ref(&report), false);
    assert!(
        text.contains("◆ f1 derived: changed literal `1` → `2` [semantics · code different] × 2 (also f2)"),
        "{text}"
    );
    assert!(
        text.contains("      affected bodies: 21 bodies of the crate `demo` (`semilla expand --step 3` shows the names)\n"),
        "{text}"
    );
    let mut other = bodies.clone();
    other[20] = "demo::body_99".into();
    let report = StepReport {
        step: 3,
        facts: vec![fact("f1", "demo::a", &bodies), fact("f2", "demo::b", &other)],
        ..Default::default()
    };
    let text = crate::views::text_report_with(std::slice::from_ref(&report), false);
    assert!(
        !text.contains("(also f2)") && text.contains("`semilla expand --step 3` shows the names"),
        "{text}"
    );
}

// R76.1-1 with R71.1-2: a long line that two facts have shows one time, also when the numbers
// of the two facts have a different length: the compare reads the line before its cut (the
// command of each fact has its own length, so the cut is at another place). The negative case:
// two different long lines stay apart.
// rule+ R76.1-1
// rule- R76.1-1
#[test]
fn a_cut_line_of_two_facts_shows_one_time_for_numbers_of_each_length() {
    let names: Vec<String> = (0..80).map(|n| format!("`shop::item_{n}`")).collect();
    let fact = |id: &str, text: &str| semilla_core::Fact {
        id: id.into(),
        part: "edit".into(),
        description: text.into(),
        status: "derived".into(),
        category: Category::Semantics,
        compare: Compare::CodeDifferent,
        at: Some(semilla_core::Anchor::item(format!("shop::{id}"))),
        ..Default::default()
    };
    let report = |second: &str| {
        let mut flow = semilla_core::report::FlowReport::default();
        flow.facts.insert("f9".into(), vec![format!("~ call of {}", names.join(", "))]);
        flow.facts.insert("f10".into(), vec![format!("~ call of {}", second)]);
        StepReport {
            facts: vec![fact("f9", "changed literal `1` → `2`"), fact("f10", "changed literal `3` → `4`")],
            flow: Some(flow),
            ..Default::default()
        }
    };
    let text = crate::views::text_report_with(&[report(&names.join(", "))], false);
    assert!(
        text.contains("; `semilla expand --step 0` shows the full line)")
            && text.contains(" (the same line for f10)\n")
            && text.contains("      control flow: the same line as f9\n"),
        "{text}"
    );
    assert!(text.lines().all(|line| line.chars().count() <= crate::views::LINE_MAX + 30), "{text}");
    let text = crate::views::text_report_with(&[report(&names[1..].join(", "))], false);
    assert!(
        !text.contains("the same line") && text.contains("`semilla expand --step 0` shows the full line"),
        "{text}"
    );
}

#[test]
fn the_text_output_shows_the_scope_of_a_long_list() {
    // Batch 5x, part E (before: brief 5h, C6): the `step` output shows a list of more than 8
    // bodies as a count and the scope. `semilla expand --step 0` shows each name (R76.1-1).
    let bodies: Vec<String> = (0..21).map(|index| format!("demo::body_{index:02}")).collect();
    let fact = semilla_core::Fact {
        id: "f1".into(),
        part: "type".into(),
        description: "type of `demo::Cart::total` changed: u32 → u64".into(),
        status: "derived".into(),
        category: Category::Declaration,
        compare: Compare::CodeDifferent,
        affected: bodies.clone(),
        equal_sites: bodies[..8].to_vec(),
        ..Default::default()
    };
    let mut report = StepReport {
        facts: vec![fact],
        ..Default::default()
    };
    let text = crate::views::text_report_with(std::slice::from_ref(&report), false);
    assert!(
        text.contains("      affected bodies: 21 bodies of the crate `demo` (`semilla expand --step 0` shows the names)\n"),
        "{text}"
    );
    // A list of 8 bodies shows each name.
    assert!(
        text.contains(&format!(
            "      bodies with a changed call site and equal compiled code: {}\n",
            bodies[..8].join(", ")
        )),
        "{text}"
    );
    assert!(!text.contains("demo::body_08"), "{text}");
    let verbose = crate::views::text_report(std::slice::from_ref(&report));
    assert!(verbose.contains(&format!("      affected bodies: {}\n", bodies.join(", "))), "{verbose}");
    // Two crates: the scope names each crate with its count.
    report.facts[0].affected.push("<other::T as demo::Show>::show".into());
    let text = crate::views::text_report_with(std::slice::from_ref(&report), false);
    assert!(
        text.contains("      affected bodies: 22 bodies of 2 crates: `demo` (21), `other` (1) ("),
        "{text}"
    );
}

/// A fact for a test of the text output.
fn shown_fact(id: &str, file: &str, description: &str, category: Category, compare: Compare) -> semilla_core::Fact {
    semilla_core::Fact {
        id: id.into(),
        file: Some(file.into()),
        part: format!("{file}:{id}"),
        description: description.into(),
        status: "derived".into(),
        category,
        compare,
        ..Default::default()
    }
}

#[test]
fn the_text_output_shows_a_manifest_diff_and_an_equal_spotlight_text_one_time() {
    // Design 37.13: three manifest facts of one file have the same diff and the same long
    // "build input" text. The diff shows one time, after the last fact. The text shows one
    // time, with the fact numbers. Each fact keeps its line and its reason key.
    let input = "a build input: the MIR of 7 bodies changed with no edit of their text, and this change can reach their crates. The bodies have one of these causes: `one`, `two`";
    let mut facts: Vec<semilla_core::Fact> = [
        ("f2", "a new dependency; "),
        ("f3", ""),
        ("f4", "a package setting that changes the build; "),
    ]
    .iter()
    .map(|(id, kind)| {
        let mut fact = shown_fact(
            id,
            "Cargo.toml",
            &format!("Cargo.toml: key {id} changed"),
            Category::Manifest,
            Compare::CodeDifferent,
        );
        fact.spotlight = true;
        fact.spotlight_why = Some(format!("{kind}{input}"));
        fact.content = Some("@@ line 1 @@\n- old\n+ new".into());
        fact.build_code_change = true;
        fact.affected = (0..7).map(|index| format!("demo::long_module_name::body_{index}")).collect();
        fact
    })
    .collect();
    facts.insert(
        0,
        shown_fact(
            "f1",
            "src/lib.rs",
            "changed literal `1` → `2` at `demo::f/S0`",
            Category::Semantics,
            Compare::CodeDifferent,
        ),
    );
    let report = StepReport { facts, ..Default::default() };
    let text = crate::views::text_report_with(std::slice::from_ref(&report), false);
    assert_eq!(text.matches("- old").count(), 1, "{text}");
    assert!(
        text.contains("      diff of `Cargo.toml` (one time, for f2 to f4):\n        @@ line 1 @@\n        - old\n        + new\n"),
        "{text}"
    );
    assert_eq!(text.matches("The bodies have one of these causes").count(), 1, "{text}");
    assert!(
        text.contains(&format!(
            "      ! spotlight: a new dependency; {input} (the same text for f2 to f4); it needs a reason: --reason 'Cargo.toml:f2=…'\n"
        )),
        "{text}"
    );
    assert!(
        text.contains("      ! spotlight: a build input: the same text as f2; it needs a reason: --reason 'Cargo.toml:f3=…'\n"),
        "{text}"
    );
    assert!(text.contains("      ! spotlight: a package setting that changes the build; a build input: the same text as f2; it needs a reason: --reason 'Cargo.toml:f4=…'\n"), "{text}");
    // A long list of bodies that is equal for the facts shows one time.
    assert!(text.contains("demo::long_module_name::body_6 (the same list for f2 to f4)\n"), "{text}");
    assert_eq!(text.matches("      affected bodies: the same list as f2\n").count(), 2, "{text}");
    for id in ["f1", "f2", "f3", "f4"] {
        assert_eq!(text.matches(&format!("  ◆ {id} derived: ")).count(), 1, "{text}");
    }
    // The build code line names the manifest facts. The facts are below the code fact.
    assert!(
        text.contains(&format!(
            "  ! {}\n      `Cargo.toml`: the manifest facts f2 to f4 below, with the diff of the file\n  other facts, filled in by Semilla:\n  ◆ f1 ",
            semilla_core::report::BUILD_CODE_SECTION
        )),
        "{text}"
    );
    // A short text that is equal for two facts shows at each fact.
    let mut short = report.clone();
    for fact in &mut short.facts[1..] {
        fact.spotlight_why = Some("a new dependency".into());
    }
    let text = crate::views::text_report_with(std::slice::from_ref(&short), false);
    assert_eq!(text.matches("! spotlight: a new dependency; it needs a reason").count(), 3, "{text}");
}

#[test]
fn the_text_output_merges_equal_facts_and_keeps_each_number_and_place() {
    // Design 37.16: facts with the same text, category, and compare result are one line with
    // the count, the numbers, and the places. A different compare result keeps its own line.
    let same = "changed `use` line: `use a::b;` → `use a::c;`";
    let mut facts = vec![
        shown_fact("f1", "src/one.rs", same, Category::Import, Compare::CodeEqual),
        shown_fact("f2", "src/lib.rs", "removed `demo::gone`", Category::Removed, Compare::CodeDifferent),
        shown_fact("f3", "src/two.rs", same, Category::Import, Compare::CodeEqual),
        shown_fact("f4", "src/three.rs", same, Category::Import, Compare::CodeDifferent),
        shown_fact("f5", "src/four.rs", same, Category::Import, Compare::CodeEqual),
    ];
    let report = StepReport {
        facts: facts.clone(),
        ..Default::default()
    };
    let text = crate::views::text_report_with(std::slice::from_ref(&report), false);
    assert!(
        text.contains(&format!(
            "  ◆ f1 derived: {same} [import · code equal] × 3 (also f3, f5)\n      places: src/one.rs, src/two.rs, src/four.rs\n"
        )),
        "{text}"
    );
    assert!(text.contains(&format!("  ◆ f4 derived: {same} [import · code different]\n")), "{text}");
    assert_eq!(text.matches("  ◆ ").count(), 3, "{text}");
    // A fact with a different line below it (a spotlight with its own key) keeps its own line.
    facts[2].spotlight = true;
    facts[2].spotlight_why = Some("a new attribute".into());
    let report = StepReport { facts, ..Default::default() };
    let text = crate::views::text_report_with(std::slice::from_ref(&report), false);
    assert!(
        text.contains(&format!("  ◆ f1 derived: {same} [import · code equal] × 2 (also f5)\n")),
        "{text}"
    );
    assert!(
        text.contains(&format!(
            "  ◆ f3 derived: {same} [import · code equal]\n      ! spotlight: a new attribute; it needs a reason: --reason 'src/two.rs:f3=…'\n"
        )),
        "{text}"
    );
}

#[test]
fn the_text_output_puts_the_body_edits_with_different_code_first() {
    // Design 37.18: the order of the facts. Each fact keeps its number.
    let facts = vec![
        shown_fact(
            "f1",
            "Cargo.toml",
            "Cargo.toml: package.version \"1\" → \"2\"",
            Category::Manifest,
            Compare::NoCode,
        ),
        shown_fact("f2", "README.md", "README.md: changed", Category::File, Compare::NoCode),
        shown_fact("f3", "src/lib.rs", "renamed `demo::a` → `demo::b`", Category::Rename, Compare::CodeEqual),
        shown_fact("f4", "src/lib.rs", "added `demo::new`", Category::Added, Compare::CodeDifferent),
        shown_fact("f5", "src/lib.rs", "changed docs of `demo::b`", Category::Docs, Compare::NoCode),
        shown_fact(
            "f6",
            "src/lib.rs",
            "changed literal `1` → `2` at `demo::f/S0`",
            Category::Semantics,
            Compare::CodeDifferent,
        ),
        shown_fact(
            "f7",
            "src/lib.rs",
            "changed literal `3` → `3u8` at `demo::g/S0`",
            Category::Semantics,
            Compare::CodeEqual,
        ),
        shown_fact(
            "f8",
            "src/lib.rs",
            "added statement `x += 1;` at `demo::f/S1`",
            Category::Semantics,
            Compare::CodeDifferent,
        ),
    ];
    let report = StepReport { facts, ..Default::default() };
    let text = crate::views::text_report_with(std::slice::from_ref(&report), false);
    let ids: Vec<&str> = text
        .lines()
        .filter_map(|line| line.strip_prefix("  ◆ "))
        .map(|line| line.split(' ').next().unwrap())
        .collect();
    // Design 54.6: the groups of 48.3 come first (new and removed items, then the others). The
    // order in one group does not change: the body edits with different code are first.
    assert_eq!(ids, ["f4", "f6", "f8", "f3", "f7", "f1", "f2", "f5"], "{text}");
    assert!(
        text.contains("  new and removed items, filled in by Semilla:\n  ◆ f4 ") && text.contains("  other facts, filled in by Semilla:\n  ◆ f6 "),
        "{text}"
    );
}

/// The source of the opaque input tests (batch 5l).
const OPAQUE_SRC: &str = "#[cfg(debug_assertions)]
pub fn strict() -> bool { true }
#[cfg(not(debug_assertions))]
pub fn strict() -> bool { false }
pub fn wide() -> bool { #[cfg(target_pointer_width = \"64\")] { return true; } false }
pub fn plain() -> bool { true }
pub fn outer() -> bool { strict() }
#[cfg(unix)]
pub type Word = u64;
pub fn word() -> Word { 0 }
pub struct Pad { pub a: u8, #[cfg(unix)] pub b: u64 }
pub struct Wrap(pub Pad);
pub struct Tool;
#[cfg(test)]
impl Tool { pub fn probe(&self) -> bool { true } }
pub struct Lock;
#[cfg(unix)]
impl Drop for Lock { fn drop(&mut self) {} }
pub const DEEP: u64 = { let v = 1; #[cfg(unix)] let v = 2; v };
pub struct Bits<const N: usize = { usize::BITS as usize }>;
pub struct Byte<const N: usize = 8>;
pub fn helper() -> bool { true }
pub fn user() -> bool { plain() }
#[cfg(test)]
mod tests {
    pub fn check() -> bool { super::helper() }
    #[test]
    fn t() { assert!(check()); }
}
";

// rule+ R65.3-6
// rule- R65.3-6
#[test]
fn an_impl_under_cfg_of_a_trait_of_another_crate_makes_its_type_opaque() {
    // `==` calls `PartialEq::eq` with no name in the text. Before batch 10n, a name list of
    // silent traits decided the rule, and it had no `PartialEq`: the body kept its proof.
    let src = "pub struct P(pub u32);\n\n#[cfg(feature = \"loose\")]\nimpl PartialEq for P {\n    fn eq(&self, other: &P) -> bool { self.0 <= other.0 }\n}\n\n#[cfg(not(feature = \"loose\"))]\nimpl PartialEq for P {\n    fn eq(&self, other: &P) -> bool { self.0 == other.0 }\n}\n\npub trait Near { fn near(&self, other: &P) -> bool; }\n\n#[cfg(feature = \"loose\")]\nimpl Near for u32 {\n    fn near(&self, other: &P) -> bool { *self <= other.0 }\n}\n\npub fn same(a: &P, b: &P) -> bool { a == b }\n\npub fn other(a: u32) -> u32 { a + 1 }\n";
    let (_d0, before) = load(src);
    let (_d1, after) = load(&src.replace("{ a == b }", "{ b == a }").replace("{ a + 1 }", "{ 1 + a }"));
    let opaque = crate::opaque::Opaque::new(&before, &after);
    let body = |name: &str, status: BodyStatus| BodyComparison {
        calls: Vec::new(),
        graphs: Vec::new(),
        name: name.to_string(),
        span: None,
        status,
        config: Vec::new(),
        differs_in: Vec::new(),
        equal_in: Vec::new(),
        stopped: Vec::new(),
        range: None,
        places: Vec::new(),
        names: Vec::new(),
        elements: None,
    };
    let mut bodies = vec![body("demo::same", equal("n2")), body("demo::other", equal("n2"))];
    opaque.apply(&mut bodies, &BTreeMap::new());
    assert_eq!(bodies[0].status, different(true), "{:?}", bodies[0].config);
    // The negative case: an `impl` under `cfg` of a trait of the workspace (`Near`) has each use
    // of its methods in the text; a body that does not name `near` keeps its proof.
    assert_eq!(bodies[1].status, equal("n2"), "{:?}", bodies[1].config);
}

#[test]
fn the_items_of_the_build_configuration_are_opaque_inputs() {
    let (_d0, before) = load(OPAQUE_SRC);
    let (_d1, after) = load(&OPAQUE_SRC.replace(
        "pub fn user() -> bool { plain() }",
        "pub fn user() -> bool { strict() && wide() && plain() }",
    ));
    let opaque = crate::opaque::Opaque::new(&before, &after);
    let callee = |name: &str| opaque.callee(true, name, None, &[]);
    // A callee: free only with no attribute above it, with a text that passes the source rule,
    // and with no name of the build configuration in its text.
    assert!(!callee("demo::plain") && !callee("demo::helper"));
    assert!(callee("demo::wide"), "a `cfg` attribute on a statement");
    // The call of `strict` stays a node (batch 5o, A3): the two definitions have the same
    // signature, and no other item can get the name.
    assert!(!callee("demo::outer"), "a call of a function under `cfg` with one signature");
    assert!(callee("demo::word"), "an alias under `cfg` in the signature");
    assert!(callee("demo::strict"), "two definitions: the name has no item");
    assert!(callee("demo::not_in_the_tree"), "the default is opaque");
    assert!(callee("demo::tests::check"), "a module under `cfg`");
    // A type: opaque with a field or a trait `impl` under `cfg`, also inside a different type.
    // An inherent `impl` under `cfg` makes only its members opaque.
    let layout = |name: &str| opaque.layout(&[name.to_string()]);
    // `Pad` is in the hold set (batch 5o): a move of the value is free, a read of its layout
    // is not.
    assert!(!layout("demo::Pad") && layout("touch demo::Pad") && layout("demo::Wrap") && layout("demo::Lock") && layout("?"));
    assert!(!layout("demo::Tool") && !layout("std::string::String"));
    // A type of a crate outside the workspace (P10): the verifier cannot read its definition.
    assert!(layout("foreign dep::Tag") && layout("foreign dep::Wrap<u8>"));
    assert!(opaque.callee(true, "demo::plain", None, &["demo::Wrap".to_string()]));
    assert!(!opaque.callee(true, "demo::plain", None, &["demo::Pad".to_string()]));

    // A body with a text edit: a hard name stops the proof. Each new use is in the list.
    let body = |name: &str, status: BodyStatus| BodyComparison {
        calls: Vec::new(),
        graphs: Vec::new(),
        name: name.to_string(),
        span: None,
        status,
        config: Vec::new(),
        differs_in: Vec::new(),
        equal_in: Vec::new(),
        stopped: Vec::new(),
        range: None,
        places: Vec::new(),
        names: Vec::new(),
        elements: None,
    };
    // The call of `strict` is a node (batch 5o, A3): the driver gives the item under `cfg`,
    // and the new call makes the MIR different.
    opaque.note(true, "demo::user", None, &["cfg demo::strict".to_string()]);
    let mut bodies = vec![
        body("demo::user", different(false)),
        body("demo::outer", equal("n0")),
        body("demo::helper", equal("n0")),
    ];
    opaque.apply(&mut bodies, &BTreeMap::new());
    assert_eq!(bodies[0].status, different(false));
    assert_eq!(
        bodies[0].config,
        vec![
            "`wide` (`#[cfg(target_pointer_width=\"64\")]`)".to_string(),
            "`strict` (2 definitions, one under `#[cfg(not(debug_assertions))]`)".to_string()
        ]
    );
    // No text edit: the status stays.
    assert_eq!(bodies[1].status, equal("n0"));
    assert_eq!(bodies[2].status, equal("n0"));

    // A use in code with no change: no proof, and no entry for the spotlight. The module
    // `tests` under `#[cfg(test)]` does not stop a body outside it.
    // The call of `strict` stays a node, so an edit in a different part keeps the proof.
    let (_d2, after) = load(
        &OPAQUE_SRC
            .replace("pub fn outer() -> bool { strict() }", "pub fn outer() -> bool { strict() || false }")
            .replace("pub fn helper() -> bool { true }", "pub fn helper() -> bool { !false }")
            .replace("pub fn word() -> Word { 0 }", "pub fn word() -> Word { 0 + 0 }"),
    );
    let opaque = crate::opaque::Opaque::new(&before, &after);
    let mut bodies = vec![
        body("demo::outer", equal("n2")),
        body("demo::helper", equal("n2")),
        body("demo::tests::check", equal("n0")),
        body("demo::word", equal("n2")),
    ];
    opaque.apply(&mut bodies, &BTreeMap::new());
    assert_eq!(bodies[0].status, equal("n2"));
    assert!(bodies[0].config.is_empty(), "{:?}", bodies[0].config);
    assert_eq!(bodies[1].status, equal("n2"));
    assert_eq!(bodies[2].status, equal("n0"));
    assert_eq!(bodies[3].status, different(true));
    assert!(bodies[3].config.is_empty(), "{:?}", bodies[3].config);

    // A constant with a `cfg` attribute in its initializer, and a member of an `impl` under
    // `cfg`: a body that names one gets no proof.
    let (_d3, after) = load(&OPAQUE_SRC.replace("pub fn user() -> bool { plain() }", "pub fn user() -> bool { DEEP == 1 && Tool.probe() }"));
    let opaque = crate::opaque::Opaque::new(&before, &after);
    let mut bodies = vec![body("demo::user", equal("n2"))];
    opaque.apply(&mut bodies, &BTreeMap::new());
    assert_eq!(bodies[0].status, different(true));
    assert_eq!(
        bodies[0].config,
        vec![
            "`DEEP` (`#[cfg(unix)]`)".to_string(),
            "`probe` (an `impl` under `#[cfg(test)]`)".to_string()
        ]
    );

    // The default of a `const` parameter is free only if it is a literal.
    assert!(layout("demo::Bits") && !layout("demo::Byte"));
    let (_d4, after) = load(&OPAQUE_SRC.replace(
        "pub fn user() -> bool { plain() }",
        "pub fn user() -> bool { let _ = (Bits::<64>, Byte::<8>); plain() }",
    ));
    let (_d5, last) = load(&OPAQUE_SRC.replace(
        "pub fn user() -> bool { plain() }",
        "pub fn user() -> bool { let _ = (<Bits>::default(), <Byte>::default()); plain() }",
    ));
    let opaque = crate::opaque::Opaque::new(&after, &last);
    let mut bodies = vec![body("demo::user", equal("n0"))];
    opaque.apply(&mut bodies, &BTreeMap::new());
    assert_eq!(bodies[0].status, different(true));
}

/// The source of the exact rule tests (batch 5o).
const EXACT_SRC: &str = "mod block {
    #[cfg(unix)]
    mod default { pub fn make() -> u64 { 1 } }
    #[cfg(not(unix))]
    mod default { pub fn make() -> u64 { 2 } }
    pub fn pick() -> u64 { default::make() }
    pub fn fresh() -> u64 { Default::default() }
}
pub fn outside() -> u64 { Default::default() }
pub struct Tool;
#[cfg(test)]
impl Tool { pub fn probe(&self) -> bool { true } }
pub struct Other;
impl Other { pub fn probe(&self) -> bool { false } }
pub fn with_tool(t: &Tool) -> bool { t.probe() }
pub fn with_other(o: &Other) -> bool { o.probe() }
#[cfg(unix)]
pub fn strict() -> bool { true }
#[cfg(not(unix))]
pub fn strict() -> bool { false }
pub fn guarded() -> u64 { if !strict() { return 0; } 1 }
#[cfg(unix)]
pub fn lim() -> u64 { 1 }
#[cfg(not(unix))]
pub fn lim() -> u32 { 1 }
pub fn limited() -> bool { lim() == 1 }
#[cfg_attr(unix, inline)]
pub fn quick() -> bool { true }
#[cfg_attr(unix, repr(C))]
pub struct Raw { pub a: u8 }
#[cfg_attr(feature = \"hash\", derive(Hash))]
pub struct Heap(pub Vec<u8>);
pub fn heap_len(h: &Heap) -> usize { h.0.len() }
pub fn heap_text(h: &Heap) -> usize { h.hash(&mut Fresh); 0 }
pub fn no_heap() -> usize { serialize() }
pub fn serialize() -> usize { 0 }
pub struct Builder<'a> { pub alpha: &'a u8, #[cfg(unix)] pub extra: u64 }
pub struct Bare { #[cfg(unix)] pub extra: u64 }
pub trait Takes { fn take(self) -> u8; }
impl Takes for u8 { fn take(self) -> u8 { 1 } }
#[cfg(unix)]
impl Takes for u16 { fn take(self) -> u8 { 2 } }
pub fn taker() -> u8 { 5.take() }
pub struct Guard;
#[cfg(unix)]
impl Drop for Guard { fn drop(&mut self) {} }
pub fn holds(g: Guard) -> u8 { let _g = g; 1 }
";

#[test]
fn the_exact_rule_uses_the_kind_and_the_scope_of_a_name() {
    let (_d0, before) = load(EXACT_SRC);
    let opaque = crate::opaque::Opaque::new(&before, &before);
    let types = |list: &[&str]| list.iter().map(std::string::ToString::to_string).collect::<Vec<_>>();
    let note = |name: &str, list: &[&str]| opaque.note(true, name, None, &types(list));
    note("demo::with_tool", &["demo::Tool"]);
    note("demo::with_other", &["demo::Other"]);
    note("demo::heap_len", &["demo::Heap"]);
    note("demo::heap_text", &["demo::Heap"]);
    note("demo::no_heap", &["usize"]);
    note("demo::outside", &["u64"]);
    note("demo::block::fresh", &["u64"]);
    note("demo::block::pick", &["u64"]);
    note("demo::guarded", &["cfg demo::strict"]);
    note("demo::limited", &["cfg demo::lim"]);
    note("demo::taker", &["u8"]);
    note("demo::holds", &["demo::Guard"]);
    let callee = |name: &str, list: &[&str]| opaque.callee(true, name, None, &types(list));
    let layout = |name: &str| opaque.layout(&[name.to_string()]);
    // A name of a module under `cfg` catches only a path that starts with the name, in a
    // body of that module. `Default::default()` does not use the module `default`.
    assert!(!callee("demo::outside", &[]) && !callee("demo::block::fresh", &[]));
    assert!(callee("demo::block::pick", &[]), "the path `default::make` in the module");
    // A member of an inactive `impl`: only a body that uses the type.
    assert!(callee("demo::with_tool", &[]), "`probe` on a `Tool`");
    assert!(!callee("demo::with_other", &[]), "`probe` on a different type");
    // A3: two definitions with the same signature stay a call node. Not with two signatures.
    assert!(!callee("demo::guarded", &["cfg demo::strict"]));
    assert!(callee("demo::limited", &["cfg demo::lim"]));
    assert!(callee("demo::strict", &[]) && callee("demo::lim", &[]), "no form looks into the function");
    // A5: `inline` under `cfg_attr` is free. `repr` is not. `derive` makes only the names
    // of the trait hard, for a body that uses the type.
    assert!(!callee("demo::quick", &[]));
    assert!(layout("demo::Raw") && !layout("demo::Heap"));
    assert!(!callee("demo::heap_len", &[]) && !callee("demo::no_heap", &[]));
    assert!(callee("demo::heap_text", &[]), "`hash` on a `Heap`");
    // The hold set: a struct with a field of plain data under `cfg` and an anchor field. A
    // body that moves the value is free. A body that reads the layout is not.
    assert!(!layout("demo::Builder") && layout("touch demo::Builder") && layout("demo::Bare"));
    // An `impl` under `cfg` with a numeric sibling: the literal `5` can get a different type.
    assert!(callee("demo::taker", &[]));
    // A `Drop` impl under `cfg`: each body with a value of the type.
    assert!(layout("demo::Guard") && callee("demo::holds", &["demo::Guard"]));
    assert!(!layout("demo::Tool") && !layout("demo::Other"));

    // A4: an edit in a body with no use of the build configuration keeps the proof and gets
    // no spotlight. An edit in a different statement of a body with an old use gets no proof
    // and no spotlight. A new use, or an edit in the tokens of the use, gets the spotlight.
    let (_d1, after) = load(
        &EXACT_SRC
            .replace(
                "pub fn outside() -> u64 { Default::default() }",
                "pub fn outside() -> u64 { let v = Default::default(); v }",
            )
            .replace(
                "pub fn pick() -> u64 { default::make() }",
                "pub fn pick() -> u64 { let _v = 1; default::make() }",
            )
            .replace(
                "pub fn no_heap() -> usize { serialize() }",
                "pub fn no_heap() -> usize { default::make(); serialize() }",
            ),
    );
    let opaque = crate::opaque::Opaque::new(&before, &after);
    let body = |name: &str, status: BodyStatus| BodyComparison {
        calls: Vec::new(),
        graphs: Vec::new(),
        name: name.to_string(),
        span: None,
        status,
        config: Vec::new(),
        differs_in: Vec::new(),
        equal_in: Vec::new(),
        stopped: Vec::new(),
        range: None,
        places: Vec::new(),
        names: Vec::new(),
        elements: None,
    };
    let mut bodies = vec![
        body("demo::outside", equal("n2")),
        body("demo::block::pick", equal("n2")),
        body("demo::no_heap", equal("n2")),
    ];
    opaque.apply(&mut bodies, &BTreeMap::new());
    assert_eq!(bodies[0].status, equal("n2"));
    assert!(bodies[0].config.is_empty(), "{:?}", bodies[0].config);
    assert_eq!(bodies[1].status, different(true));
    assert!(bodies[1].config.is_empty(), "{:?}", bodies[1].config);
    // `default::make` in the crate root does not name the module `block::default`.
    assert_eq!(bodies[2].status, equal("n2"));
    let (_d2, after) = load(&EXACT_SRC.replace(
        "pub fn fresh() -> u64 { Default::default() }",
        "pub fn fresh() -> u64 { default::make() }",
    ));
    let opaque = crate::opaque::Opaque::new(&before, &after);
    let mut bodies = vec![body("demo::block::fresh", equal("n2"))];
    opaque.apply(&mut bodies, &BTreeMap::new());
    assert_eq!(bodies[0].status, different(true));
    assert_eq!(bodies[0].config.len(), 1, "{:?}", bodies[0].config);
    assert!(bodies[0].config[0].starts_with("`default` ("), "{:?}", bodies[0].config);
    // A new opaque type in the types of a body, by the driver.
    let (_d3, after) = load(&EXACT_SRC.replace(
        "pub fn serialize() -> usize { 0 }",
        "pub fn serialize() -> usize { std::mem::size_of::<Builder>() }",
    ));
    let opaque = crate::opaque::Opaque::new(&before, &after);
    opaque.note(true, "demo::serialize", None, &types(&["touch demo::Builder"]));
    let mut bodies = vec![body("demo::serialize", different(false))];
    opaque.apply(&mut bodies, &BTreeMap::new());
    assert_eq!(bodies[0].config, vec!["`Builder` (a type with a part under `cfg`)".to_string()]);
}

#[test]
fn an_inner_cfg_attr_puts_no_item_under_cfg_and_a_note_has_a_name() {
    // Batch 7b, part 4.2: `#![cfg_attr(not(feature = "std"), no_std)]` of the crate root
    // removes no item. Before, each item of the crate was an item under `cfg`, and each body
    // with a text edit got the note "this body uses code that a `cfg` attribute can change".
    let body = |name: &str, status: BodyStatus| BodyComparison {
        calls: Vec::new(),
        graphs: Vec::new(),
        name: name.to_string(),
        span: None,
        status,
        config: Vec::new(),
        differs_in: Vec::new(),
        equal_in: Vec::new(),
        stopped: Vec::new(),
        range: None,
        places: Vec::new(),
        names: Vec::new(),
        elements: None,
    };
    let src = "#![cfg_attr(not(feature = \"std\"), no_std)]\npub struct Held(u8);\npub fn hold() -> Held {\n    Held(1)\n}\npub fn keep() -> u8 {\n    let _h = hold();\n    1\n}\n";
    let edit = |src: &str| src.replace("let _h = hold();", "let _ = hold();");
    let run = |src: &str, types: &[&str]| {
        let (_d1, before) = load(src);
        let (_d2, after) = load(&edit(src));
        let opaque = crate::opaque::Opaque::new(&before, &after);
        let types: Vec<String> = types.iter().map(std::string::ToString::to_string).collect();
        opaque.note(false, "demo::keep", None, &types);
        opaque.note(true, "demo::keep", None, &types);
        let stop = opaque.callee(true, "demo::keep", None, &types);
        let mut bodies = vec![body("demo::keep", equal("n0"))];
        opaque.apply(&mut bodies, &BTreeMap::new());
        (stop, bodies.remove(0))
    };
    let (stop, found) = run(src, &["demo::Held"]);
    assert!(!stop && found.status == equal("n0") && found.stopped.is_empty(), "{found:?}");
    assert!(crate::opaque::inner_keeps_items("#![cfg_attr(not(feature = \"std\"), no_std)]"));
    // An inner `cfg`, and a `cfg_attr` with a content `cfg`, can remove the module.
    assert!(!crate::opaque::inner_keeps_items("#![cfg(unix)]") && !crate::opaque::inner_keeps_items("#![cfg_attr(a, cfg(unix))]"));
    // An outer attribute of an item keeps its rule.
    assert!(!crate::opaque::inner_keeps_items("#[cfg_attr(unix, repr(C))]"));
    // Part 4.1: a stop with no hard name gets the name of the type from the driver. The text
    // "code that a `cfg` attribute can change" is gone.
    let with_drop = format!("{src}#[cfg(unix)]\nimpl Drop for Held {{\n    fn drop(&mut self) {{}}\n}}\n");
    let (stop, found) = run(&with_drop, &["demo::Held"]);
    assert!(stop, "{found:?}");
    assert_eq!(found.stopped, ["`demo::Held` (a type with an `impl` under `#[cfg(unix)]`)"], "{found:?}");
    let (_, found) = run(src, &["foreign dep::Loud"]);
    assert_eq!(
        found.stopped,
        ["`dep::Loud` (a type of a different crate, and a feature of that crate can change its parts)"],
        "{found:?}"
    );
    // An entry with no name gives no cause, and thus no note.
    let (_, found) = run(src, &["?"]);
    assert!(found.stopped.is_empty() && found.status == different(true), "{found:?}");
}

const SCOPE_SRC: &str = "mod block {
    use core::hash::Hash;
    #[cfg(feature = \"wide\")]
    mod wide { pub struct Block(pub u64); }
    #[cfg(feature = \"wide\")]
    pub use self::wide::*;
    #[cfg(not(feature = \"wide\"))]
    mod narrow { use core::mem::*; pub struct Block(pub u32); }
    #[cfg(not(feature = \"wide\"))]
    pub use self::narrow::*;
    impl Block { pub const BITS: usize = 1; pub fn hash(&self) -> u64 { 0 } }
    impl Default for Block { fn default() -> Self { loop {} } }
}
pub type Block = usize;
use block::Block as Wide;
pub struct Set { data: core::ptr::NonNull<Wide>, length: usize }
impl Set {
    pub fn contains(&self, bit: usize) -> bool { bit < self.length }
    pub fn hash(&self) -> u64 { 0 }
}
impl Hash for Set { fn hash<H: core::hash::Hasher>(&self, _state: &mut H) {} }
use core::hash::Hash;
pub fn hashed(set: &Set) -> u64 { set.hash() }
pub fn fresh() -> u64 { Default::default() }
pub fn wide_hash(block: &Wide) -> u64 { block.hash() }
pub enum Error { Short, Odd, #[cfg(feature = \"std\")] Long(u8) }
pub type Result<T> = core::result::Result<T, Error>;
pub fn run() -> Result<u8> { Ok(1) }
#[cfg(feature = \"serde\")]
const BYTES: usize = 8;
#[cfg(feature = \"serde\")]
mod ser {
    use crate::{Set, BYTES};
    impl Set { pub fn bytes(&self) -> usize { BYTES } }
}
pub fn sized(set: &Set) -> usize { set.bytes() }
mod low {
    #[cfg(unix)]
    pub const LIMIT: u8 = 1;
    #[cfg(not(unix))]
    pub const LIMIT: u8 = 2;
    pub fn here() -> u8 { self::LIMIT }
    pub mod deep {
        pub fn up() -> u8 { super::LIMIT }
        pub fn root() -> u8 { crate::LIMIT }
        pub fn other() -> u8 { 3 }
    }
}
pub const LIMIT: u8 = 0;
pub fn root_limit() -> u8 { crate::low::LIMIT }
";

/// Batch 5o, the scope of a name: the qualifiers, an alias, an `impl` with a self type that
/// a glob import gives, and a `use` in a module under `cfg`.
#[test]
fn the_scope_of_a_name_uses_the_module_and_the_self_type() {
    let (_d0, before) = load(SCOPE_SRC);
    let opaque = crate::opaque::Opaque::new(&before, &before);
    let types = |list: &[&str]| list.iter().map(std::string::ToString::to_string).collect::<Vec<_>>();
    let note = |name: &str, list: &[&str]| opaque.note(true, name, None, &types(list));
    note("demo::hashed", &["demo::Set"]);
    note("demo::sized", &["demo::Set"]);
    note("demo::fresh", &["u64"]);
    note("demo::wide_hash", &["demo::block::narrow::Block"]);
    note("demo::run", &["demo::Error"]);
    let callee = |name: &str| opaque.callee(true, name, None, &[]);
    let layout = |name: &str| opaque.layout(&[name.to_string()]);
    // The qualifiers: `self::` is the module of the body, `super::` is a module above it,
    // and `crate::` is the root. The root constant `LIMIT` has one definition.
    assert!(callee("demo::low::here") && callee("demo::low::deep::up") && callee("demo::root_limit"));
    assert!(!callee("demo::low::deep::root") && !callee("demo::low::deep::other"));
    // The self type of `impl Block` in the module `block` comes from a glob import. The
    // alias `Block` of the root is not in the scope of the module. So a member of the
    // `impl` catches only a body with a type that has the name `Block`.
    assert!(!callee("demo::hashed") && !callee("demo::fresh") && !callee("demo::Set::contains"));
    assert!(callee("demo::wide_hash"), "the import `Wide` of a module with a glob `use` under `cfg`");
    assert!(layout("cfg demo::block::narrow::Block") && layout("demo::block::narrow::Block"));
    // A pointer field keeps the type behind it out of the owner. A `use` in a module under
    // `cfg` makes no type opaque. A member of the `impl` in that module is a hard name.
    assert!(!layout("demo::Set"));
    assert!(callee("demo::sized"), "`bytes` on a `Set`");
    // An alias with one definition and a target of the hold set is not a hard name. The
    // compiler gives the target type to the body, and the hold rule applies to that type.
    assert!(!callee("demo::run"));
    assert!(!layout("demo::Error") && layout("touch demo::Error"));
}

/// Batch 5o: the coarse rule stays where the scope does not show the meaning of a name.
#[test]
fn the_coarse_rule_stays_for_a_name_with_no_clear_scope() {
    let callee = |src: &str, name: &str| {
        let (_dir, ws) = load(src);
        crate::opaque::Opaque::new(&ws, &ws).callee(true, name, None, &[])
    };
    // An alias with the name of the self type in the module of the `impl` hides the glob
    // import in each configuration: the name is not a hard name.
    let alias = SCOPE_SRC.replace(
        "    impl Block { pub const BITS",
        "    pub type Block = usize;\n    impl Block { pub const BITS",
    );
    assert!(!callee(&alias, "demo::hashed"));
    // An import with the name can bring the alias.
    let import = SCOPE_SRC.replace(
        "    impl Block { pub const BITS",
        "    #[cfg(feature = \"plain\")]\n    use crate::Block;\n    impl Block { pub const BITS",
    );
    assert!(callee(&import, "demo::hashed"));
    // A glob import of a module that Semilla does not know.
    let glob = SCOPE_SRC.replace("    impl Block { pub const BITS", "    use super::*;\n    impl Block { pub const BITS");
    assert!(callee(&glob, "demo::hashed"));
    // A glob import that is not private in a source module gives its names to the importer.
    let public = SCOPE_SRC.replace("mod narrow { use core::mem::*;", "mod narrow { pub use core::mem::*;");
    assert!(callee(&public, "demo::hashed"));
}

/// Batch 5o: the file of a different target (a test) has no `mod` item. Its root is a module,
/// so a function under `cfg_attr` in that file has the scope of that module.
#[test]
fn a_file_of_a_test_target_is_a_module() {
    let lib = "pub fn fresh() -> u64 { Default::default() }\n";
    let test = "#[cfg_attr(unix, demo_macro::wrap)]\nfn default() {}\nfn local() { default() }\n";
    let (_dir, ws) = load_files(&[("Cargo.toml", MANIFEST), ("src/lib.rs", lib), ("tests/checks.rs", test)]);
    let opaque = crate::opaque::Opaque::new(&ws, &ws);
    assert!(!opaque.callee(true, "demo::fresh", None, &[]), "`Default::default()` in the library");
    let local = ws
        .items
        .keys()
        .find(|path| path.ends_with("::local"))
        .expect("the test file is in the workspace")
        .clone();
    assert!(opaque.callee(true, &local, None, &[]), "a call of the function in its file");
}

const EXPANDED_SRC: &str = "mod m { pub fn lim() -> u64 { 1 } pub const X: u64 = 1; }
use m::*;
#[cfg(not(debug_assertions))]
fn lim() -> u64 { 2 }
#[cfg(not(debug_assertions))]
const X: u64 = 2;
macro_rules! call { () => { lim() } }
macro_rules! twice { () => { lim() } }
macro_rules! plain { () => { 1u64 } }
pub fn by_macro(a: u64) -> u64 { if call!() != 1 { return 0; } a }
pub fn by_plain(a: u64) -> u64 { let v = plain!() + a; v }
pub fn fresh(a: u64) -> u64 { let v = a; v }
pub fn keeps(a: u64) -> u64 { let v = call!(); let w = a; v + w }
pub fn counts(a: u64) -> u64 { let v = twice!(); let w = a; v + w }
pub fn between(a: u64) -> u64 { if a > 1 { lim() } else { 0 } }
pub fn moved(a: u64) -> u64 { let v = lim(); let w = a + a + a + a; v + w }
pub const BY_VALUE: u64 = X + 1;
pub const BY_MACRO: u64 = call!();
pub const PLAIN: u64 = plain!();
pub fn reads_value() -> u64 { BY_VALUE }
pub fn reads_macro() -> u64 { BY_MACRO }
pub fn reads_plain() -> u64 { PLAIN }
pub struct Holder;
impl Holder { pub const BY_MEMBER: u64 = X; pub const FREE: u64 = 3; }
pub fn reads_member() -> u64 { Holder::BY_MEMBER }
pub fn reads_free() -> u64 { Holder::FREE }
pub struct Sized { pub bytes: [u8; call!() as usize] }
pub struct Unknown { pub bytes: [u8; other::size!()] }
pub struct Known { pub bytes: [u8; plain!() as usize] }
";

/// A name of the expanded code, as the driver gives it.
fn expanded(word: &str, mac: Option<&str>, count: usize) -> crate::ExpandedName {
    crate::ExpandedName {
        word: word.to_string(),
        member: false,
        qual: None,
        prefix: false,
        mac: mac.map(str::to_string),
        line: 1,
        count: std::num::NonZeroUsize::new(count).unwrap(),
        rival: None,
    }
}

/// Batch 5p, B1: a macro puts a name into a body. The text of the body does not have the
/// name. The driver gives the names of the expanded code, and the name rule uses them.
#[test]
fn a_name_from_a_macro_expansion_is_a_use() {
    let (_dir, ws) = load(EXPANDED_SRC);
    let opaque = crate::opaque::Opaque::new(&ws, &ws);
    // The token scan does not see the name `lim` in the body of `by_macro`.
    assert!(!opaque.callee(true, "demo::by_macro", None, &[]));
    assert!(!opaque.callee(true, "demo::by_plain", None, &[]));
    opaque.names(true, "demo::by_macro", None, &[expanded("a", None, 2), expanded("lim", Some("call"), 1)]);
    opaque.names(true, "demo::by_plain", None, &[expanded("a", None, 2), expanded("v", None, 2)]);
    assert!(opaque.callee(true, "demo::by_macro", None, &[]), "the driver name `lim` is a hard name");
    assert!(!opaque.callee(true, "demo::by_plain", None, &[]), "a macro with no hard name");
    // The other side has no driver names for the body.
    assert!(!opaque.callee(false, "demo::by_macro", None, &[]));
    // The union: a name of the text is a use with no driver name for it.
    opaque.names(true, "demo::between", None, &[expanded("a", None, 1)]);
    assert!(opaque.callee(true, "demo::between", None, &[]));
    // A member form with a known receiver module is not the function `lim` of the root.
    let foreign = crate::ExpandedName {
        member: true,
        qual: Some("$".to_string()),
        ..expanded("lim", Some("plain"), 1)
    };
    opaque.names(true, "demo::by_plain", None, &[foreign]);
    assert!(
        !opaque.callee(true, "demo::by_plain", None, &[]),
        "`lim` after a module of a different crate"
    );
}

/// Batch 5p, B2: the changed-code rule for a name from an expansion.
#[test]
fn a_name_from_an_expansion_belongs_to_its_macro_call() {
    let (_d0, before) = load(EXPANDED_SRC);
    let body = |name: &str, status: BodyStatus| BodyComparison {
        calls: Vec::new(),
        graphs: Vec::new(),
        name: name.to_string(),
        span: None,
        status,
        config: Vec::new(),
        differs_in: Vec::new(),
        equal_in: Vec::new(),
        stopped: Vec::new(),
        range: None,
        places: Vec::new(),
        names: Vec::new(),
        elements: None,
    };
    let lim = |mac: &str, count: usize| [expanded("lim", Some(mac), count)];
    let edits = EXPANDED_SRC
        .replace("{ if call!() != 1 { return 0; } a }", "{ a }")
        .replace(
            "pub fn fresh(a: u64) -> u64 { let v = a; v }",
            "pub fn fresh(a: u64) -> u64 { let v = a + call!(); v }",
        )
        .replace("{ let v = call!(); let w = a; v + w }", "{ let v = call!(); v + a }")
        .replace("macro_rules! twice { () => { lim() } }", "macro_rules! twice { () => { lim() + lim() } }")
        .replace("{ let v = twice!(); let w = a; v + w }", "{ let v = twice!(); v + a }")
        .replace("{ let v = plain!() + a; v }", "{ plain!() + a }");
    let (_d1, after) = load(&edits);
    let opaque = crate::opaque::Opaque::new(&before, &after);
    opaque.names(false, "demo::by_macro", None, &lim("call", 1));
    opaque.names(true, "demo::fresh", None, &lim("call", 1));
    opaque.names(false, "demo::keeps", None, &lim("call", 1));
    opaque.names(true, "demo::keeps", None, &lim("call", 1));
    opaque.names(false, "demo::counts", None, &lim("twice", 1));
    opaque.names(true, "demo::counts", None, &lim("twice", 2));
    let mut bodies = vec![
        body("demo::by_macro", equal("n2")),
        body("demo::fresh", equal("n0")),
        body("demo::keeps", equal("n2")),
        body("demo::counts", equal("n2")),
        body("demo::by_plain", equal("n2")),
    ];
    opaque.apply(&mut bodies, &BTreeMap::new());
    // The edit removes the macro call (the probe w3): no proof. The new code has no use.
    assert_eq!(bodies[0].status, different(true));
    assert!(bodies[0].config.is_empty(), "{:?}", bodies[0].config);
    // A new macro call (the probe s3): no proof, and the spotlight names the macro.
    assert_eq!(bodies[1].status, different(true));
    assert_eq!(bodies[1].config.len(), 1, "{:?}", bodies[1].config);
    assert!(
        bodies[1].config[0].starts_with("`lim` (") && bodies[1].config[0].contains("`call!`"),
        "{:?}",
        bodies[1].config
    );
    // A macro call with no change, and an edit in a different statement: no proof, no spotlight.
    assert_eq!(bodies[2].status, different(true));
    assert!(bodies[2].config.is_empty(), "{:?}", bodies[2].config);
    // The call has no change, but the count of the name is higher: the spotlight.
    assert_eq!(bodies[3].status, different(true));
    assert_eq!(bodies[3].config.len(), 1, "{:?}", bodies[3].config);
    // The control: an honest edit in a body with a macro that gives no hard name.
    assert_eq!(bodies[4].status, equal("n2"));
    assert!(bodies[4].config.is_empty(), "{:?}", bodies[4].config);
}

/// Batch 5p, B3: a hard name in the value of a constant or of an associated constant makes
/// the constant a hard name. A macro call in a text with no driver names gives the words of
/// the macro definition. A macro that is not a macro of the workspace can give each name.
#[test]
fn the_value_of_a_constant_and_a_macro_in_a_declaration_are_inputs() {
    let (_dir, ws) = load(EXPANDED_SRC);
    let opaque = crate::opaque::Opaque::new(&ws, &ws);
    let callee = |name: &str| opaque.callee(true, name, None, &[]);
    assert!(callee("demo::reads_value"), "the value of `BY_VALUE` uses `X`");
    assert!(callee("demo::reads_macro"), "the value of `BY_MACRO` calls a macro with `lim`");
    assert!(!callee("demo::reads_plain"), "the value of `PLAIN` has no hard name");
    assert!(callee("demo::reads_member"), "the value of `Holder::BY_MEMBER` uses `X`");
    assert!(!callee("demo::reads_free"), "a different member of the same `impl`");
    let layout = |name: &str| opaque.layout(&[name.to_string()]);
    assert!(layout("demo::Sized"), "a field type calls a macro with `lim`");
    assert!(layout("demo::Unknown"), "a field type calls a macro of a different crate");
    assert!(!layout("demo::Known") && !layout("demo::Holder"));
}

/// Batch 5p, C1: the spotlight rule uses a token diff. A use between two changes has no
/// change. A use that the edit moves is changed code.
#[test]
fn the_spotlight_rule_uses_the_token_diff() {
    let same = |a: &&str, b: &&str| a == b;
    let diff = |old: &str, new: &str| {
        let (old, new): (Vec<&str>, Vec<&str>) = (old.split(' ').collect(), new.split(' ').collect());
        let (gone, added) = crate::opaque::token_diff(&old, &new, same);
        let pick = |list: &[&str], flags: &[bool]| {
            list.iter()
                .zip(flags)
                .filter(|(_, flag)| **flag)
                .map(|(word, _)| *word)
                .collect::<Vec<_>>()
                .join(" ")
        };
        (pick(&old, &gone), pick(&new, &added))
    };
    assert_eq!(
        diff("if c { f ( ) } else { 0 }", "match c { true => f ( ) , false => 0 }"),
        ("if } else {".to_string(), "match true => , false =>".to_string())
    );
    assert_eq!(diff("a b c", "a b c"), (String::new(), String::new()));
    assert_eq!(diff("a b c d e", "d e a b c"), ("d e".to_string(), "d e".to_string()));
    assert_eq!(diff("x", "y"), ("x".to_string(), "y".to_string()));

    let (_d0, before) = load(EXPANDED_SRC);
    let edits = EXPANDED_SRC
        .replace("{ if a > 1 { lim() } else { 0 } }", "{ match a > 1 { true => lim(), false => 0 } }")
        .replace(
            "{ let v = lim(); let w = a + a + a + a; v + w }",
            "{ let w = a + a + a + a; let v = lim(); v + w }",
        );
    let (_d1, after) = load(&edits);
    let opaque = crate::opaque::Opaque::new(&before, &after);
    let body = |name: &str| BodyComparison {
        calls: Vec::new(),
        graphs: Vec::new(),
        name: name.to_string(),
        span: None,
        status: equal("n2"),
        config: Vec::new(),
        differs_in: Vec::new(),
        equal_in: Vec::new(),
        stopped: Vec::new(),
        range: None,
        places: Vec::new(),
        names: Vec::new(),
        elements: None,
    };
    let mut bodies = vec![body("demo::between"), body("demo::moved")];
    opaque.apply(&mut bodies, &BTreeMap::new());
    // The stop rule has no change: the body has a hard name, so the proof stops.
    assert_eq!(bodies[0].status, different(true));
    assert!(bodies[0].config.is_empty(), "{:?}", bodies[0].config);
    assert_eq!(bodies[1].status, different(true));
    assert_eq!(bodies[1].config.len(), 1, "{:?}", bodies[1].config);
}

/// Batch 5p, C2: a `derive` in a `cfg_attr` is free only for a `derive` that the test
/// `trait_table` compiles. A derive macro of the workspace with such a name is not known.
// rule+ R65.3-7
#[test]
fn a_derive_that_semilla_does_not_know_makes_the_type_opaque() {
    let src = "#[cfg_attr(feature = \"x\", derive(Clone, Debug))]\npub struct Known(u8);\n#[cfg_attr(feature = \"x\", derive(Display))]\npub struct Shown(u8);\n#[cfg_attr(feature = \"x\", derive(Error))]\npub struct Failed(u8);\n#[cfg_attr(feature = \"serde\", derive(Serialize))]\npub struct Sent(u8);\n";
    let (_dir, ws) = load(src);
    let opaque = crate::opaque::Opaque::new(&ws, &ws);
    let layout = |opaque: &crate::opaque::Opaque, name: &str| opaque.layout(&[name.to_string()]);
    assert!(!layout(&opaque, "demo::Known"));
    // R65.3-7: a derive of a crate outside the standard library is not known by its name (a
    // manifest can give the name `serde` to a different package): `Serialize` makes its type
    // opaque. The compiled mode reads the definition of each derive from its record.
    assert!(layout(&opaque, "demo::Sent"));
    assert!(
        layout(&opaque, "demo::Shown") && layout(&opaque, "demo::Failed"),
        "no built-in `derive` has the name"
    );
    let pm =
        "use proc_macro::TokenStream;\n#[proc_macro_derive(Clone, attributes(skip))]\npub fn clone(input: TokenStream) -> TokenStream { input }\n";
    let manifest = format!("{MANIFEST}\n[workspace]\nmembers = [\"pm\"]\n");
    let (_dir, ws) = load_files(&[
        ("Cargo.toml", &manifest),
        ("src/lib.rs", src),
        (
            "pm/Cargo.toml",
            "[package]\nname = \"pm\"\nversion = \"0.1.0\"\n[lib]\nproc-macro = true\n",
        ),
        ("pm/src/lib.rs", pm),
    ]);
    let opaque = crate::opaque::Opaque::new(&ws, &ws);
    assert!(layout(&opaque, "demo::Known"), "the workspace defines a derive macro `Clone`");
}

/// Batch 5q, part B: a call with a rival is an input only if a fact of the kind of the
/// rival can change in a different configuration.
#[test]
fn a_call_with_a_rival_is_an_input_only_with_a_fact_of_its_kind() {
    let body = "pub fn body(a: u64) -> u64 { a.count_ones() as u64 }\npub trait Mark {}\npub trait Else {}\npub struct Wrap;\npub struct Rest { pub a: u8 }\n";
    let stops = |extra: &str, rival: &str| {
        let (_dir, ws) = load(&format!("{body}{extra}"));
        let opaque = crate::opaque::Opaque::new(&ws, &ws);
        opaque.names(
            true,
            "demo::body",
            None,
            &[crate::ExpandedName {
                member: true,
                rival: Some(rival.to_string()),
                ..expanded("count_ones", None, 1)
            }],
        );
        opaque.callee(true, "demo::body", None, &[])
    };
    // No item of the build configuration: only a crate outside the workspace and an
    // unstable item are inputs.
    for free in ["open|text", "auto|text", "closed:Mark:Wrap|text", "closed:Mark:*|text", "open auto|text"] {
        assert!(!stops("", free), "{free}");
    }
    for hard in ["foreign|text", "unstable|text", "open foreign|text", "new_kind|text", "text with no kind"] {
        assert!(stops("", hard), "{hard}");
    }
    // A trait fact: `Wrap: Mark` holds only in one configuration.
    let fact = "#[cfg(feature = \"x\")]\nimpl Mark for Wrap {}\n";
    for hard in [
        "open|text",
        "auto|text",
        "closed:Mark:Wrap|text",
        "closed:Mark:*|text",
        "closed:Else:Wrap|one\nclosed:Mark:Wrap|two",
    ] {
        assert!(stops(fact, hard), "{hard}");
    }
    for free in [
        "closed:Mark:Rest|text",
        "closed:Else:Wrap|text",
        "closed:Else:*|text",
        "closed:Else:Wrap|one\nclosed:Mark:Rest|two",
    ] {
        assert!(!stops(fact, free), "{free}");
    }
    // A generic `impl` under `cfg`: the fact has no head.
    let generic = "#[cfg(feature = \"x\")]\nimpl<T> Mark for T {}\n";
    assert!(stops(generic, "closed:Mark:Rest|text") && !stops(generic, "closed:Else:Rest|text"));
    // A known `derive` in a `cfg_attr` gives the fact `Data: Clone`.
    let derive = "#[cfg_attr(feature = \"x\", derive(Clone))]\npub struct Data(u8);\n";
    assert!(
        stops(derive, "closed:Clone:Data|text")
            && stops(derive, "open|text")
            && !stops(derive, "closed:Else:Wrap|text")
            && !stops(derive, "closed:Clone:Wrap|text")
    );
    // A `derive` name that an import can hide (part C2): Semilla cannot list the facts.
    assert!(stops(&format!("use fake::Clone;\n{derive}"), "closed:Else:Wrap|text"));
    // A field under `cfg` changes only the auto traits.
    let field = "pub struct Cell { #[cfg(feature = \"x\")] pub ptr: *const u8, pub len: u8 }\n";
    assert_eq!(
        [
            stops(field, "auto|text"),
            stops(field, "open|text"),
            stops(field, "closed:Mark:Wrap|text")
        ],
        [true, false, false]
    );
    // Part C3: an `impl` with a macro of a different crate in its header.
    assert!(stops("impl Mark for ext::ty!() {}\n", "closed:Else:Wrap|text"));
    // A trait under `cfg`: its bounds are facts for each type parameter with the trait.
    // Semilla follows the bounds through the traits of the workspace.
    let above = "#[cfg(feature = \"x\")]\npub trait Tr: Mid {}\n#[cfg(not(feature = \"x\"))]\npub trait Tr {}\npub trait Mid: Mark {}\n";
    assert_eq!(
        [
            stops(above, "closed:Mark:*|text"),
            stops(above, "closed:Mid:T|text"),
            stops(above, "open|text"),
            stops(above, "closed:Else:*|text")
        ],
        [true, true, true, false]
    );
    // A member under `cfg`: the bound of an associated type is a fact.
    let member = "pub trait Src { #[cfg(feature = \"x\")] type It: Mark; #[cfg(not(feature = \"x\"))] type It; }\n";
    assert_eq!([stops(member, "closed:Mark:*|text"), stops(member, "closed:Else:*|text")], [true, false]);
    // A bound with a trait of a different crate: Semilla cannot list the facts.
    assert!(stops("#[cfg(feature = \"x\")]\npub trait Tr: ext::Far {}\n", "closed:Else:Wrap|text"));
    assert!(stops(
        "#[cfg(feature = \"x\")]\npub trait Tr { type It: Iterator; }\n",
        "closed:Else:Wrap|text"
    ));
    // A trait under `cfg` with no bound changes only its own facts.
    assert!(!stops(
        "#[cfg(feature = \"x\")]\npub trait Tr { fn m(&self) where Self: Sized; }\n",
        "closed:Else:Wrap|text"
    ));
}

/// Batch 5q, C2: the name of a derive macro is a short name. A `use`, a glob `use`, or a
/// `macro_use` can give the name `Clone` to a macro of a different crate.
// rule- R65.3-7
#[test]
fn a_derive_name_that_an_import_can_hide_makes_the_type_opaque() {
    let base = "#[cfg_attr(feature = \"x\", derive(Clone, Debug))]\npub struct Known(u8);\n";
    let known = |head: &str| {
        let (_dir, ws) = load(&format!("{head}\n{base}"));
        !crate::opaque::Opaque::new(&ws, &ws).layout(&["demo::Known".to_string()])
    };
    for free in [
        "",
        "use std::fmt::Debug;\nuse serde::{Deserialize, Serialize};\nuse std::collections::*;",
        "pub mod m { pub struct Thing; }\nuse crate::m::Thing;\nuse m::*;",
        "extern crate fake;\nuse fake::Other;",
        "pub mod m { pub enum Kind { A } }\nuse m::Kind;\nuse Kind::*;",
        "use serde::{self, Deserialize, Serialize};",
        // A glob `use` gives its names only to its module.
        "pub mod m { use fake::*; }",
        "pub mod m { use fake::*; }\npub mod n { pub fn f() {} }\nuse n::*;\nuse fake::Other;",
        "pub mod m { use fake::*; pub mod n { pub fn f() {} } }\nuse m::n::*;\nuse crate::m::n::f;",
        "pub mod m { pub mod n { pub fn f() {} } }\nuse m::n as p;\nuse p::*;\nuse fake::Other;",
    ] {
        assert!(known(free), "{free}");
    }
    for hidden in [
        "use fake::Clone;",
        "use fake::Other as Clone;",
        "use fake::{inner::{Debug}, Other};",
        // R65.3-7: `serde` is a crate of a registry, not a trusted crate: its `macro_use` can
        // give each derive name.
        "#[macro_use]\nextern crate serde;",
        "use fake::*;",
        "use fake::prelude::*;",
        "pub mod m { pub use fake::Clone; }",
        // A glob `use` and an import of a name pass on the names of a module.
        "pub mod m { pub use fake::*; }\nuse m::*;",
        "pub mod m { pub use fake::*; }\nuse crate::m::*;",
        "pub mod m { pub use fake::*; }\nuse self::m::Clone;",
        "pub mod m { pub use fake::*; pub mod n { pub use super::*; } }\nuse m::n::*;",
        "pub mod m { pub use fake::*; }\nuse m as p;\nuse p::*;",
        "pub mod m { pub use fake::*; }\nuse m as p;\nuse p::Clone;",
        // A path through an `extern crate` item, and a path that starts at the crates.
        "pub mod m { pub extern crate fake; }\nuse m::fake::Clone;",
        "pub mod m { pub extern crate fake; }\nuse self::m::fake::*;",
        "pub mod fake { pub fn f() {} }\nuse ::fake::Clone;",
        "#[macro_use]\nextern crate fake;",
        "#[macro_use(Clone)] extern crate fake;",
        "extern crate fake as core;",
        // The module `inner` has no item `m`. Thus `m` can be a crate.
        "pub mod m { pub struct Clone; }\npub mod inner { use m::Clone; }",
        "use fake::derives;\nuse derives::Clone;",
        "use fake as std;\nuse std::Clone;",
        "pub mod a { pub mod serde { pub use fake::Fake; } }\npub mod b { use super::a::*;\nuse serde::Fake as Clone; }",
    ] {
        assert!(!known(hidden), "{hidden}");
    }
    // A glob `use` of a workspace crate that has a glob `use` of a different crate.
    let manifest = format!("{MANIFEST}\n[workspace]\nmembers = [\"other\"]\n");
    let other = "[package]\nname = \"other\"\nversion = \"0.1.0\"\n";
    let chain = |other_src: &str| {
        let (_dir, ws) = load_files(&[
            ("Cargo.toml", &manifest),
            ("src/lib.rs", &format!("use other::*;\n{base}")),
            ("other/Cargo.toml", other),
            ("other/src/lib.rs", other_src),
        ]);
        !crate::opaque::Opaque::new(&ws, &ws).layout(&["demo::Known".to_string()])
    };
    assert!(chain("pub fn f() {}\n"));
    assert!(!chain("pub use fake::*;\n"));
}

/// Batch 5q, C3: a macro call in a type position of a signature, a field, or an alias. A
/// macro that is not a macro of the workspace can give each type: the item is opaque.
#[test]
fn a_macro_of_a_different_crate_in_a_type_position_makes_the_item_opaque() {
    let src = "macro_rules! own { () => { u8 } }
pub struct Field { pub a: ext::ty!() }
pub struct Plain { pub a: own!() }
pub type Alias = ext::ty!();
pub type OwnAlias = own!();
pub fn sig(a: ext::ty!()) -> u8 { 0 }
pub fn ret() -> ext::ty!() { 0 }
pub fn bound<T>(a: T) -> u8 where T: Into<ext::ty!()> { 0 }
pub fn hidden() -> impl Iterator<Item = ext::ty!()> { std::iter::empty() }
pub fn own_sig(a: own!()) -> u8 { 0 }
pub fn in_body() -> u8 { 0 }
pub struct Holder;
impl Holder { pub fn method(&self, a: ext::ty!()) -> u8 { 0 } pub fn free(&self) -> u8 { 0 } }
pub trait Tr { fn declared(&self) -> ext::ty!(); }
pub fn calls_sig() -> u8 { sig(0) }
pub fn calls_ret() -> u8 { ret() }
pub fn calls_bound() -> u8 { bound(0u8) }
pub fn calls_hidden() -> usize { hidden().count() }
pub fn calls_own() -> u8 { own_sig(0) }
pub fn calls_body() -> u8 { in_body() }
pub fn calls_method(h: &Holder) -> u8 { h.method(0) }
pub fn calls_free(h: &Holder) -> u8 { h.free() }
pub fn calls_declared<T: Tr>(t: &T) { t.declared(); }
pub fn uses_alias(a: Alias) -> u8 { 0 }
pub fn uses_own_alias(a: OwnAlias) -> u8 { 0 }
pub fn made() -> impl Sized { ext::make!() }
pub fn calls_made() { made(); }
pub trait Other { fn other(&self) -> u8 { 0 } }
impl Other for ext::ty!() {}
pub fn calls_other(a: u8) -> u8 { a.other() }
pub const LIMIT: ext::ty!() = 0;
pub fn reads_limit() -> u8 { LIMIT }
";
    let (_dir, ws) = load(src);
    let opaque = crate::opaque::Opaque::new(&ws, &ws);
    let layout = |name: &str| opaque.layout(&[name.to_string()]);
    assert!(layout("demo::Field"));
    assert!(!layout("demo::Plain") && !layout("demo::Holder"));
    let callee = |name: &str| opaque.callee(true, name, None, &[]);
    for hard in [
        "calls_sig",
        "calls_ret",
        "calls_bound",
        "calls_hidden",
        "calls_method",
        "calls_declared",
        "uses_alias",
        "calls_other",
        "reads_limit",
    ] {
        assert!(callee(&format!("demo::{hard}")), "{hard}");
    }
    for free in ["calls_own", "calls_body", "calls_free", "uses_own_alias"] {
        assert!(!callee(&format!("demo::{free}")), "{free}");
    }
    // A hidden type from a macro call in the body. A caller sees only the bounds of the
    // signature. No normal form can look into the body: the source rule stops that.
    assert!(callee("demo::made"));
    assert!(!callee("demo::calls_made"));
}

#[test]
fn the_content_of_a_cfg_attr_decides_its_kind() {
    use crate::opaque::{Attr, attr_kind};
    let kind = |text: &str| attr_kind(text.parse().unwrap());
    for free in [
        "cfg_attr(unix, inline)",
        "cfg_attr(unix, inline(always))",
        "cfg_attr(unix, allow(dead_code), doc = \"text\")",
        "cfg_attr(docsrs, doc(cfg(feature = \"x\")))",
        "cfg_attr(unix, must_use, cold, deprecated)",
        "cfg_attr(docsrs, feature(doc_auto_cfg))",
    ] {
        assert!(matches!(kind(free), Some(Attr::Free)), "{free}");
    }
    for select in [
        "cfg(unix)",
        "cfg_attr(unix, repr(C))",
        "cfg_attr(unix, path = \"a.rs\")",
        "cfg_attr(unix, macro_use)",
        "cfg_attr(unix, my_macro)",
        "cfg_attr(unix, inline, no_mangle)",
        "cfg_attr(unix, cfg_attr(test, inline))",
        "cfg_attr(unix, doc = include_str!(\"a.md\"))",
        "cfg_attr(unix, feature(specialization))",
    ] {
        assert!(matches!(kind(select), Some(Attr::Select)), "{select}");
    }
    assert!(
        matches!(kind("cfg_attr(feature = \"serde\", derive(Serialize, serde::Deserialize))"), Some(Attr::Derive(names)) if names == ["Serialize", "Deserialize"])
    );
    assert!(kind("inline").is_none() && kind("derive(Clone)").is_none());
}

#[test]
fn the_name_of_a_trait_impl_item_accepts_the_forms_of_the_source() {
    // Batch 5y, B1 (trial 8): the agent wrote the full trait path and the generic arguments.
    let (_dir, ws) = load(
        "pub struct A;\npub struct B;\npub struct Label(pub u8);\nimpl From<A> for Label {\n    fn from(_: A) -> Label { Label(1) }\n}\nimpl core::convert::From<B> for Label {\n    fn from(_: B) -> Label { Label(2) }\n}\nimpl std::fmt::Display for Label {\n    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { write!(f, \"l\") }\n}\n",
    );
    let names: Vec<&String> = ws.items.keys().filter(|path| path.contains(" as ")).collect();
    let one = |name: &str| crate::impl_name_matches(name, &ws);
    // A full trait path, and a short one: the lookup removes the path.
    assert_eq!(
        one("demo::<Label as core::fmt::Display>::fmt"),
        ["demo::<Label as std::fmt::Display>::fmt"],
        "{names:?}"
    );
    assert_eq!(
        one("demo::impl <Label as Display>"),
        ["demo::impl <Label as std::fmt::Display>"],
        "{names:?}"
    );
    // The generic arguments select between the twins.
    assert_eq!(
        one("demo::<Label as core::convert::From<A>>::from"),
        ["demo::<Label as From>::from"],
        "{names:?}"
    );
    assert_eq!(
        one("demo::<Label as From<B>>::from"),
        ["demo::<Label as core::convert::From>::from"],
        "{names:?}"
    );
    assert_eq!(one("demo::impl <demo::Label as From< A >>"), ["demo::impl <Label as From>"], "{names:?}");
    assert_eq!(one("demo::<Label as Into<A>>::from"), [] as [std::string::String; 0]);
    // A name with no `impl ` word is the impl block.
    assert_eq!(
        one("demo::<Label as From<B>>"),
        ["demo::impl <Label as core::convert::From>"],
        "{names:?}"
    );
    assert_eq!(
        one("demo::<Label as core::fmt::Display>"),
        ["demo::impl <Label as std::fmt::Display>"],
        "{names:?}"
    );
    // No arguments: each match.
    assert_eq!(one("demo::<Label as From>::from").len(), 2);
    // The text of the fact shows the arguments.
    let block = &ws.items["demo::impl <Label as From>"];
    assert_eq!(crate::trait_arguments(block).as_deref(), Some("A"));
    assert_eq!(crate::trait_arguments(&ws.items["demo::impl <Label as std::fmt::Display>"]), None);
    // No match: the message lists the names with the same last segment.
    assert_eq!(
        crate::name_hint("demo::Label::from", &ws),
        ". The nearest names: `demo::<Label as From>::from`, `demo::<Label as core::convert::From>::from`"
    );
}

// Batch 7c, part 1.1 (design 37.1).

// Batch 7c, part 1.2 (design 37.2).

// Batch 7c, part 1.3 (design 37.3).

// Batch 7c, part 3.3 (design 37.5).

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
    assert_eq!(checks::body_renames(&renames, &before, &after), renames);
    // A twin of a `cfg` with a number and a plain path in one key: the number goes.
    let renames = map(&[("demo::twin#1", "demo::twin#1")]);
    let (_c, one) = load_files(&[("Cargo.toml", MANIFEST), ("src/lib.rs", "pub fn twin() -> u8 {\n    1\n}\n")]);
    assert_eq!(
        checks::body_renames(&map(&[("demo::twin", "demo::twin")]), &one, &one),
        map(&[("demo::twin", "demo::twin")])
    );
    // Two twins have one body name (`demo::twin`): the key is not unique, and it stays as it is.
    assert_eq!(checks::body_renames(&renames, &before, &before), renames);
    let renames = map(&[("demo::twin#0", "demo::twin_x")]);
    assert_eq!(checks::body_renames(&renames, &before, &before), renames);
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

/// Batch 7c, part 6.1 (design 37.20): the rules of the build configuration read a list of an
/// item one time. An equal list of a different configuration adds nothing, so the facts of a
/// body that two configurations compile are those of one configuration.
#[test]
fn an_equal_list_of_a_body_is_read_one_time() {
    let mut seen = std::collections::HashMap::new();
    let list = |words: &[&str]| words.iter().map(std::string::ToString::to_string).collect::<Vec<String>>();
    assert!(crate::opaque::first_list(&mut seen, "demo::f", &list(&["cfg demo::A", "u8"])));
    assert!(!crate::opaque::first_list(&mut seen, "demo::f", &list(&["cfg demo::A", "u8"])));
    // A different list of the item, and the list of a different item, are new.
    assert!(crate::opaque::first_list(&mut seen, "demo::f", &list(&["u8"])));
    assert!(crate::opaque::first_list(&mut seen, "demo::g", &list(&["cfg demo::A", "u8"])));
    assert!(crate::opaque::first_list(&mut seen, "demo::f", &list(&[])));
    assert!(!crate::opaque::first_list(&mut seen, "demo::f", &list(&[])));
    assert!(!crate::opaque::first_list(&mut seen, "demo::f", &list(&["u8"])));
    // The rule itself: a second call of `note` and of `names` with the list changes no answer.
    let (_dir, workspace) = load("#[cfg(unix)]\npub struct A(u8);\n#[cfg(not(unix))]\npub struct A(u16);\npub fn f(a: A) -> A { a }\n");
    let state = |times: usize| {
        let opaque = crate::opaque::Opaque::new(&workspace, &workspace);
        let span = ("src/lib.rs".to_string(), 5);
        let names = [crate::ExpandedName {
            word: "A".into(),
            count: std::num::NonZeroUsize::MIN,
            line: 5,
            ..Default::default()
        }];
        for _ in 0..times {
            opaque.note(true, "demo::f", Some(&span), &list(&["touch demo::A"]));
            crate::OpaqueInputs::names(&opaque, true, "demo::f", Some(&span), &names);
        }
        let callee = crate::OpaqueInputs::callee(&opaque, true, "demo::f", Some(&span), &list(&["touch demo::A"]));
        let layout = crate::OpaqueInputs::layout(&opaque, true, "demo::f", Some(&span), &list(&["touch demo::A"]));
        (callee, layout)
    };
    assert_eq!(state(1), state(3));
}

// Batch 7d, part 4.1 (design 38.5): no line of the text output has more than 500 characters.
#[test]
fn a_long_line_is_cut_and_says_so() {
    let list: Vec<String> = (0..80).map(|n| format!("demo::item_{n}")).collect();
    let line = format!("      note: this body uses {}, which Semilla did not check", list.join(", "));
    let cut = views::fit_line(&line, "semilla expand --step 0");
    assert!(cut.chars().count() <= views::LINE_MAX, "{cut}");
    assert!(
        cut.starts_with("      note: this body uses demo::item_0, demo::item_1,")
            && cut.contains("items more; `semilla expand --step 0` shows the full line)")
            && cut.ends_with("demo::item_79, which Semilla did not check"),
        "{cut}"
    );
    let hidden: usize = cut
        .split(" (")
        .nth(1)
        .and_then(|rest| rest.split(' ').next())
        .and_then(|n| n.parse().ok())
        .unwrap();
    assert_eq!(hidden + cut.matches("demo::item_").count(), 80, "{cut}");
    let text = "x".repeat(900);
    let cut = views::fit_line(&text, "semilla expand --step 0");
    assert!(
        cut.chars().count() <= views::LINE_MAX && cut.contains("(500 characters more; `semilla expand --step 0` shows the full line)"),
        "{cut}"
    );
    assert_eq!(views::fit_line("short", "semilla expand --step 0"), "short");
}

// R66.10-6: a cut keeps each result word and its configurations; it cuts the list of the
// inlined callees (code names in backquotes) first. The negative case: a list with no code names
// keeps the old cut (its start and its end).
// rule+ R66.10-6
// rule- R66.10-6
#[test]
fn a_cut_keeps_each_result_word_and_cuts_the_list_of_code_names_first() {
    let callees: Vec<String> = (0..30).map(|n| format!("`shop::h{n}`")).collect();
    let start = format!(
        "    shop::scan (src/lib.rs:12): graph changes: +2 branches, +6 arrows, −3 arrows; {}",
        "no edit in the body; ".repeat(10)
    );
    let line = format!(
        "{start}equivalent in dev, no default features, all features, test (proved by SMT after inlining {})",
        callees.join(", ")
    );
    assert!(line.chars().count() > views::LINE_MAX);
    let cut = views::fit_line(&line, "semilla expand --step 0");
    assert!(cut.chars().count() <= views::LINE_MAX, "{cut}");
    assert!(
        cut.contains("equivalent in dev, no default features, all features, test (proved by SMT after inlining `shop::h0`"),
        "{cut}"
    );
    assert!(
        cut.contains("items more; `semilla expand --step 0` shows the full line) …, `shop::h29`)"),
        "{cut}"
    );
    assert!(cut.starts_with(&start), "{cut}");
    // The same line with no backquotes: the cut hides items of the list with no result.
    let plain = line.replace('`', "");
    let cut = views::fit_line(&plain, "semilla expand --step 0");
    assert!(
        cut.chars().count() <= views::LINE_MAX
            && cut.contains("equivalent in dev, no default features, all features, test (proved by SMT after inlining shop::h0"),
        "{cut}"
    );
    // A result with a long list of configurations and a long cause: the cut hides characters of
    // the text with no result, and each configuration stays.
    let configs = "dev, dev, no default features (libraries and binaries only), dev, all features, release, release, no default features (libraries and binaries only), release, all features";
    let line = format!(
        "      shop::table::Table::<T, A>::into_iter_from (src/table.rs:1435): reached through {}, not decided in {configs} (a cleanup path with a call: {} (src/table.rs:-1455))",
        "shop::table::Table::<T, A>::into_allocation".repeat(4),
        "self.into_allocation_of_the_table()".repeat(6)
    );
    let cut = views::fit_line(&line, "semilla expand --step 0");
    assert!(
        cut.chars().count() <= views::LINE_MAX && cut.contains(&format!("not decided in {configs} (a clean")) && cut.contains("characters more;"),
        "{cut}"
    );
    // A list of code names only: the cut of its first and its last items, as before.
    let names: Vec<String> = (0..80).map(|n| format!("`demo::item_{n}`")).collect();
    let line = format!("      through: {}", names.join(", "));
    let cut = views::fit_line(&line, "semilla expand --step 0");
    assert!(
        cut.starts_with("      through: `demo::item_0`, `demo::item_1`,") && cut.ends_with("`demo::item_78`, `demo::item_79`"),
        "{cut}"
    );
    let shown = cut.matches("`demo::item_").count();
    assert!(shown > 10 && cut.contains(&format!("({} items more;", 80 - shown)), "{cut}");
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
    assert_eq!(checks::body_renames(&renames, &before, &after), renames);
    let read: BTreeSet<String> = ["src/lib.rs", "src/sys/unix.rs"].iter().map(std::string::ToString::to_string).collect();
    assert_eq!(
        checks::body_renames_read(&renames, &before, &after, [Some(&read), Some(&read)]),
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
    assert_eq!(
        checks::find_item_by_range("src/lib.rs", (start, src.len() - 1), &ws).as_deref(),
        Some("demo::b")
    );
    assert_eq!(checks::find_item_by_range("src/lib.rs", (0, 23), &ws).as_deref(), Some("demo::a"));
    assert_eq!(checks::find_item_by_range("src/other.rs", (0, 23), &ws), None);
}

#[test]
fn the_branch_mark_counts_the_branch_points_the_targets_and_the_exits() {
    // Design 40.4.
    let switch = |targets: usize| MirElement {
        targets: Some(targets),
        ..Default::default()
    };
    let exit = MirElement {
        exit: true,
        ..Default::default()
    };
    assert_eq!(
        mirmap::branch_mark(&[vec![switch(2)], vec![switch(3)]]).as_deref(),
        Some("the compiled code of this edit changes its branches (1 → 1 branch point(s), 2 → 3 targets)")
    );
    assert_eq!(
        mirmap::branch_mark(&[vec![], vec![switch(2), exit]]).as_deref(),
        Some("the compiled code of this edit changes its branches (0 → 1 branch point(s), 0 → 2 targets; 0 → 1 exit(s))")
    );
    assert_eq!(mirmap::branch_mark(&[vec![switch(2)], vec![switch(2)]]), None);
}

// Batch 8c (design 41): the statement mapper, the refactoring facts, and their compare results.

#[test]
fn the_fold_key_has_no_compiled_data_and_the_folded_fact_joins_the_compiled_labels() {
    // [R123-5] Two facts with the same text fold also when their compare results, their notes,
    // or their branch marks differ: the folded fact has the worst result, each note, and the
    // branch mark. A fact with a different text stays apart.
    let branches = "the compiled code of this edit changes its branches (1 → 1 branch point(s), 2 → 3 targets)";
    let fact = |item: &str, compare: Compare, branch: bool| Fact {
        at: Some(format!("{item}/S0/cond").parse().unwrap()),
        part: "edit".into(),
        description: format!("changed operator `a > b` → `a >= b` at `{item}/S0/cond`"),
        status: "derived".into(),
        category: Category::Semantics,
        compare,
        branches: branch.then(|| branches.to_string()),
        note: branch.then(|| "a note of g".to_string()),
        ..Default::default()
    };
    let mut other = fact("demo::k", Compare::CodeEqual, false);
    other.description = "changed operator `a < b` → `a <= b` at `demo::k/S0/cond`".into();
    let mut facts = vec![
        fact("demo::f", Compare::CodeEqual, false),
        fact("demo::g", Compare::CodeDifferent, true),
        fact("demo::h", Compare::CodeEqual, false),
        other,
    ];
    let mut fact_of = vec![Some(0), Some(1), Some(2), Some(3)];
    edits::fold(&mut facts, &mut fact_of, |_| None);
    let texts: Vec<(&str, Compare, Option<&str>, Option<&str>)> = facts
        .iter()
        .map(|fact| (fact.description.as_str(), fact.compare, fact.branches.as_deref(), fact.note.as_deref()))
        .collect();
    assert_eq!(
        texts,
        [
            (
                "3 site(s): changed operator `a > b` → `a >= b`",
                Compare::CodeDifferent,
                Some(branches),
                Some("at `demo::g`: a note of g")
            ),
            ("changed operator `a < b` → `a <= b` at `demo::k/S0/cond`", Compare::CodeEqual, None, None),
        ],
        "{texts:#?}"
    );
    assert_eq!(fact_of, [Some(0), Some(0), Some(0), Some(1)]);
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
        let mut map = mirmap::MirMap::new(&ws, &ws, &[]);
        map.node(1, &("src/lib.rs".to_string(), start, start + "async + 5".len()))
            .map(|node| node.text)
    };
    assert_eq!(node(semilla_syntax::rs::Edition::Edition2015).as_deref(), Some("async + 5"));
    assert_ne!(
        node(semilla_syntax::rs::Edition::Edition2015),
        node(semilla_syntax::rs::Edition::Edition2021)
    );
}

#[test]
fn the_claims_of_an_extracted_or_an_inlined_variable_or_function_are_move() {
    // Design 44, FIX 4: one form gets one category. The derived facts of these forms are
    // `move` (design 41.7), so the claim ops are `move` too.
    for name in ["extract-variable", "inline-variable", "extract-function", "inline-function"] {
        assert_eq!(semilla_core::ops::op(name).and_then(|op| op.category), Some(Category::Move), "{name}");
    }
}

// Batch 8f fix round 1 (design 44).

// Batch 8g (design 45): the dependence in a body.

#[test]
fn a_changed_type_in_a_pattern_is_no_new_name_of_a_local() {
    // Design 45, safety 1: `let x: u32` → `let x: u16` gave "renamed local `u32` → `u16`" (8f),
    // and rule 7 of 36.1 gave it `code equal`. Only a name of the binding part is a new name.
    assert_eq!(hints::pattern_name_change("x: u32", "x: u16"), None);
    assert_eq!(hints::pattern_name_change("x: u32", "y: u32"), Some(("x".to_string(), "y".to_string())));
    assert_eq!(
        hints::pattern_name_change("(a, b): (u32, u32)", "(a, c): (u32, u32)"),
        Some(("b".to_string(), "c".to_string()))
    );
    assert_eq!(hints::pattern_name_change("mut x: Vec<T>", "mut x: Vec<U>"), None);
}

// ---- Batch 9a (design 50): the syntax tree model is the default ----

// ---- Batch 9a2 (design 51): the map of a rename is a map of the references to the item ----

// ---- Batch 9a3 (design 52): the own tokens of a node, a sure binding, a `use` line in a block ----

// Batch 9b (design 54): the facts of the agent, the gap list.

// Batch 9b4b, part P3 (design 56.1): the identity of an item has its target.

// Batch 9b4b, P1 and P2: the line diff of a step, and the membership rule of a tag.

// Batch 9b4b, P4 (design 56.2): each member of a block is an item.

// Batch 9b4b, part P5 (design 56.3): a module with a new source place.

// ---- Batch 9t2 (design 57.6): the tests of the decisions of 51.4 that had no test ----

// ----- Design 58: the comments of a changed item -----

// rule+ R86.1-6
#[test]
fn a_second_look_up_of_a_place_in_the_mir_map_gives_the_first_result() {
    let text = "pub fn g(a: u32) -> u32 {\n    a + 5\n}\n";
    let mut ws = Workspace::default();
    ws.rust_files.insert("src/lib.rs".into(), text.into());
    let mut map = mirmap::MirMap::new(&ws, &ws, &[]);
    let start = text.find("a + 5").unwrap();
    let place = ("src/lib.rs".to_string(), start, start + "a + 5".len());
    let first = map.node(1, &place);
    assert_eq!(first.as_ref().map(|node| node.text.as_str()), Some("a + 5"));
    assert_eq!(map.node(1, &place), first);
    assert_eq!(map.errors, 0);
}

// rule- R86.1-6
#[test]
fn a_second_look_up_of_a_bad_place_counts_a_second_map_error() {
    let text = "pub fn g(abc: u32) -> u32 {\n    abc + 5\n}\n";
    let mut ws = Workspace::default();
    ws.rust_files.insert("src/lib.rs".into(), text.into());
    let mut map = mirmap::MirMap::new(&ws, &ws, &[]);
    // A range that starts inside a name is a map error, also the second time.
    let start = text.find("bc + 5").unwrap();
    let place = ("src/lib.rs".to_string(), start, start + 2);
    assert_eq!(map.node(1, &place), None);
    assert_eq!(map.node(1, &place), None);
    assert_eq!(map.errors, 2);
    assert_eq!(map.examples.len(), 2);
    // Another place is a new look-up.
    let good = text.find("abc + 5").unwrap();
    assert!(map.node(1, &("src/lib.rs".to_string(), good, good + 3)).is_some());
}
