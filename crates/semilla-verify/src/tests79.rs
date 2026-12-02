//! Tests of design 79: the AST pass of the intent language (batch L1).

use std::collections::{BTreeMap, BTreeSet};

use semilla_core::{AstEntry, AstState, IntentFile, IntentResult, Step};
use semilla_syntax::Workspace;

use super::astmap::{ClaimCalls, CompiledClaims};
use super::*;

const MANIFEST: &str = "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n";

/// Loads a crate `demo` with the files of a list.
fn load_files(files: &[(&str, &str)]) -> (tempfile::TempDir, Workspace) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("Cargo.toml"), MANIFEST).unwrap();
    for (path, text) in files {
        let full = dir.path().join(path);
        std::fs::create_dir_all(full.parent().unwrap()).unwrap();
        std::fs::write(full, text).unwrap();
    }
    let ws = Workspace::load_for_tests(dir.path()).unwrap();
    (dir, ws)
}

/// A name record of `src/lib.rs` in the form of the driver, for a test: a definition for each
/// item of the tree (a field `T.f` is `T::f`), and a definition for the last name of each path of
/// a `use` line (its path); each other word with the name of one definition resolves to it,
/// and each word of `locals` names a local.
fn record_of(ws: &Workspace, locals: &[&str]) -> semilla_core::namerec::NameIndex {
    let text = ws.rust_files.get("src/lib.rs").cloned().unwrap_or_default();
    let found = crate::records::testing::words(&text);
    let mut defs: Vec<serde_json::Value> = Vec::new();
    let mut by_name: BTreeMap<String, usize> = BTreeMap::new();
    let mut idents: BTreeSet<usize> = BTreeSet::new();
    let mut use_ranges: Vec<(usize, usize)> = Vec::new();
    for (path, item) in &ws.items {
        let Some((_, start, end)) = ws.item_place(item) else {
            continue;
        };
        if item.kind == semilla_syntax::ItemKind::Use {
            use_ranges.push((start, end));
            // `use a::b::C;` and `use a::b::{C, D};`: each last name is a definition of another
            // crate.
            let line = item.signature.replace(' ', "");
            let target = line.trim_start_matches("use").trim_end_matches(';').to_string();
            let paths: Vec<String> = match target.split_once('{') {
                Some((prefix, rest)) => rest.trim_end_matches('}').split(',').map(|name| format!("{prefix}{name}")).collect(),
                None => vec![target.clone()],
            };
            for full in paths {
                let Some((_, last)) = full.rsplit_once("::") else { continue };
                if let Some((name_start, _, _)) = found.iter().rfind(|(s, _, word)| *s >= start && *s < end && word == last) {
                    let def = *by_name.entry(last.to_string()).or_insert_with(|| {
                        defs.push(serde_json::json!({"p": full, "n": last, "k": "struct"}));
                        defs.len() - 1
                    });
                    let _ = def;
                    idents.insert(*name_start);
                }
            }
            continue;
        }
        let name = path.rsplit(['.', ':']).next().unwrap_or(path).to_string();
        let Some((name_start, name_end, _)) = found.iter().find(|(s, _, word)| *s >= start && *s < end && *word == name) else {
            continue;
        };
        idents.insert(*name_start);
        by_name.entry(name.clone()).or_insert(defs.len());
        let kind = match item.kind {
            semilla_syntax::ItemKind::Fn => "function",
            semilla_syntax::ItemKind::Field => "field",
            semilla_syntax::ItemKind::Mod => "module",
            _ => "struct",
        };
        let vis = if item.vis.trim() == "pub" { "pub" } else { "" };
        defs.push(
            serde_json::json!({"p": path.replace('.', "::"), "n": name, "k": kind, "s": [0, start, end], "i": [0, name_start, name_end], "v": vis}),
        );
    }
    let mut paths: Vec<[i64; 4]> = crate::records::testing::local_paths(&text, locals);
    for (start, end, word) in &found {
        if idents.contains(start) {
            // The name of a `use` line resolves to its definition.
            if use_ranges.iter().any(|(s, e)| s <= start && start < e)
                && let Some(def) = by_name.get(word)
            {
                paths.push([0, crate::num::count_i64(*start), crate::num::count_i64(*end), crate::num::count_i64(*def)]);
            }
            continue;
        }
        if let Some(def) = by_name.get(word) {
            paths.push([0, crate::num::count_i64(*start), crate::num::count_i64(*end), crate::num::count_i64(*def)]);
        }
    }
    let record: semilla_core::namerec::Record = serde_json::from_value(serde_json::json!({"f": ["src/lib.rs"], "d": defs, "p": paths})).unwrap();
    semilla_core::namerec::NameIndex::new([("demo.lib.aaaa", &record)])
}

/// An oracle with the compiled claims of a test.
struct Claims(Option<Result<CompiledClaims, String>>);

impl BodyOracle for Claims {
    type Store = crate::NoStore;

    fn compare(&self, _: &Step, _: &BTreeMap<String, String>, _: &[String]) -> anyhow::Result<Vec<BodyComparison>> {
        Ok(Vec::new())
    }

    fn intent_anchors(&self, _: &Step) -> Option<Result<CompiledClaims, String>> {
        self.0.clone()
    }

    /// [R87.1-1] The compiler of the test accepts the first form of each template.
    fn check_templates(&self, _: &Step, asks: &[crate::template::Ask]) -> Option<Vec<crate::template::Verdict>> {
        Some(asks.iter().map(|_| Ok(0)).collect())
    }
}

/// The compiled claims of a test: the links (each path resolves to itself, unless a pair of the
/// list says otherwise) and the calls and field reads of each claim function of `claims.rs`.
fn compiled(links: &[(&str, Option<&str>)], functions: &[(&str, &[&str], &[&str])], fields: &[(&str, usize, &str, &str)]) -> CompiledClaims {
    let mut out = CompiledClaims::default();
    for (path, resolved) in links {
        out.links.insert(path.to_string(), resolved.map(str::to_string));
    }
    for (name, old, new) in functions {
        let calls = ClaimCalls {
            calls: [
                old.iter().map(std::string::ToString::to_string).collect(),
                new.iter().map(std::string::ToString::to_string).collect(),
            ],
            fields: Default::default(),
        };
        out.functions.insert(("claims.rs".to_string(), name.to_string()), calls);
    }
    for (name, side, ty, field) in fields {
        let entry = out.functions.entry(("claims.rs".to_string(), name.to_string())).or_default();
        entry.fields[*side].insert((ty.to_string(), String::new(), field.to_string()));
    }
    out
}

struct Run {
    outcome: StepOutcome,
    _dirs: (tempfile::TempDir, tempfile::TempDir),
}

impl Run {
    fn map(&self) -> &semilla_core::AstMap {
        self.outcome.report.ast.as_ref().expect("the AST map")
    }

    /// The entry of the node whose anchor text is `at` and whose change is `change`.
    fn entry(&self, change: &str, at: &str) -> &semilla_core::AstEntry {
        self.map()
            .entries
            .iter()
            .find(|entry| entry.change == change && entry.at == at)
            .unwrap_or_else(|| panic!("no entry {change} {at}: {:#?}", self.map().entries))
    }
}

/// Runs a step of the default mode with the files of each tree, the intent file `claims.rs`,
/// the compiled claims, and the name records.
fn run79(before: &[(&str, &str)], after: &[(&str, &str)], intent: Option<&str>, data: Option<Result<CompiledClaims, String>>, names: bool) -> Run {
    run79_front(before, after, intent, data, names.then_some(&[]), [Some(&[]), Some(&[])])
}

/// [`run79`] with the name record of each tree, where each word of `locals` names a local: the
/// fit of a pair of code reads the meaning of each name of the code from the compiler.
fn run79_fit(before: &[(&str, &str)], after: &[(&str, &str)], intent: &str, data: Option<Result<CompiledClaims, String>>, locals: &[&str]) -> Run {
    run79_front(before, after, Some(intent), data, Some(locals), [Some(&[]), Some(&[])])
}

/// The names of the `use` lines of a test record: a module, a name, and the def path of its item.
type UseNames<'a> = &'a [(&'a str, &'a str, &'a str)];

/// [`run79`] with the front end record that the test wants the compiler to give for each tree:
/// the items of the tree and the names of its `use` lines (`records::testing::give_front`), or
/// no record (`None`: a check with no data of a build, or a version before its build).
fn run79_front(
    before: &[(&str, &str)],
    after: &[(&str, &str)],
    intent: Option<&str>,
    data: Option<Result<CompiledClaims, String>>,
    names: Option<&[&str]>,
    front: [Option<UseNames<'_>>; 2],
) -> Run {
    let (d1, old) = load_files(before);
    let (d2, new) = load_files(after);
    if let Some(locals) = names {
        old.names.set(Some(std::sync::Arc::new(record_of(&old, locals))));
        new.names.set(Some(std::sync::Arc::new(record_of(&new, locals))));
    }
    for (tree, names) in [&old, &new].into_iter().zip(front) {
        if let Some(names) = names {
            crate::records::testing::give_front(tree, names);
        }
    }
    check79([(d1, old), (d2, new)], intent, data)
}

/// `run79` with the record of the compiler for each tree (`records[0]` before the step).
fn run79_compiled(before: &[(&str, &str)], after: &[(&str, &str)], intent: Option<&str>, records: [crate::records::testing::Compiled; 2]) -> Run {
    let (old, new) = (load_files(before), load_files(after));
    records[0].give(&old.1);
    records[1].give(&new.1);
    check79([old, new], intent, None)
}

/// The check of the step of `run79` on the two loaded trees.
fn check79(trees: [(tempfile::TempDir, Workspace); 2], intent: Option<&str>, data: Option<Result<CompiledClaims, String>>) -> Run {
    let [(d1, old), (d2, new)] = trees;
    let mut step = Step {
        index: 0,
        intent: "test".into(),
        claims: Vec::new(),
        tree_before: "a".into(),
        tree_after: "b".into(),
        reasons: BTreeMap::default(),
        syntax_only: true,
        build_check: None,
        agent: semilla_core::AgentFacts::default(),
        tags: Vec::new(),
        configurations: None,
    };
    if let Some(text) = intent {
        step.agent.intent = vec![IntentFile {
            path: "claims.rs".into(),
            text: text.into(),
        }];
    }
    let outcome = verify_step_with(
        &StepInput {
            step: &step,
            before: &old,
            after: &new,
        },
        &Claims(data),
        &NoOracle,
        true,
    );
    Run { outcome, _dirs: (d1, d2) }
}

/// [R92.3-1] True for a node that the AST pass maps by no rule (design 79): it stays "not
/// mapped" with its request, or (design 92) a syntax-only node with no partner is an addition or
/// a removal with who reaches it.
fn open(entry: &AstEntry) -> bool {
    entry.state == AstState::NotMapped || entry.rule == "R92.3-1"
}

fn lib(text: &str) -> Vec<(&'static str, String)> {
    vec![("src/lib.rs", text.to_string())]
}

fn files<'a>(list: &'a [(&'static str, String)]) -> Vec<(&'static str, &'a str)> {
    list.iter().map(|(path, text)| (*path, text.as_str())).collect()
}

const OLD: &str = "pub fn f(x: u32) -> u32 {\n    let a = x + 1;\n    a\n}\n\npub fn g(x: u32) -> u32 {\n    x * 2\n}\n";
const NEW: &str = "/// The next value.\npub fn f(x: u32) -> u32 {\n    let a = x + 1;\n    let b = a + 0;\n    b\n}\n\npub fn g(x: u32) -> u32 {\n    let z = 3;\n    x * 2\n}\n";

const CLAIM_F: &str = "use semilla_intent::prelude::*;\n#[same(demo::f)]\nfn f_same(x: u32) -> bool { before::demo::f(x) == after::demo::f(x) }\n";

fn f_links() -> CompiledClaims {
    compiled(
        &[("before::demo::f", Some("before::demo::f")), ("after::demo::f", Some("after::demo::f"))],
        &[("f_same", &["demo::f"], &["demo::f"])],
        &[],
    )
}

// rule+ R79.1-1
#[test]
fn each_changed_node_has_exactly_one_entry_and_the_counts_add_up() {
    let run = run79(&files(&lib(OLD)), &files(&lib(NEW)), None, None, false);
    let map = run.map();
    let nodes: Vec<&semilla_syntax::Edit> = run.outcome.edits.iter().filter(|edit| astmap::is_node(edit)).collect();
    assert_eq!(map.nodes, nodes.len());
    assert_eq!(map.entries.len(), nodes.len(), "{:#?}", map.entries);
    assert_eq!(
        map.count(AstState::Claim) + map.count(AstState::Semilla) + map.count(AstState::NotMapped),
        map.nodes
    );
    // The entries are in the order of the syntax diff: entry I is node I.
    for (entry, edit) in map.entries.iter().zip(&nodes) {
        assert_eq!(entry.at, edit.anchor().unwrap().to_string());
    }
    assert!(map.line().starts_with("AST changes: 0 mapped by claims, "), "{}", map.line());
}

// rule- R79.1-1
#[test]
fn a_file_edit_is_not_a_node_of_the_ast_diff() {
    let old = [("src/lib.rs", OLD), ("README.md", "old\n")];
    let new = [("src/lib.rs", OLD), ("README.md", "new\n")];
    let run = run79(&old, &new, None, None, false);
    assert!(
        run.outcome.edits.iter().any(|edit| edit.kind == semilla_syntax::EditKind::FileChanged),
        "{:#?}",
        run.outcome.edits
    );
    assert_eq!(run.map().nodes, 0);
    assert_eq!(run.map().entries, [] as [semilla_core::AstEntry; 0]);
}

// rule+ R79.2-1
// rule+ R79.2-3
#[test]
fn a_compiled_claim_anchors_its_item_and_maps_each_node_inside_it() {
    let run = run79(&files(&lib(OLD)), &files(&lib(NEW)), Some(CLAIM_F), Some(Ok(f_links())), false);
    // The added `let` and the new tail of `f`, and its docs: mapped by the claim.
    let added = run.entry("added", "demo::f/S1");
    assert_eq!((added.state, added.by.as_str(), added.rule.as_str()), (AstState::Claim, "i1", "R79.2-3"));
    assert_eq!(run.entry("changed", "demo::f").state, AstState::Claim);
    assert!(
        run.map().anchors.iter().any(|line| line == "i1: same `demo::f` → `demo::f`"),
        "{:?}",
        run.map().anchors
    );
}

// rule+ R79.2-3
#[test]
fn an_anchor_of_a_type_maps_the_nodes_inside_it() {
    // A type has no call: its scope path is the anchor, and it maps each field of the type.
    let intent = "use semilla_intent::prelude::*;\n#[change(demo::Cart)]\nfn cart_changes(b: &before::demo::Cart, a: &after::demo::Cart) -> bool { let _ = (b, a); true }\n";
    let data = compiled(
        &[
            ("before::demo::Cart", Some("before::demo::Cart")),
            ("after::demo::Cart", Some("after::demo::Cart")),
        ],
        &[("cart_changes", &[], &[])],
        &[],
    );
    let run = run79(&files(&lib(OLD_T)), &files(&lib(NEW_T)), Some(intent), Some(Ok(data)), false);
    let extra = run.entry("added", "demo::Cart.extra");
    assert_eq!(
        (extra.state, extra.by.as_str(), extra.rule.as_str()),
        (AstState::Claim, "i1", "R79.2-3"),
        "{extra:?}"
    );
}

// rule- R79.2-3
#[test]
fn an_anchor_does_not_map_a_node_of_another_item() {
    let run = run79(&files(&lib(OLD)), &files(&lib(NEW)), Some(CLAIM_F), Some(Ok(f_links())), false);
    let other = run.entry("added", "demo::g/S0");
    assert!(open(other), "{other:?}");
    assert!(other.template.starts_with("#[same(demo::g)] fn g(x: u32) -> bool"), "{}", other.template);
}

// rule+ R79.2-1
#[test]
fn a_call_of_a_generic_claim_anchors_the_definition_with_its_parameters() {
    assert_eq!(astmap::no_args("bitflags::iter::IterNamed::<B>::new"), "bitflags::iter::IterNamed::new");
    assert_eq!(
        astmap::no_args("<bitflags::iter::IterNamed<B> as core::iter::traits::iterator::Iterator>::next"),
        "<bitflags::iter::IterNamed as core::iter::traits::iterator::Iterator>::next"
    );
    // The claim calls the instance `demo::Bag::<u8>::new`; rustc resolves the scope to the
    // definition `demo::Bag::<T>::new`.
    let old = "pub struct Bag<T>(Vec<T>);\nimpl<T> Bag<T> {\n    pub fn new() -> Self {\n        Bag(Vec::new())\n    }\n}\n";
    let new =
        "pub struct Bag<T>(Vec<T>);\nimpl<T> Bag<T> {\n    pub fn new() -> Self {\n        let _marker = 1u8;\n        Bag(Vec::new())\n    }\n}\n";
    let (_dir, tree) = load_files(&[("src/lib.rs", new)]);
    let method = tree.items.keys().find(|path| path.ends_with("::new")).unwrap().clone();
    let intent = "use semilla_intent::prelude::*;\n#[same(demo::Bag::new)]\nfn bag_new() -> bool { let _ = (before::demo::Bag::<u8>::new(), after::demo::Bag::<u8>::new()); true }\n";
    let def_old = format!("before::{}", method.replace("::new", "::<T>::new"));
    let def_new = format!("after::{}", method.replace("::new", "::<T>::new"));
    let call = method.replace("::new", "::<u8>::new");
    let data = compiled(
        &[
            ("before::demo::Bag::new", Some(def_old.as_str())),
            ("after::demo::Bag::new", Some(def_new.as_str())),
        ],
        &[("bag_new", &[call.as_str()], &[call.as_str()])],
        &[],
    );
    let run = run79(&[("src/lib.rs", old)], &[("src/lib.rs", new)], Some(intent), Some(Ok(data)), true);
    let inserted = run.entry("added", &format!("{method}/S0"));
    assert_eq!((inserted.state, inserted.by.as_str()), (AstState::Claim, "i1"), "{:?}", run.map().anchors);
}

// rule- R79.2-1
#[test]
fn the_anchor_of_pass_a_comes_from_the_item_tree_and_rustc_names_the_same_item() {
    // [R106.15-1] No compiled claims: pass A resolves the scope with the item tree.
    let run = run79(&files(&lib(OLD)), &files(&lib(NEW)), Some(CLAIM_F), None, false);
    let inserted = run.entry("added", "demo::f/S1");
    assert_eq!((inserted.state, inserted.by.as_str()), (AstState::Claim, "i1"), "{:?}", run.map().anchors);
    assert!(run.map().gap.is_none(), "{:?}", run.map().gap);
    // Negative: rustc resolves the scope text `demo::f` to `demo::g`, and the item tree to
    // `demo::f`: an error that names the two, and no anchor.
    let data = compiled(
        &[("before::demo::f", Some("before::demo::g")), ("after::demo::f", Some("after::demo::g"))],
        &[("f_same", &["demo::g"], &["demo::g"])],
        &[],
    );
    let run = run79(&files(&lib(OLD)), &files(&lib(NEW)), Some(CLAIM_F), Some(Ok(data)), false);
    assert!(open(run.entry("added", "demo::f/S1")));
    assert_ne!(run.entry("added", "demo::g/S0").state, AstState::Claim);
    assert!(
        run.map()
            .errors
            .iter()
            .any(|line| line.contains("names `demo::f` in the item tree of the old version and `demo::g` for rustc")),
        "{:?}",
        run.map().errors
    );
    // A property that does not call the new version gives no anchor of it.
    let data = compiled(
        &[("before::demo::f", Some("before::demo::f")), ("after::demo::f", Some("after::demo::f"))],
        &[("f_same", &["demo::f"], &[])],
        &[],
    );
    let run = run79(&files(&lib(OLD)), &files(&lib(NEW)), Some(CLAIM_F), Some(Ok(data)), false);
    assert!(
        run.map().anchors.iter().any(|line| line.contains("does not call `after::demo::f`")),
        "{:?}",
        run.map().anchors
    );
    assert!(
        run.map().anchors.iter().any(|line| line == "i1: same `demo::f` → (none)"),
        "{:?}",
        run.map().anchors
    );
}

#[test]
fn pass_a_follows_a_use_line_and_a_cfg_condition_waits_for_the_compiled_check() {
    // [R106.15-1] [R112.2-1] The scope `demo::f` names `demo::inner::f` through a `use` line:
    // the record of the compiler gives the name, with no compiled claims.
    let old = "mod inner {\n    pub fn f(x: u32) -> u32 {\n        x\n    }\n}\npub use inner::f;\n";
    let new = "mod inner {\n    pub fn f(x: u32) -> u32 {\n        let y = x;\n        y\n    }\n}\npub use inner::f;\n";
    let reexport: &[(&str, &str, &str)] = &[("demo", "f", "demo::inner::f")];
    let run = run79_front(
        &[("src/lib.rs", old)],
        &[("src/lib.rs", new)],
        Some(CLAIM_F),
        None,
        None,
        [Some(reexport); 2],
    );
    let inserted = run.entry("added", "demo::inner::f/S0");
    assert_eq!((inserted.state, inserted.by.as_str()), (AstState::Claim, "i1"), "{:?}", run.map().anchors);
    // Negative: the `use` line alone gives no item. With a record that has no name for it, and
    // with no record (a check with no data of a build), the statement maps no node and waits
    // for the compiled check.
    for front in [Some(&[][..]), None] {
        let run = run79_front(&[("src/lib.rs", old)], &[("src/lib.rs", new)], Some(CLAIM_F), None, None, [front; 2]);
        assert_ne!(run.entry("added", "demo::inner::f/S0").state, AstState::Claim, "{:?}", run.map().anchors);
        assert!(
            run.map()
                .notes
                .iter()
                .any(|note| note.contains("the scope `demo::f` of a statement waits for the compiled check (R106.15-1)")),
            "{:?}",
            run.map().notes
        );
    }
}

const OLD_ADD: &str = "pub fn f(x: u32) -> u32 {\n    x + 1\n}\n";
const NEW_ADD: &str = "pub fn f(x: u32) -> u32 {\n    x + 1\n}\n\npub fn g(x: u32) -> u32 {\n    f(x) * 2\n}\n";

// rule+ R79.2-2
#[test]
fn an_anchor_whose_node_and_kind_fit_is_no_error() {
    let intent = "use semilla_intent::prelude::*;\n#[new(demo::g)]\nfn g_new(x: u32) -> bool { after::demo::g(x) == after::demo::f(x) * 2 }\n";
    let data = compiled(
        &[("after::demo::g", Some("after::demo::g"))],
        &[("g_new", &[], &["demo::g", "demo::f"])],
        &[],
    );
    let run = run79(&files(&lib(OLD_ADD)), &files(&lib(NEW_ADD)), Some(intent), Some(Ok(data)), false);
    assert!(run.map().errors.is_empty(), "{:?}", run.map().errors);
    assert_eq!(run.entry("added", "demo::g").state, AstState::Claim);
}

// rule- R79.2-2
#[test]
fn an_anchor_that_does_not_fit_is_an_error_of_its_claim_with_the_place_and_the_expected_kind() {
    // `#[new]` on an item of the two trees.
    let intent = "use semilla_intent::prelude::*;\n#[new(demo::f)]\nfn f_new(x: u32) -> bool { after::demo::f(x) == x + 1 }\n";
    let data = compiled(&[("after::demo::f", Some("after::demo::f"))], &[("f_new", &[], &["demo::f"])], &[]);
    let run = run79(&files(&lib(OLD_ADD)), &files(&lib(NEW_ADD)), Some(intent), Some(Ok(data)), false);
    assert_eq!(run.map().errors.len(), 1, "{:?}", run.map().errors);
    assert!(
        run.map().errors[0].starts_with("i1 claims.rs:2:7: [S0120] `#[new(demo::f)]` expects an item that the step adds"),
        "{}",
        run.map().errors[0]
    );
    let claim = run.outcome.report.intent_claims.iter().find(|claim| claim.id == "i1").unwrap();
    assert_eq!(claim.result, IntentResult::Error, "{claim:?}");
    assert!(!run.outcome.report.accepted());
    // A relation of a function: the expected kind is a type.
    let intent = "use semilla_intent::prelude::*;\n#[relation(before::demo::f, after::demo::f)]\nfn rel(b: u32, a: u32) -> bool { a == b }\n";
    let data = compiled(
        &[("before::demo::f", Some("before::demo::f")), ("after::demo::f", Some("after::demo::f"))],
        &[],
        &[],
    );
    let run = run79(&files(&lib(OLD_ADD)), &files(&lib(NEW_ADD)), Some(intent), Some(Ok(data)), false);
    assert!(
        run.map().errors.iter().any(|error| error.contains("a relation expects a type")),
        "{:?}",
        run.map().errors
    );
    // A definition with no node in a tree with a name record (an item that a macro makes).
    let intent = "use semilla_intent::prelude::*;\n#[same(demo::made)]\nfn made() {}\n";
    let data = compiled(
        &[
            ("before::demo::made", Some("before::demo::made")),
            ("after::demo::made", Some("after::demo::made")),
        ],
        &[],
        &[],
    );
    let run = run79(&files(&lib(OLD_ADD)), &files(&lib(NEW_ADD)), Some(intent), Some(Ok(data)), true);
    assert!(
        run.map()
            .errors
            .iter()
            .any(|error| error.contains("has no node of it; expected an item of the source")),
        "{:?}",
        run.map().errors
    );
}

const OLD_T: &str = "pub struct Cart {\n    pub items: Vec<u32>,\n}\n\npub fn total(c: &Cart) -> u32 {\n    c.items.iter().sum()\n}\n";
const NEW_T: &str = "pub struct Cart {\n    pub entries: Vec<u64>,\n    pub extra: bool,\n}\n\npub fn total(c: &Cart) -> u32 {\n    c.entries.iter().sum::<u64>() as u32\n}\n";

// rule+ R79.2-4
#[test]
fn a_relation_maps_the_two_types_and_each_field_that_it_reads() {
    let intent = "use semilla_intent::prelude::*;\n#[relation(before::demo::Cart, after::demo::Cart)]\nfn cart(b: &before::demo::Cart, a: &after::demo::Cart) -> bool { a.entries.len() == b.items.len() }\n";
    let data = compiled(
        &[
            ("before::demo::Cart", Some("before::demo::Cart")),
            ("after::demo::Cart", Some("after::demo::Cart")),
        ],
        &[],
        &[("cart", 0, "demo::Cart", "items"), ("cart", 1, "demo::Cart", "entries")],
    );
    let run = run79(&files(&lib(OLD_T)), &files(&lib(NEW_T)), Some(intent), Some(Ok(data)), false);
    assert!(run.map().errors.is_empty(), "{:?}", run.map().errors);
    for entry in run
        .map()
        .entries
        .iter()
        .filter(|entry| entry.at == "demo::Cart.items" || entry.at == "demo::Cart.entries" || entry.at == "demo::Cart")
    {
        assert_eq!((entry.state, entry.rule.as_str()), (AstState::Claim, "R79.2-4"), "{entry:?}");
    }
    assert!(
        run.map()
            .anchors
            .iter()
            .any(|line| line.contains("reads `demo::Cart.items` | `demo::Cart.entries`")),
        "{:?}",
        run.map().anchors
    );
}

// rule- R79.2-4
#[test]
fn a_relation_does_not_map_a_field_that_it_does_not_read() {
    let intent = "use semilla_intent::prelude::*;\n#[relation(before::demo::Cart, after::demo::Cart)]\nfn cart(b: &before::demo::Cart, a: &after::demo::Cart) -> bool { a.entries.len() == b.items.len() }\n";
    let data = compiled(
        &[
            ("before::demo::Cart", Some("before::demo::Cart")),
            ("after::demo::Cart", Some("after::demo::Cart")),
        ],
        &[],
        &[("cart", 0, "demo::Cart", "items"), ("cart", 1, "demo::Cart", "entries")],
    );
    let run = run79(&files(&lib(OLD_T)), &files(&lib(NEW_T)), Some(intent), Some(Ok(data)), false);
    let extra = run.entry("added", "demo::Cart.extra");
    assert_ne!(extra.state, AstState::Claim, "{extra:?}");
    // A read of a type that is not a type of the relation maps nothing.
    let data = compiled(
        &[
            ("before::demo::Cart", Some("before::demo::Cart")),
            ("after::demo::Cart", Some("after::demo::Cart")),
        ],
        &[],
        &[("cart", 1, "demo::Other", "extra")],
    );
    let run = run79(&files(&lib(OLD_T)), &files(&lib(NEW_T)), Some(intent), Some(Ok(data)), false);
    assert_ne!(run.entry("added", "demo::Cart.extra").state, AstState::Claim);
}

const OLD_M: &str = "pub fn f(x: u32) -> u32 {\n    let a = x + 1;\n    let b = x * 3;\n    a + b + 7\n}\n";
const NEW_M: &str = "pub fn f(x: u32) -> u32 {\n    let b = x * 3;\n    let a = x + 1;\n    a + b + 8\n}\n";

// rule+ R79.3-1
#[test]
fn the_matcher_maps_a_node_with_a_partner() {
    let run = run79(&files(&lib(OLD_M)), &files(&lib(NEW_M)), None, None, false);
    let moved: Vec<_> = run.map().entries.iter().filter(|entry| entry.change == "moved").collect();
    assert!(!moved.is_empty(), "{:#?}", run.map().entries);
    assert!(
        moved.iter().all(|entry| entry.state == AstState::Semilla && entry.rule == "R79.3-1"),
        "{moved:?}"
    );
    let literal = run.map().entries.iter().find(|entry| entry.node == "literal").expect("a changed literal");
    assert_eq!((literal.state, literal.by.as_str()), (AstState::Semilla, "a pair at one place"));
}

// rule- R79.3-1
#[test]
fn a_node_with_no_partner_is_not_mapped_by_the_matcher() {
    let run = run79(&files(&lib(OLD)), &files(&lib(NEW)), None, None, false);
    let added = run.entry("added", "demo::f/S1");
    assert_eq!((added.state, added.rule.as_str()), (AstState::Semilla, "R92.3-1"));
}

const NEW_DOC: &str = "/// The next value.\npub fn f(x: u32) -> u32 {\n    // one more\n    let a = x + 1;\n    a\n}\n\npub fn g(x: u32) -> u32 {\n    x * 2\n}\n\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn t() {\n        assert_eq!(super::f(1), 2);\n    }\n}\n";

// rule+ R79.3-2
#[test]
fn a_doc_a_comment_and_test_code_are_mapped_by_semilla() {
    // The compiler: only the test build compiles the module `tests`.
    let tested = crate::records::testing::Compiled {
        all_public: true,
        test_only: &["demo::tests"],
        ..Default::default()
    };
    let run = run79_compiled(&files(&lib(OLD)), &files(&lib(NEW_DOC)), None, [tested, tested]);
    assert!(
        run.map().entries.iter().all(|entry| entry.state == AstState::Semilla),
        "{:#?}",
        run.map().entries
    );
    let test = run.entry("added", "demo::tests::t");
    assert_eq!(
        (test.rule.as_str(), test.by.as_str()),
        ("R79.3-2", "test, bench, or example code: no claim names it")
    );
    assert!(
        run.map().entries.iter().any(|entry| entry.node == "docs" && entry.rule == "R79.3-2"),
        "{:#?}",
        run.map().entries
    );
}

// rule- R79.3-2
#[test]
fn a_statement_of_code_that_is_not_a_test_is_not_mapped_by_the_rule_of_no_code() {
    let new = NEW_DOC.replace("    a\n}\n\npub fn g", "    let c = 1;\n    a\n}\n\npub fn g");
    let run = run79(&files(&lib(OLD)), &files(&lib(&new)), None, None, false);
    assert!(
        run.map().entries.iter().any(|entry| entry.at.starts_with("demo::f/") && open(entry)),
        "{:#?}",
        run.map().entries
    );
}

const OLD_R: &str = "pub fn f(x: u32) -> u32 {\n    helper(x)\n}\n\nfn helper(x: u32) -> u32 {\n    x + 1\n}\n\nfn dead_a(x: u32) -> u32 {\n    dead_b(x)\n}\n\nfn dead_b(x: u32) -> u32 {\n    dead_a(x)\n}\n\npub fn api(x: u32) -> u32 {\n    x\n}\n";
const NEW_R: &str = "pub fn f(x: u32) -> u32 {\n    x + 1\n}\n";

// rule+ R79.3-3
#[test]
fn a_removed_item_with_no_reader_is_mapped_by_semilla() {
    for names in [false, true] {
        let run = run79(&files(&lib(OLD_R)), &files(&lib(NEW_R)), None, None, names);
        // Two removed items that read only each other have no reader.
        for at in ["demo::dead_a", "demo::dead_b"] {
            let entry = run.entry("removed", at);
            assert_eq!(
                (entry.state, entry.rule.as_str()),
                (AstState::Semilla, "R79.3-3"),
                "names: {names}: {entry:?}"
            );
        }
    }
}

// rule- R79.3-3
#[test]
fn a_removed_item_with_a_reader_or_a_public_item_is_not_mapped() {
    for names in [false, true] {
        let run = run79(&files(&lib(OLD_R)), &files(&lib(NEW_R)), None, None, names);
        // `helper` has a reader in the old tree (`f`); `api` is public.
        for at in ["demo::helper", "demo::api"] {
            let entry = run.entry("removed", at);
            assert!(open(entry), "names: {names}: {entry:?}");
            assert!(entry.template.starts_with("#[removed("), "{}", entry.template);
        }
    }
}

const OLD_A: &str = "pub fn f(x: u32) -> u32 {\n    x + 1\n}\n";
const NEW_A: &str = "pub fn f(x: u32) -> u32 {\n    outer(x)\n}\n\nfn outer(x: u32) -> u32 {\n    inner(x)\n}\n\nfn inner(x: u32) -> u32 {\n    x + 1\n}\n\npub fn extra(x: u32) -> u32 {\n    x * 2\n}\n";

// rule+ R79.3-4
#[test]
fn an_added_item_that_no_old_code_reaches_is_mapped_by_semilla() {
    for names in [false, true] {
        let run = run79(&files(&lib(OLD_A)), &files(&lib(NEW_A)), None, None, names);
        let entry = run.entry("added", "demo::extra");
        assert_eq!(
            (entry.state, entry.rule.as_str()),
            (AstState::Semilla, "R79.3-4"),
            "names: {names}: {entry:?}"
        );
    }
}

// rule- R79.3-4
#[test]
fn an_added_item_that_a_changed_body_reaches_is_not_mapped_also_through_another_added_item() {
    for names in [false, true] {
        let run = run79(&files(&lib(OLD_A)), &files(&lib(NEW_A)), None, None, names);
        for at in ["demo::outer", "demo::inner"] {
            let entry = run.entry("added", at);
            assert!(open(entry), "names: {names}: {entry:?}");
            assert!(entry.template.starts_with(&format!("#[new({at})] fn ")), "{}", entry.template);
        }
    }
}

const OLD_U: &str = "pub fn f(x: u32) -> u32 {\n    x + 1\n}\n\npub fn g() -> u32 {\n    7\n}\n";
const NEW_U: &str = "use std::collections::BTreeMap;\nuse std::collections::HashSet;\nuse std::collections::BTreeSet;\n\npub fn f(x: u32) -> u32 {\n    let s: HashSet<u32> = HashSet::new();\n    x + 1 + s.len() as u32\n}\n\npub fn g() -> u32 {\n    let s: BTreeSet<u32> = BTreeSet::new();\n    7 + s.len() as u32\n}\n";

// rule+ R79.3-5
#[test]
fn an_unused_use_line_and_a_use_line_of_changed_readers_are_mapped_by_semilla() {
    let run = run79(&files(&lib(OLD_U)), &files(&lib(NEW_U)), None, None, true);
    let states: Vec<(AstState, String)> = run
        .map()
        .entries
        .iter()
        .filter(|entry| entry.node == "`use` line")
        .map(|entry| (entry.state, entry.by.clone()))
        .collect();
    assert_eq!(states.len(), 3, "{:#?}", run.map().entries);
    // `BTreeMap` has no reader; `HashSet` and `BTreeSet` have readers that change (`f`, `g`).
    assert_eq!(
        states
            .iter()
            .filter(|(state, by)| *state == AstState::Semilla && by == "an unused `use` line (the name record)")
            .count(),
        1,
        "{states:?}"
    );
    assert_eq!(
        states
            .iter()
            .filter(|(state, by)| *state == AstState::Semilla && by.starts_with("a part of the changes of its readers"))
            .count(),
        2,
        "{states:?}"
    );
}

// rule+ R79.3-5
#[test]
fn a_use_line_that_only_moves_names_between_the_lines_of_its_module_is_mapped_by_semilla() {
    let old = "use std::collections::{BTreeMap, HashMap};\n\npub fn g() -> usize {\n    HashMap::<u8, u8>::new().len() + BTreeMap::<u8, u8>::new().len()\n}\n";
    let new = "use std::collections::BTreeMap;\nuse std::collections::HashMap;\n\npub fn g() -> usize {\n    HashMap::<u8, u8>::new().len() + BTreeMap::<u8, u8>::new().len()\n}\n";
    let run = run79(&[("src/lib.rs", old)], &[("src/lib.rs", new)], None, None, true);
    let lines: Vec<_> = run.map().entries.iter().filter(|entry| entry.node == "`use` line").collect();
    assert_eq!(lines.len(), 3, "{:#?}", run.map().entries);
    for entry in lines {
        assert_eq!(
            (entry.state, entry.by.as_str()),
            (
                AstState::Semilla,
                "a new form of the `use` lines: each name of the line stays imported in its module"
            ),
            "{entry:?}"
        );
    }
}

// rule- R79.3-5
#[test]
fn a_use_line_with_an_unchanged_reader_or_with_no_name_record_is_not_mapped() {
    // The new line gives `Set` to `g`, which does not change (the old tree had the name from a
    // glob): the line changes the meaning of a name of an unchanged item.
    let old = "mod inner {\n    pub struct Set;\n    impl Set {\n        pub fn size(&self) -> u32 { 1 }\n    }\n}\nuse inner::*;\n\npub fn g() -> u32 {\n    Set.size()\n}\n";
    let new = "mod inner {\n    pub struct Set;\n    impl Set {\n        pub fn size(&self) -> u32 { 1 }\n    }\n}\nuse inner::*;\nuse inner::Set;\n\npub fn g() -> u32 {\n    Set.size()\n}\n";
    let run = run79(&[("src/lib.rs", old)], &[("src/lib.rs", new)], None, None, true);
    let line = run.map().entries.iter().find(|entry| entry.node == "`use` line").expect("the added line");
    assert!(open(line), "{line:?}");
    assert!(line.template.contains("`demo::g`"), "{}", line.template);
    // No name record: Semilla cannot find the readers.
    let run = run79(&files(&lib(OLD_U)), &files(&lib(NEW_U)), None, None, false);
    for entry in run.map().entries.iter().filter(|entry| entry.node == "`use` line") {
        assert!(open(entry), "{entry:?}");
        assert!(entry.template.contains("no name record"), "{}", entry.template);
    }
}

// rule+ R79.4-1
#[test]
fn the_pass_is_polynomial_on_a_large_step() {
    let mut old = String::new();
    let mut new = String::new();
    for index in 0..300 {
        let _ = write!(old, "pub fn old_{index}(x: u32) -> u32 {{\n    let a = x + {index};\n    a\n}}\n");
        let _ = write!(
            new,
            "pub fn new_{index}(x: u32) -> u32 {{\n    let a = x * {index};\n    let b = a + 1;\n    b\n}}\n"
        );
    }
    let started = std::time::Instant::now();
    let run = run79(&[("src/lib.rs", &old)], &[("src/lib.rs", &new)], None, None, true);
    let took = started.elapsed();
    assert_eq!(run.map().entries.len(), run.map().nodes);
    assert!(run.map().nodes >= 600, "{}", run.map().nodes);
    // The full step (the load, the diff, the facts, and the pass) of 600 items, under load.
    assert!(took.as_secs() < 120, "{took:?}");
}

// rule- R79.4-1
#[test]
fn the_pass_does_not_search_for_a_pair_that_the_matcher_does_not_give() {
    // A deleted and an inserted statement at one place with no common token: a search for an
    // optimal map could pair them; the pass keeps two entries that are not mapped.
    let old = "pub fn f(x: u32) -> u32 {\n    x + 1\n}\n";
    let new = "pub fn f(x: u32) -> u32 {\n    helper_value()\n}\n\nfn helper_value() -> u32 {\n    9\n}\n";
    let run = run79(&[("src/lib.rs", old)], &[("src/lib.rs", new)], None, None, false);
    let tail: Vec<_> = run.map().entries.iter().filter(|entry| entry.at == "demo::f/tail").collect();
    assert_eq!(tail.len(), 2, "{:#?}", run.map().entries);
    assert!(tail.iter().all(|entry| open(entry)), "{tail:?}");
}

// rule+ R79.5-1
#[test]
fn a_node_that_is_not_mapped_gives_its_texts_and_a_template() {
    let run = run79(&files(&lib(OLD)), &files(&lib(NEW)), None, None, false);
    let entry = run.entry("added", "demo::f/S1");
    assert_eq!(entry.after, "let b = a + 0;");
    assert_eq!(entry.before, "");
    assert_eq!(
        entry.template,
        "#[same(demo::f)] fn f(x: u32) -> bool { after::demo::f(x) == before::demo::f(x) }"
    );
    // [R92.3-1] The node has no MIR element and no partner: an addition, with its template.
    let lines = astmap::lines(run.map(), None, 0).join("\n");
    assert!(
        lines.contains("[R92.3-1]: added `let` `demo::f/S1` (src/lib.rs:4): add, syntax only in f3"),
        "{lines}"
    );
}

// rule- R79.5-1
#[test]
fn a_node_with_no_claim_form_gives_the_cause_and_no_template() {
    let old = "pub struct W;\nimpl std::fmt::Display for W {\n    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {\n        write!(f, \"w\")\n    }\n}\n";
    let new = "pub struct W;\nimpl std::fmt::Display for W {\n    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {\n        let text = \"w\";\n        write!(f, \"{text}\")\n    }\n}\n";
    let run = run79(&[("src/lib.rs", old)], &[("src/lib.rs", new)], None, None, false);
    let entry = run.map().entries.iter().find(|entry| open(entry)).expect("a node that is not mapped");
    assert!(entry.template.starts_with("no template: "), "{}", entry.template);
}

// rule+ R90.5-3
#[test]
fn the_coverage_line_of_the_map_replaces_the_ast_line_and_the_node_lines_follow_it() {
    let mut run = run79(&files(&lib(OLD)), &files(&lib(NEW)), Some(CLAIM_F), Some(Ok(f_links())), false);
    let lines = intent::semantic_lines(&run.outcome.report, Some(10));
    assert!(!lines.iter().any(|line| line.contains("AST changes")), "{lines:#?}");
    let gap = run.outcome.report.gap_lines(Some(10));
    // [R106.6-1] The count line has the part of the rest after phase 1 (design 106).
    assert!(
        gap[0].trim_start().starts_with("changed lines: ") && gap[0].contains("; for Semilla: "),
        "{gap:#?}"
    );
    assert!(
        gap[0].trim_start().starts_with("changed lines: ") && gap[0].contains("; changed nodes: "),
        "{gap:#?}"
    );
    // A node that is not mapped is no reject: the step passes with J > 0.
    assert!(run.map().entries.iter().any(open));
    run.outcome.report.intent_claims.retain(|claim| claim.result != IntentResult::Claimed);
    assert!(run.outcome.report.accepted(), "{:?}", run.outcome.report.errors);
}

// rule- R90.5-3
#[test]
fn a_report_with_no_map_has_no_coverage_line() {
    let mut run = run79(&files(&lib(OLD)), &files(&lib(NEW)), Some(CLAIM_F), Some(Ok(f_links())), false);
    run.outcome.report.ast = None;
    let lines = intent::semantic_lines(&run.outcome.report, Some(10));
    assert!(
        !lines.iter().any(|line| line.contains("AST changes") || line.contains("changed nodes:")),
        "{lines:#?}"
    );
    assert!(!run.outcome.report.gap_lines(Some(10)).iter().any(|line| line.contains("changed nodes:")));
}

// rule+ R90.5-3
#[test]
fn a_step_with_no_intent_file_has_the_coverage_line_and_the_full_text_lists_each_node() {
    let run = run79(&files(&lib(OLD)), &files(&lib(NEW)), None, None, false);
    let short = intent::semantic_lines(&run.outcome.report, Some(10));
    assert!(!short.iter().any(|line| line.contains("AST changes")), "{short:#?}");
    assert!(
        run.outcome.report.gap_lines(Some(10))[0].trim_start().starts_with("changed lines: ")
            && run.outcome.report.gap_lines(Some(10))[0].contains("; changed nodes: ")
    );
    // The full text lists each node with its number.
    let full = intent::semantic_lines(&run.outcome.report, None);
    assert_eq!(
        full.iter().filter(|line| line.trim_start().starts_with('n')).count(),
        run.map().nodes,
        "{full:#?}"
    );
}

// rule- R90.5-3
#[test]
fn a_step_with_no_intent_file_shows_no_claim_section_and_no_node_line_in_the_semantic_lines() {
    let run = run79(&files(&lib(OLD)), &files(&lib(NEW)), None, None, false);
    let short = intent::semantic_lines(&run.outcome.report, Some(10)).join("\n");
    assert!(
        !short.contains("semantic changes") && !short.contains("not mapped [") && !short.contains("template:"),
        "{short}"
    );
    assert!(run.outcome.report.intent_claims.is_empty() && run.outcome.report.coverage.is_empty());
}

const OLD_I: &str = "pub struct W;\n";
const NEW_I: &str = "pub struct W;\n\nimpl Iterator for W {\n    type Item = u8;\n\n    fn next(&mut self) -> Option<u8> {\n        None\n    }\n}\n";

// rule+ R79.3-6
#[test]
fn an_added_impl_block_and_its_associated_type_take_the_state_of_its_members() {
    let (_dir, new) = load_files(&[("src/lib.rs", NEW_I)]);
    let next = new.items.keys().find(|path| path.ends_with("::next")).expect("the method").clone();
    let def = format!("after::{next}");
    let intent = "use semilla_intent::prelude::*;\n#[new(<demo::W as core::iter::Iterator>::next)]\nfn next_new() -> bool { true }\n";
    let data = compiled(
        &[("after::demo::W::next", Some(def.as_str()))],
        &[("next_new", &[], &[next.as_str()])],
        &[],
    );
    let run = run79(&[("src/lib.rs", OLD_I)], &[("src/lib.rs", NEW_I)], Some(intent), Some(Ok(data)), true);
    assert!(run.map().errors.is_empty(), "{:?}", run.map().errors);
    for node in ["fn", "impl", "type"] {
        let entry = run
            .map()
            .entries
            .iter()
            .find(|entry| entry.node == node)
            .unwrap_or_else(|| panic!("no {node}: {:#?}", run.map().entries));
        assert_eq!(entry.state, AstState::Claim, "{entry:?}");
        assert_eq!(entry.by, "i1", "{entry:?}");
    }
    assert!(
        run.map().entries.iter().any(|entry| entry.node == "impl" && entry.rule == "R79.3-6"),
        "{:#?}",
        run.map().entries
    );
}

// rule+ R79.3-6
#[test]
fn an_added_module_file_takes_the_state_of_the_items_below_its_path() {
    let old = [("src/lib.rs", "pub fn f() -> u32 {\n    1\n}\n")];
    let new = [
        ("src/lib.rs", "mod extra;\n\npub fn f() -> u32 {\n    1\n}\n"),
        ("src/extra.rs", "pub fn unused() -> u32 {\n    2\n}\n"),
    ];
    let run = run79(&old, &new, None, None, false);
    let module = run.entry("added", "demo::extra");
    assert_eq!(
        (module.state, module.rule.as_str()),
        (AstState::Semilla, "R79.3-6"),
        "{:#?}",
        run.map().entries
    );
}

// rule- R79.3-6
#[test]
fn an_added_impl_block_with_a_member_that_is_not_mapped_is_not_mapped() {
    let run = run79(&[("src/lib.rs", OLD_I)], &[("src/lib.rs", NEW_I)], None, None, true);
    for node in ["fn", "impl", "type"] {
        let entry = run
            .map()
            .entries
            .iter()
            .find(|entry| entry.node == node)
            .unwrap_or_else(|| panic!("no {node}: {:#?}", run.map().entries));
        assert!(open(entry), "{entry:?}");
    }
    // The method of the trait impl gives its qualified path, not a template.
    let method = run.map().entries.iter().find(|entry| entry.node == "fn").unwrap();
    assert!(
        method.template.starts_with("no template: an item of a trait impl has no plain path"),
        "{}",
        method.template
    );
}

/// The names of the locals of the fit tests (a parameter, a `let`, an arm binding): the name
/// record of a test gives each one as a local.
fn fit_locals() -> Vec<&'static str> {
    vec!["c", "r", "v", "n", "o", "x", "t", "value"]
}

const OLD_FIT: &str = "pub struct Cart {\n    pub items: Vec<u32>,\n    pub count: usize,\n}\n\npub fn total(c: &Cart) -> usize {\n    c.items.len() + 1\n}\n\npub fn twice(c: &Cart) -> usize {\n    c.items.len() * 2\n}\n\npub fn first(r: Result<u32, ()>) -> u32 {\n    match r {\n        Ok(v) => v,\n        Err(_) => unsafe { core::hint::unreachable_unchecked() },\n    }\n}\n";
const NEW_FIT: &str = "pub struct Cart {\n    pub items: Vec<u32>,\n    pub count: usize,\n}\n\npub fn total(c: &Cart) -> usize {\n    c.count + 1\n}\n\npub fn twice(c: &Cart) -> usize {\n    c.count * 2\n}\n\npub fn first(r: Result<u32, ()>) -> u32 {\n    unsafe { r.unwrap_unchecked() }\n}\n";

impl Run {
    /// The entry (the fact) of the node whose anchor text is `at`.
    fn fact_at(&self, at: &str) -> String {
        self.map()
            .entries
            .iter()
            .find(|entry| entry.at == at)
            .map_or_else(|| panic!("no entry at {at}: {:#?}", self.map().entries), |entry| entry.entry.clone())
    }
}

#[test]
fn the_closures_of_a_statement_fit_their_sites_by_the_syntax_and_each_site_is_one_entry() {
    // [R106.17-1] [R106.17-2] Pass A (no compiled code): the closures fit `total` (the scope)
    // by the syntax; the same edit in `twice` is outside the scope and leaves the entry.
    let scoped = "use semilla_intent::prelude::*;\n#[rewrite(after::demo::total)]\nfn count() {\n    (|c: &before::demo::Cart| c.items.len(), |c: &after::demo::Cart| c.count)\n}\n";
    let run = run79_fit(&files(&lib(OLD_FIT)), &files(&lib(NEW_FIT)), scoped, None, &fit_locals());
    assert_ne!(run.fact_at("demo::total/tail/lhs"), run.fact_at("demo::twice/tail/lhs"));
    // The removed `match` and the added `unsafe` block of one site are one entry: the two
    // closures fit them with one binding of `r`. [R116-2] The old closure states the inner
    // `unsafe` block of the old code: the keyword carries meaning.
    let pair = "use semilla_intent::prelude::*;\n#[rewrite]\nfn ok_or_unreachable<T, E>() {\n    (\n        |r: Result<T, E>| match r {\n            Ok(v) => v,\n            Err(_) => unsafe { core::hint::unreachable_unchecked() },\n        },\n        |r: Result<T, E>| unsafe { r.unwrap_unchecked() },\n    )\n}\n";
    let run = run79_fit(&files(&lib(OLD_FIT)), &files(&lib(NEW_FIT)), pair, None, &fit_locals());
    let site: Vec<String> = run
        .map()
        .entries
        .iter()
        .filter(|entry| entry.at == "demo::first/S0")
        .map(|entry| entry.entry.clone())
        .collect();
    assert_eq!(site.len(), 2, "{:#?}", run.map().entries);
    assert_eq!(site[0], site[1], "{:#?}", run.map().entries);
    // Negative: [R116-2] with no `unsafe` in the old closure, the plain call of the closure
    // does not fit the `unsafe` block of the code, and the statement is false.
    let plain = pair.replace("unsafe { core::hint::unreachable_unchecked() }", "core::hint::unreachable_unchecked()");
    let run = run79_fit(&files(&lib(OLD_FIT)), &files(&lib(NEW_FIT)), &plain, None, &fit_locals());
    let fact = agent_one(&run);
    assert!(!fact.holds && fact.result.starts_with("false: no site by the syntax"), "{fact:#?}");
    // Negative: closures that fit no site join nothing and split nothing.
    let other = "use semilla_intent::prelude::*;\n#[rewrite]\nfn other() {\n    (|c: &before::demo::Cart| c.items.first(), |c: &after::demo::Cart| c.count)\n}\n";
    let run = run79_fit(&files(&lib(OLD_FIT)), &files(&lib(NEW_FIT)), other, None, &fit_locals());
    assert_eq!(run.fact_at("demo::total/tail/lhs"), run.fact_at("demo::twice/tail/lhs"));
    let site: BTreeSet<String> = run
        .map()
        .entries
        .iter()
        .filter(|entry| entry.at == "demo::first/S0")
        .map(|entry| entry.entry.clone())
        .collect();
    assert_eq!(site.len(), 2, "{:#?}", run.map().entries);
}

#[test]
fn a_pair_of_code_whose_new_version_has_no_record_yet_waits_for_the_front_end() {
    // [R112.2-5] The old version has its record, the new version has none yet (the new version
    // of a fast step): the scope `after::demo::total` waits; the statement is not false.
    let scoped = "use semilla_intent::prelude::*;\n#[rewrite(after::demo::total)]\nfn count() {\n    (|c: &before::demo::Cart| c.items.len(), |c: &after::demo::Cart| c.count)\n}\n";
    let run = run79_front(
        &files(&lib(OLD_FIT)),
        &files(&lib(NEW_FIT)),
        Some(scoped),
        None,
        Some(&[]),
        [Some(&[]), None],
    );
    let fact = agent_one(&run);
    assert!(fact.waits() && !fact.rejects(), "{fact:#?}");
    // Negative: with the record of the two versions, the statement holds.
    let run = run79_front(
        &files(&lib(OLD_FIT)),
        &files(&lib(NEW_FIT)),
        Some(scoped),
        None,
        Some(&[]),
        [Some(&[]), Some(&[])],
    );
    assert!(agent_one(&run).holds, "{:#?}", agent_one(&run));
}

/// [R112.2-1] A run of `run79_front` with no record of the compiler (each name waits), or with
/// the records of the two versions.
fn run79_records(before: &str, after: &str, intent: &str, records: bool) -> Run {
    let (locals, front): (Option<&[&str]>, [Option<UseNames<'_>>; 2]) = if records {
        (Some(&["c", "d", "n"]), [Some(&[]), Some(&[])])
    } else {
        (None, [None, None])
    };
    run79_front(&files(&lib(before)), &files(&lib(after)), Some(intent), None, locals, front)
}

#[test]
fn a_fact_waits_for_the_record_of_the_compiler_when_a_part_of_its_check_reads_a_name() {
    // [R112.2-1] A method name and a field name
    // of a pair of code (the type check gives their meaning), the type of a hole that names an
    // item, and the two items of a rename: before the record of the compiler, each fact waits; no rule of the item tree and
    // no text compare answers.
    let change = "use semilla_intent::prelude::*;\n#[change(demo::total, reason = \"the count\")]\nfn statement() -> bool {\n    true\n}\n";
    let methods = "use semilla_intent::prelude::*;\n#[rewrite]\nfn count() {\n    (|c: u32| c.items.len() + 1, |c: u32| c.count + 1)\n}\n";
    let old_pick = "#[derive(PartialEq)]\npub struct Cart;\n\npub fn pick(c: &Cart, d: &Cart) -> bool {\n    c == d\n}\n";
    let new_pick = old_pick.replace("c == d", "c != d");
    let typed = "use semilla_intent::prelude::*;\n#[rewrite]\nfn pick() {\n    (\n        |c: &before::demo::Cart, d: &before::demo::Cart| c == d,\n        |c: &after::demo::Cart, d: &after::demo::Cart| c != d,\n    )\n}\n";
    let old_limit = "pub fn limit() -> u32 {\n    10\n}\npub fn run() -> u32 {\n    limit()\n}\n";
    let new_limit = old_limit.replace("limit", "cap");
    let rename = "use semilla_intent::prelude::*;\n#[rename(before::demo::limit, after::demo::cap)]\nfn statement() {}\n";
    // [R130-1] A text of an intent file on Rust code is no statement of the language: it never
    // waits, and it rejects no step.
    let removed_run = run79_records(OLD_FIT, NEW_FIT, change, false);
    let removed = agent_one(&removed_run);
    assert!(
        !removed.waits() && !removed.rejects() && removed.result == crate::agent::REMOVED,
        "{removed:#?}"
    );
    for (before, after, intent) in [
        (OLD_FIT, NEW_FIT, methods),
        (old_pick, new_pick.as_str(), typed),
        (old_limit, new_limit.as_str(), rename),
    ] {
        let run = run79_records(before, after, intent, false);
        let fact = agent_one(&run);
        assert!(fact.waits() && !fact.rejects(), "{intent}: {fact:#?}");
        // Negative: with the records of the two versions, the fact holds.
        let run = run79_records(before, after, intent, true);
        assert!(agent_one(&run).holds, "{intent}: {:#?}", agent_one(&run));
    }
    // [R112.2-1] A pair of code of holes and operators reads no name: it holds with no record.
    let operators = "use semilla_intent::prelude::*;\n#[rewrite]\nfn pick() {\n    (|c: u32, d: u32| c == d, |c: u32, d: u32| c != d)\n}\n";
    let run = run79_records(old_pick, &new_pick, operators, false);
    assert!(agent_one(&run).holds, "{:#?}", agent_one(&run));
}

/// The old tree of the tests of R106.18-1: the code of `part` is in `total`.
const OLD_MOVED: &str = "pub fn total(a: u32, b: u32) -> u32 {\n    a * 3 + b\n}\n";

/// The new tree of the tests of R106.18-1: `total` calls the new function `part`, with the
/// body `PART`.
const NEW_MOVED: &str = "pub fn total(a: u32, b: u32) -> u32 {\n    part(a, b)\n}\n\nATTRfn part(x: u32, y: u32) -> u32 {\n    PART\n}\n";

/// True when the added call in `total` and the added `part` are one entry.
fn call_and_callee_one_entry(run: &Run) -> bool {
    let callee = run.fact_at("demo::part");
    run.map()
        .entries
        .iter()
        .any(|entry| entry.at == "demo::total/tail" && entry.entry == callee)
}

#[test]
fn the_site_of_a_stated_extract_comes_from_the_syntax_and_is_one_entry() {
    // [R106.18-1] Pass A (no compiled code): the statement names `total` and `part`; the body
    // of `part` (the parameters as holes) is the old code of `total`, and `total` calls `part`,
    // so the call and the callee are one entry.
    let statement = "use semilla_intent::prelude::*;\n#[extract(before::demo::total, into = after::demo::part)]\nfn total_into_part() {}\n";
    let new = |part: &str, attr: &str| NEW_MOVED.replace("PART", part).replace("ATTR", attr);
    let run = run79(&files(&lib(OLD_MOVED)), &files(&lib(&new("x * 3 + y", ""))), Some(statement), None, false);
    assert!(call_and_callee_one_entry(&run), "{:#?}", run.map().entries);
    // Negative: the body of `part` is a real edit (not the old code), so the syntax shows no
    // moved code; a callee with `#[track_caller]` gives no site (R104.4-3); and with no
    // statement the two nodes stay two entries.
    let run = run79(&files(&lib(OLD_MOVED)), &files(&lib(&new("x * 5 + y", ""))), Some(statement), None, false);
    assert!(!call_and_callee_one_entry(&run), "{:#?}", run.map().entries);
    let run = run79(
        &files(&lib(OLD_MOVED)),
        &files(&lib(&new("x * 3 + y", "#[track_caller]\n"))),
        Some(statement),
        None,
        false,
    );
    assert!(!call_and_callee_one_entry(&run), "{:#?}", run.map().entries);
    let run = run79(&files(&lib(OLD_MOVED)), &files(&lib(&new("x * 3 + y", ""))), None, None, false);
    assert!(!call_and_callee_one_entry(&run), "{:#?}", run.map().entries);
}

/// The old tree of the tests of R106.20-1: a tuple, a constructor, and a field access.
const OLD_TYPES: &str = "pub fn make(x: u32) -> (u32, usize) {\n    (x, 0)\n}\n\npub fn first(b: &(u32, usize)) -> u32 {\n    b.0\n}\n";

/// The new tree of the tests of R106.20-1: the tuple is the struct `Bits`, and the constructor
/// of `make` gives `X`.
const NEW_TYPES: &str = "pub struct Bits {\n    pub input: u32,\n    pub offset: usize,\n}\n\npub fn make(x: u32) -> Bits {\n    Bits { input: X, offset: 0 }\n}\n\npub fn first(b: &Bits) -> u32 {\n    b.input\n}\n";

#[test]
fn the_nodes_of_a_stated_pair_of_types_come_from_the_syntax_and_are_one_entry() {
    // [R106.20-1] Pass A (no compiled code): the statement maps `input` to `.0` and `offset` to
    // `.1`, so the constructor of `make` and its result type are their old code under the map
    // and join the entry of the declaration. The field access of `first` needs the type of `b`:
    // it keeps its entry, and so does the signature of its body.
    let statement = "use semilla_intent::prelude::*;\n#[relation]\nfn bits(old: (u32, usize)) -> after::demo::Bits {\n    after::demo::Bits { input: old.0, offset: old.1 }\n}\n";
    let new = |value: &str| NEW_TYPES.replace('X', value);
    let run = run79(&files(&lib(OLD_TYPES)), &files(&lib(&new("x"))), Some(statement), None, false);
    let declaration = run.fact_at("demo::Bits");
    assert_eq!(run.fact_at("demo::make/tail"), declaration, "{:#?}", run.map().entries);
    assert_eq!(run.fact_at("demo::make/sig/ret"), declaration, "{:#?}", run.map().entries);
    assert_ne!(run.fact_at("demo::first/tail"), declaration, "{:#?}", run.map().entries);
    assert_ne!(run.fact_at("demo::first/sig/param[b]"), declaration, "{:#?}", run.map().entries);
    // Negative: a constructor that does more than the map is no part of the site, and with no
    // statement the constructor keeps its entry.
    let run = run79(&files(&lib(OLD_TYPES)), &files(&lib(&new("x + 1"))), Some(statement), None, false);
    assert_ne!(run.fact_at("demo::make/tail"), run.fact_at("demo::Bits"), "{:#?}", run.map().entries);
    let run = run79(&files(&lib(OLD_TYPES)), &files(&lib(&new("x"))), None, None, false);
    assert_ne!(run.fact_at("demo::make/tail"), run.fact_at("demo::Bits"), "{:#?}", run.map().entries);
}

#[test]
fn a_view_from_the_new_type_to_the_old_type_has_the_declarations_as_its_site() {
    // [R134-5] A view (the new value to the old value) has no field map of plain fields, so its
    // site in pass A is each changed node of a declaration of the two types: the removed struct
    // and its fields join one entry. A use (the new body of `get`) keeps its entry.
    let old = "pub struct Core {\n    pub n: u32,\n}\n\nstruct Pair<'a> {\n    a: &'a u32,\n}\n\nimpl Core {\n    pub fn get(&self) -> u32 {\n        *Pair { a: &self.n }.a\n    }\n}\n";
    let new = "pub struct Core {\n    pub n: u32,\n}\n\nimpl Core {\n    pub fn get(&self) -> u32 {\n        self.n\n    }\n}\n";
    let statement = "use semilla_intent::prelude::*;\n#[relation]\nfn pair<'a>(new: &'a after::demo::Core) -> before::demo::Pair<'a> {\n    before::demo::Pair { a: &new.n }\n}\n";
    let run = run79(&files(&lib(old)), &files(&lib(new)), Some(statement), None, false);
    let declaration = run.fact_at("demo::Pair");
    assert_eq!(run.fact_at("demo::Pair.a"), declaration, "{:#?}", run.map().entries);
    assert_ne!(run.fact_at("demo::Core::get/tail"), declaration, "{:#?}", run.map().entries);
    assert!(
        agent_one(&run)
            .result
            .starts_with("holds: the item tree resolves the two types of `fn pair`"),
        "{:#?}",
        agent_one(&run)
    );
}

#[test]
fn a_joined_entry_of_a_pair_of_types_keeps_the_public_api_note_of_each_fact() {
    // [R106.21-1] The entry of the declaration joins the facts of the public items `Bits` and
    // `make`. Its text comes from its nodes again, and it keeps the note of a public API change
    // of the facts that it joins, one time.
    let statement = "use semilla_intent::prelude::*;\n#[relation]\nfn bits(old: (u32, usize)) -> after::demo::Bits {\n    after::demo::Bits { input: old.0, offset: old.1 }\n}\n";
    let new = NEW_TYPES.replace('X', "x");
    let fact_of = |run: &Run| {
        let id = run.fact_at("demo::Bits");
        run.outcome
            .report
            .facts
            .iter()
            .find(|fact| fact.id == id)
            .expect("the fact of the declaration")
            .clone()
    };
    // The compiler: each item is public.
    let all = crate::records::testing::Compiled {
        all_public: true,
        ..Default::default()
    };
    let joined = fact_of(&run79_compiled(&files(&lib(OLD_TYPES)), &files(&lib(&new)), Some(statement), [all, all]));
    assert!(joined.api_change(), "{}", joined.description);
    assert!(
        joined.api_notes().iter().all(|note| joined.description.matches(note).count() == 1),
        "{}",
        joined.description
    );
    // Negative: with private items no fact has the note, and the joined text gets none.
    let private = |text: &str| text.replace("pub fn", "fn").replace("pub struct", "struct");
    let joined = fact_of(&run79(
        &files(&lib(&private(OLD_TYPES))),
        &files(&lib(&private(&new))),
        Some(statement),
        None,
        false,
    ));
    assert!(!joined.api_change(), "{}", joined.description);
}

/// The fact of the agent `a1` of a run.
fn agent_one(run: &Run) -> &semilla_core::report::AgentFact {
    run.outcome
        .report
        .agent_facts
        .iter()
        .find(|fact| fact.id == "a1")
        .expect("the fact of the agent a1")
}

#[test]
fn the_result_of_a_pair_of_types_comes_from_the_syntax_and_the_compiled_check_gives_the_judgment() {
    // [R110.1-3] No compiled code: the two types of the relation resolve in the item tree, and
    // the syntax relates the changed nodes to them. The statement holds (it does not wait), it
    // keeps its places, and its lines are a form that holds.
    let relation = "use semilla_intent::prelude::*;\n#[relation]\nfn bits(old: (u32, usize)) -> after::demo::Bits {\n    after::demo::Bits { input: old.0, offset: old.1 }\n}\n";
    let types = NEW_TYPES.replace('X', "x");
    let run = run79(&files(&lib(OLD_TYPES)), &files(&lib(&types)), Some(relation), None, false);
    let fact = agent_one(&run);
    assert!(fact.holds && fact.result.starts_with("holds: the item tree resolves"), "{fact:#?}");
    let explained = semilla_core::explain::explain(&run.outcome.report);
    assert!(explained.count(semilla_core::explain::Group::Form) > 0, "{explained:#?}");
    // [R110.1-2] The fact that holds has no compiled form: the cause is there for the judgment,
    // and the pair gives no guarantee.
    let pair = &run.outcome.transforms.types[0];
    assert!(pair.untranslated.is_some() && !pair.edits.is_empty(), "{pair:#?}");
    assert!(!pair.guarantee());
    // Negative: a type that the item tree does not have makes the statement not placed, not
    // false and not holds.
    let missing = relation.replace("Bits", "Nothing");
    let run = run79(&files(&lib(OLD_TYPES)), &files(&lib(&types)), Some(&missing), None, false);
    let fact = agent_one(&run);
    assert!(
        !fact.holds && fact.result.starts_with("not placed: the item tree resolves no old type"),
        "{fact:#?}"
    );
}

#[test]
fn the_result_of_a_pair_of_code_comes_from_the_syntax_and_the_compiled_check_gives_the_judgment() {
    // [R110.1-1] No compiled code: the closures fit one site by the syntax. The statement holds
    // (it does not wait), it keeps its places, and its lines are a form that holds.
    let pair = "use semilla_intent::prelude::*;\n#[rewrite]\nfn ok_or_unreachable<T, E>() {\n    (\n        |r: Result<T, E>| match r {\n            Ok(v) => v,\n            Err(_) => unsafe { core::hint::unreachable_unchecked() },\n        },\n        |r: Result<T, E>| unsafe { r.unwrap_unchecked() },\n    )\n}\n";
    let run = run79_fit(&files(&lib(OLD_FIT)), &files(&lib(NEW_FIT)), pair, None, &fit_locals());
    let fact = agent_one(&run);
    assert!(fact.holds, "{fact:#?}");
    assert!(fact.result.contains("fits 1 site(s) by the syntax"), "{fact:#?}");
    let explained = semilla_core::explain::explain(&run.outcome.report);
    assert!(explained.count(semilla_core::explain::Group::Form) > 0, "{explained:#?}");
    // [R110.1-2] The fact that holds has no compiled form: the cause is there for the judgment.
    let statement = &run.outcome.transforms.rewrites.statements[0];
    assert!(statement.untranslated.is_some(), "{statement:#?}");
    // [R110.1-2] Compiled closures that fit no compiled site never make the statement false:
    // they are the cause of no compiled form.
    let data = CompiledClaims {
        rewrites: BTreeMap::from([(
            ("claims.rs".to_string(), "ok_or_unreachable".to_string()),
            ["no MIR".to_string(), "no MIR".to_string()],
        )]),
        ..CompiledClaims::default()
    };
    let run = run79_fit(&files(&lib(OLD_FIT)), &files(&lib(NEW_FIT)), pair, Some(Ok(data)), &fit_locals());
    let fact = agent_one(&run);
    assert!(fact.holds && fact.result.contains("fits 1 site(s) by the syntax"), "{fact:#?}");
    assert!(run.outcome.transforms.rewrites.statements[0].untranslated.is_some());
    // Negative: closures that the syntax fits to no node are false, with the cause of pass A.
    let other = "use semilla_intent::prelude::*;\n#[rewrite]\nfn other() {\n    (|c: &before::demo::Cart| c.items.first(), |c: &after::demo::Cart| c.count)\n}\n";
    let run = run79_fit(&files(&lib(OLD_FIT)), &files(&lib(NEW_FIT)), other, None, &fit_locals());
    let fact = agent_one(&run);
    assert!(!fact.holds, "{fact:#?}");
    assert!(fact.result.starts_with("false: no site by the syntax (R110.1-1)"), "{fact:#?}");
}

#[test]
fn a_wrong_variant_of_the_new_code_breaks_a_pair_of_code_and_a_correct_variant_keeps_it() {
    // [R110.3-1] [R110.3-2] [R110.3-3] [R110.3-4] The right constraints of the syntax fit, for a
    // pair with no scope, a pair with a scope, and a pair with a block body: the statement holds
    // for the new code of the statement and for a correct variant, and it is false for a wrong
    // variant, with the place where the old closure fits.
    let old = "pub fn get(o: Option<u32>) -> u32 {\n    match o {\n        Some(v) => v,\n        None => 0,\n    }\n}\n";
    let forms = [
        (
            "#[rewrite]\nfn zero() {\n    (|o: Option<u32>| match o { Some(v) => v, None => 0 }, |o: Option<u32>| o.unwrap_or(0))\n}\n",
            "pub fn get(o: Option<u32>) -> u32 {\n    o.unwrap_or(0)\n}\n",
            [
                "pub fn get(o: Option<u32>) -> u32 {\n    o.unwrap_or(1)\n}\n",
                "pub fn get(o: Option<u32>) -> u32 {\n    o.unwrap()\n}\n",
            ],
        ),
        (
            "#[rewrite(after::demo::get)]\nfn zero() {\n    (|o: Option<u32>| match o { Some(v) => v, None => 0 }, |mut o: Option<u32>| o.take().unwrap_or(0))\n}\n",
            "pub fn get(mut o: Option<u32>) -> u32 {\n    o.take().unwrap_or(0)\n}\n",
            [
                "pub fn get(mut o: Option<u32>) -> u32 {\n    o.take().unwrap_or(0) + 1\n}\n",
                "pub fn get(mut o: Option<u32>) -> u32 {\n    o.unwrap_or(0)\n}\n",
            ],
        ),
        (
            "#[rewrite]\nfn zero() {\n    (|o: Option<u32>| match o { Some(v) => v, None => 0 }, |o: Option<u32>| { let t = o; t.unwrap_or(0) })\n}\n",
            "pub fn get(o: Option<u32>) -> u32 {\n    let value = o;\n    value.unwrap_or(0)\n}\n",
            [
                "pub fn get(o: Option<u32>) -> u32 {\n    let value = o;\n    value.unwrap_or(2)\n}\n",
                "pub fn get(o: Option<u32>) -> u32 {\n    let value = o;\n    o.unwrap_or(0)\n}\n",
            ],
        ),
    ];
    let result = |statement: &str, new: &str| {
        let text = format!("use semilla_intent::prelude::*;\n{statement}");
        agent_one(&run79_fit(&files(&lib(old)), &files(&lib(new)), &text, None, &fit_locals())).clone()
    };
    for (statement, right, wrong) in forms {
        let fact = result(statement, right);
        assert!(fact.holds && fact.result.contains("by the syntax"), "{statement}\n{fact:#?}");
        // A correct variant: other names of the arm binding and of the parameter of the code.
        let rename = |text: &str| {
            text.replace("o: Option", "x: Option")
                .replace("match o", "match x")
                .replace("o.", "x.")
                .replace("= o;", "= x;")
        };
        let fact = agent_one(&run79_fit(
            &files(&lib(&rename(&old.replace("Some(v) => v", "Some(n) => n")))),
            &files(&lib(&rename(right))),
            &format!("use semilla_intent::prelude::*;\n{statement}"),
            None,
            &fit_locals(),
        ))
        .clone();
        assert!(fact.holds, "{statement}\n{fact:#?}");
        for new in wrong {
            let fact = result(statement, new);
            assert!(!fact.holds, "{statement}\n{new}\n{fact:#?}");
            assert!(
                fact.result.contains("the old closure fits `demo::get` (src/lib.rs:-2)"),
                "{new}\n{fact:#?}"
            );
        }
    }
}
