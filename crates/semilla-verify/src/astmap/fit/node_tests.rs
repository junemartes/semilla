use std::sync::Arc;

use semilla_core::front::{FrontIndex, FrontState};
use semilla_core::namerec::NameIndex;
use semilla_syntax::Workspace;
use semilla_syntax::rs::{self, AstNode, ast};

use super::super::{Binds, Versions};
use super::{OTHER_DEFINITION, Pattern, WAITING};

/// No fit.
const NONE: Vec<Binds> = Vec::new();

/// A crate `g3` with one file, with no record of the compiler.
fn bare(code: &str) -> (tempfile::TempDir, Workspace) {
    let dir = tempfile::tempdir().expect("a folder");
    std::fs::create_dir_all(dir.path().join("src")).expect("the source folder");
    std::fs::write(dir.path().join("Cargo.toml"), "[package]\nname = \"g3\"\nversion = \"0.1.0\"\n").expect("the manifest");
    std::fs::write(dir.path().join("src/lib.rs"), code).expect("the file");
    let tree = Workspace::load_for_tests(dir.path()).expect("the tree");
    (dir, tree)
}

/// A crate `g3` with one file and the records that the compiler gives for it: the front end
/// record of its items, and a name record where each parameter, `let`, and arm binding of the
/// tests is a local.
fn tree(code: &str) -> (tempfile::TempDir, Workspace) {
    let (dir, tree) = bare(code);
    crate::records::testing::give_locals(&tree, &["a", "b", "k", "m", "n", "s", "t", "tmp", "value", "w", "y"]);
    (dir, tree)
}

/// The bindings of each fit of a closure at a node or a run of statements of the body of
/// `item`, in the old version; `lenient` is the diagnosis fit.
fn fits(tree: &Workspace, item: &str, closure: &str, lenient: bool) -> Vec<Binds> {
    fits_of(tree, item, &pattern(closure), lenient)
}

/// The pattern of the text of a closure.
fn pattern(closure: &str) -> Pattern {
    let Some(ast::Expr::ClosureExpr(parsed)) = rs::parse_expr(closure) else {
        panic!("no closure: {closure}")
    };
    let params: Vec<String> = parsed
        .param_list()
        .map_or_default(|list| list.params().filter_map(|param| Some(param.pat()?.syntax().text().to_string())).collect());
    let body = parsed.body().map_or_default(|body| body.syntax().text().to_string());
    Pattern::closure(&params, &body).expect("the pattern")
}

/// The bindings of each fit of a pattern, as in [`fits`].
fn fits_of(tree: &Workspace, item: &str, pattern: &Pattern, lenient: bool) -> Vec<Binds> {
    let versions = Versions::new([tree, tree]);
    let node = tree.items[item].body.as_ref().expect("a body");
    let matcher = versions.matcher(pattern, 0, item, lenient);
    let start = Binds::new();
    versions
        .code(0)
        .at(item, node)
        .nodes()
        .iter()
        .flat_map(semilla_syntax::rs::SyntaxNode::descendants)
        .flat_map(|code| {
            let own = matcher.fit_node(&code, &start);
            own.into_iter().chain(matcher.fit_runs(&code, &start).into_iter().map(|(_, binds)| binds))
        })
        .collect::<std::collections::BTreeSet<Binds>>()
        .into_iter()
        .collect()
}

/// The value of a key in each fit.
fn values(found: &[Binds], key: &str) -> Vec<String> {
    found.iter().filter_map(|binds| binds.get(key).cloned()).collect()
}

#[test]
fn a_hole_binds_one_node_so_a_fit_never_crosses_a_precedence() {
    // [R116-1] `a + b * 2` is `a + (b * 2)`: the hole of `x * 2` binds `b`, and the hole of
    // `x << 1` in `a + b << 1` (`(a + b) << 1`) binds `a + b`.
    let (_old, old) = tree("pub fn f(a: u32, b: u32) -> u32 {\n    a + b * 2\n}\n");
    assert_eq!(values(&fits(&old, "g3::f", "|x: u32| x * 2", false), "x"), ["b"]);
    let (_new, new) = tree("pub fn f(a: u32, b: u32) -> u32 {\n    a + b << 1\n}\n");
    assert_eq!(values(&fits(&new, "g3::f", "|x: u32| x << 1", false), "x"), ["a + b"]);
    // Negative: a hole never binds a run of tokens that is no node (`a + b` in `a + b * 2`).
    assert!(fits(&old, "g3::f", "|x: u32| x + b * 2", false).iter().all(|binds| binds["x"] == "a"));
    // The same hole two times binds two nodes with one text.
    let (_twice, twice) = tree("pub fn f(n: u32, m: u32) -> u32 {\n    let s = n + n;\n    s + m\n}\n");
    assert_eq!(values(&fits(&twice, "g3::f", "|x: u32| x + x", false), "x"), ["n"]);
    assert_eq!(fits(&twice, "g3::f", "|x: u32| x + x * 1", false), NONE);
}

#[test]
fn the_fit_compares_the_abstract_syntax_and_a_keyword_carries_meaning() {
    // [R116-2] A last comma and the `;` of a statement are no difference.
    let (_dir, code) =
        tree("pub fn g(a: u32, b: u32) -> u32 {\n    a + b\n}\n\npub fn f(a: u32) -> u32 {\n    g(a, 1,);\n    unsafe { g(a, 2) }\n}\n");
    assert_eq!(values(&fits(&code, "g3::f", "|x: u32| g(x, 1)", false), "x"), ["a"]);
    assert_eq!(values(&fits(&code, "g3::f", "|x: u32| unsafe { g(x, 2) }", false), "x"), ["a"]);
    // [R110.3-2] A block body is a run of statements of one block of the code.
    assert_eq!(
        values(&fits(&code, "g3::f", "|x: u32| { g(x, 1); unsafe { g(x, 2) } }", false), "x"),
        ["a"]
    );
    // Negative: `unsafe` and `mut` carry meaning: an `unsafe` block does not fit a plain
    // block, and `let mut` does not fit `let`.
    assert_eq!(fits(&code, "g3::f", "|x: u32| unsafe { g(x, 1) }", false), NONE);
    let (_lets, lets) = tree("pub fn f(a: u32) -> u32 {\n    let t = a;\n    t\n}\n");
    assert_eq!(fits(&lets, "g3::f", "|v: u32| { let t = v; t }", false).len(), 1);
    assert_eq!(fits(&lets, "g3::f", "|v: u32| { let mut t = v; t }", false), NONE);
}

#[test]
fn a_local_of_a_closure_binds_one_name_of_the_code() {
    // [R110.3-3] The name of an arm binding and of a `let` is a local: another name of the
    // code fits, with the same name at each use.
    let (_dir, code) = tree(
        "pub fn f(k: Option<u32>, y: u32) -> u32 {\n    let tmp = y + 1;\n    let w = tmp * 2;\n    match k {\n        Some(value) => value,\n        None => w,\n    }\n}\n",
    );
    let arm = "|o: Option<u32>, d: u32| match o { Some(v) => v, None => d }";
    assert_eq!(values(&fits(&code, "g3::f", arm, false), "'v"), ["value"]);
    assert_eq!(fits(&code, "g3::f", "|x: u32| { let t = x + 1; let u = t * 2; }", false).len(), 1);
    // Negative: one local that binds two names, two locals with one name, and a local that
    // would bind an expression.
    assert_eq!(
        fits(&code, "g3::f", "|o: Option<u32>, d: u32| match o { Some(v) => d, None => v }", false),
        NONE
    );
    assert_eq!(fits(&code, "g3::f", "|x: u32| { let t = x + 1; let u = u * 2; }", false), NONE);
    assert_eq!(fits(&code, "g3::f", "|x: u32| { let t = x + 1; let u = t; }", false), NONE);
}

/// A crate with the function `norm` in the modules `a` and `b`; `f` calls `b::norm` through a
/// `use` line.
const NORM: &str = "pub mod a {\n    pub fn norm(x: u32) -> u32 {\n        x / 2\n    }\n}\n\npub mod b {\n    pub fn norm(x: u32) -> u32 {\n        x / 3\n    }\n}\n\nuse b::norm;\n\npub fn f(x: u32) -> u32 {\n    norm(x)\n}\n";

/// The front end record of `NORM`: the two functions, and the names of the modules.
const NORM_FRONT: &str = r#"{"front":{"v":1,"items":[
 {"p":"g3::a","k":"module","s":["src/lib.rs",1,0]},
 {"p":"g3::a::norm","k":"function","s":["src/lib.rs",2,4]},
 {"p":"g3::b","k":"module","s":["src/lib.rs",7,0]},
 {"p":"g3::b::norm","k":"function","s":["src/lib.rs",8,4]},
 {"p":"g3::f","k":"function","s":["src/lib.rs",15,0]}],
 "names":[
 {"m":"g3","n":"a","s":"t","p":"g3::a","w":"d"},
 {"m":"g3","n":"b","s":"t","p":"g3::b","w":"d"},
 {"m":"g3","n":"f","s":"v","p":"g3::f","w":"d"},
 {"m":"g3","n":"norm","s":"v","p":"g3::b::norm","w":"u"},
 {"m":"g3::a","n":"norm","s":"v","p":"g3::a::norm","w":"d"},
 {"m":"g3::b","n":"norm","s":"v","p":"g3::b::norm","w":"d"}],"off":[]}}"#;

/// The meaning of the name of the call of `f` in `NORM`, in the form of the name record: the
/// definition `g3::b::norm`, or with `target` -2 a name whose meaning the type check gives.
fn norm_names(target: i64) -> semilla_core::namerec::Record {
    let definition = NORM
        .find("pub fn norm(x: u32) -> u32 {\n        x / 3")
        .expect("the definition of `b::norm`");
    let call = NORM.rfind("norm(x)").expect("the call");
    let names = serde_json::json!({
        "f": ["src/lib.rs"],
        "d": [{"p": "g3::b::norm", "n": "norm", "k": "function", "s": [0, definition, definition + 40]}],
        "p": [[0, call, call + 4, target]],
    });
    serde_json::from_value(names).expect("the name record")
}

/// The front end record of `NORM`, with the names of the source (R112.2-8) when `paths` has them.
fn norm_front(tree: &Workspace, paths: Option<&semilla_core::namerec::Record>) {
    let records: Vec<semilla_core::front::Record> = semilla_core::front::Record::parse(NORM_FRONT)
        .into_iter()
        .map(|record| semilla_core::front::Record {
            paths: paths.cloned(),
            ..record
        })
        .collect();
    tree.front.set(Some(Arc::new(FrontState::Index(FrontIndex::new(&records)))));
}

/// The records of the compiler for `NORM`: the two functions in the front end record, and the
/// call of `f` with its definition in the name record.
fn norm_records(tree: &Workspace) {
    norm_front(tree, None);
    tree.names.set(Some(Arc::new(NameIndex::new([("g3.lib.0", &norm_names(0))]))));
}

#[test]
fn a_path_fits_by_the_names_of_the_front_end_record_and_a_name_of_the_type_check_waits_for_the_name_record() {
    // [R112.2-8] With the front end record alone, the names of its part `paths` give the meaning
    // of the call: the fit holds, and another definition with the same last name does not fit.
    let (_dir, code) = bare(NORM);
    norm_front(&code, Some(&norm_names(0)));
    assert_eq!(fits(&code, "g3::f", "|x: u32| before::g3::b::norm(x)", false).len(), 1);
    assert_eq!(fits(&code, "g3::f", "|x: u32| before::g3::a::norm(x)", false), NONE);
    // A name whose meaning the type check gives waits for the name record: no fit, and the
    // diagnosis gives the cause.
    let (_later, later) = bare(NORM);
    norm_front(&later, Some(&norm_names(-2)));
    assert_eq!(fits(&later, "g3::f", "|x: u32| before::g3::b::norm(x)", false), NONE);
    let notes = values(&fits(&later, "g3::f", "|x: u32| before::g3::b::norm(x)", true), WAITING);
    assert!(
        !notes.is_empty() && notes.iter().all(|note| note.contains("waits for the front end: the type check gives")),
        "{notes:?}"
    );
    // A front end record of an earlier driver (no part `paths`) and no name record: the fit waits.
    let (_old, old) = bare(NORM);
    norm_front(&old, None);
    assert_eq!(fits(&old, "g3::f", "|x: u32| before::g3::b::norm(x)", false), NONE);
}

#[test]
fn a_path_fits_by_the_definition_that_the_compiler_resolved() {
    // [R116-3] The call `norm(x)` names `g3::b::norm` (a `use` line): it fits a path of the
    // closure that names `b::norm`, with another text, and not one that names `a::norm`, with
    // the same last name.
    let (_dir, code) = bare(NORM);
    norm_records(&code);
    assert_eq!(fits(&code, "g3::f", "|x: u32| before::g3::b::norm(x)", false).len(), 1);
    assert_eq!(fits(&code, "g3::f", "|x: u32| before::g3::a::norm(x)", false), NONE);
    // The diagnosis names the two definitions.
    let notes = values(&fits(&code, "g3::f", "|x: u32| before::g3::a::norm(x)", true), OTHER_DEFINITION);
    assert_eq!(notes, ["the code names `g3::b::norm`, the fact names `g3::a::norm`"]);
    // [R112.2-1] Before the record, the path waits for the front end: no fit, and the diagnosis
    // gives the cause. [R116-3] With no record at all, the fit waits too: no other source gives
    // the name.
    let (_none, none) = bare(NORM);
    code.front.set(Some(Arc::new(FrontState::Waits)));
    for code in [&code, &none] {
        assert_eq!(fits(code, "g3::f", "|x: u32| before::g3::b::norm(x)", false), NONE);
        let notes = values(&fits(code, "g3::f", "|x: u32| before::g3::b::norm(x)", true), WAITING);
        assert!(
            notes.iter().all(|note| note.contains("waits for the front end")) && !notes.is_empty(),
            "{notes:?}"
        );
    }
}

#[test]
fn an_unsafe_block_that_is_the_whole_body_of_a_closure_is_the_unsafe_context_of_the_site() {
    // [R129-1] The statements of the `unsafe` block are the parts of the reading of the unsafe
    // context: one expression, or a run of statements, also through a plain block body.
    let (_dir, code) = tree("pub fn f(a: u32) -> u32 {\n    let t = a + 1;\n    let w = t * 2;\n    w\n}\n");
    let context = |closure: &str| pattern(closure).context().map(|inner| inner.parts().len());
    assert_eq!(context("|x: u32| unsafe { x + 1 }"), Some(1));
    assert_eq!(context("|x: u32| { unsafe { let t = x + 1; let w = t * 2; } }"), Some(2));
    let inner = |closure: &str| fits_of(&code, "g3::f", pattern(closure).context().expect("a context"), false);
    assert_eq!(values(&inner("|x: u32| unsafe { x + 1 }"), "x"), ["a"]);
    assert_eq!(inner("|x: u32| { unsafe { let t = x + 1; let w = t * 2; } }").len(), 1);
    // The reading of the closure as it is keeps the keyword: the block is a node there.
    assert_eq!(fits(&code, "g3::f", "|x: u32| unsafe { x + 1 }", false), NONE);
    // Negative: an `unsafe` block that is not the whole body is a node of the pattern, and the
    // context reading keeps each other token.
    assert_eq!(context("|x: u32| unsafe { x } + 1"), None);
    assert_eq!(context("|x: u32| { unsafe { x }; 1 }"), None);
    assert_eq!(context("|x: u32| x + 1"), None);
    assert_eq!(context("|x: u32| async { x + 1 }"), None);
    assert_eq!(context("|x: u32| { const { 1 } }"), None);
    assert_eq!(inner("|x: u32| unsafe { x + 2 }"), NONE);
}
