//! Check both projections of method graphs, including fallthrough paths
//! whose endpoints did not change their source text.

use semilla_core::methodflow::{Enclosing, MethodGraph, MethodNode, Part};
use semilla_core::view::Status::{Added, Changed, Removed, Same};

use crate::ViewFold;
use crate::tests_view37::Lib;

struct Flow(MethodGraph);

impl Flow {
    fn build(lib: &Lib, intent: &str) -> Self {
        let (verdict, _) = lib.verdict(intent, ViewFold::Removed);
        let mut graphs = verdict.method_graphs().unwrap();
        assert_eq!(graphs.len(), 1, "{graphs:#?}");
        Self(graphs.remove(0))
    }

    fn added(code: &str) -> Self {
        Self::build(&Lib::trees(&[], &[("lib.rs", code)]), r#"add file "lib.rs""#)
    }

    fn id(&self, label: &str) -> usize {
        self.0
            .nodes
            .iter()
            .position(|node| node.old.iter().chain(&node.new).any(|side| side.text == label))
            .unwrap_or_else(|| panic!("no node {label} in {:#?}", self.0))
    }

    fn node(&self, label: &str) -> &MethodNode {
        &self.0.nodes[self.id(label)]
    }

    fn inside(&self, child: &str, part: Part, parent: &str) {
        let expected = Enclosing {
            parent: self.id(parent),
            part,
        };
        assert_eq!(self.node(child).new.as_ref().unwrap().enclosing, Some(expected), "{child}");
    }

    fn route(&self, from: &str, to: &str, old: Option<&str>, new: Option<&str>) {
        let (i, j) = (self.id(from), self.id(to));
        assert!(
            self.0
                .edges
                .iter()
                .any(|e| (e.from, e.to, e.old.as_deref(), e.new.as_deref()) == (i, j, old, new)),
            "no edge {from} -> {to} with {old:?}, {new:?} in {:#?}",
            self.0
        );
    }
}

#[test]
fn a_method_keeps_its_context_and_routes_both_sides_of_early_exits() {
    let lib = Lib::of(
        "impl Q { fn run(&self) { trace(); if a { return old; } save(); finish() } } fn untouched() {}",
        "impl Q { fn run(&self) { trace(); if b { return new; } save()?; finish() } } fn untouched() {}",
    );
    let graph = Flow::build(
        &lib,
        r#"
        step "Guard." { replace { a } => { b } }
        step "Exit." { replace { old } => { new } }
        step "Save." { replace { save() } => { save()? } }"#,
    );
    assert_eq!(graph.0.old.as_ref().unwrap().name, "impl Q > fn run");
    assert_eq!(graph.0.statements, [1, 2, 3]);
    assert_eq!(graph.node("trace()").status, Same);
    assert_eq!(graph.node("if a").statements, [1]);
    assert_eq!(graph.node("return new").statements, [2]);
    assert_eq!(graph.node("save()?").status, Changed);
    assert_eq!(graph.node("save()?").statements, [3]);
    assert_eq!(graph.node("save()?").old.as_ref().unwrap().text, "save()");
    graph.route("Entry", "trace()", Some(""), Some(""));
    graph.route("trace()", "if b", Some(""), Some(""));
    graph.route("if b", "return new", Some("true"), Some("true"));
    graph.route("return new", "Exit", Some("return"), Some("return"));
    graph.route("if b", "save()", Some("false"), Some("false"));
    graph.route("save()", "finish()", Some(""), Some("success"));
    graph.route("save()", "Exit", None, Some("residual"));
    graph.route("finish()", "Exit", Some(""), Some(""));
    assert_eq!(graph.0.edges.len(), 8);
}

#[test]
fn a_replacement_with_a_new_decision_does_not_pair_the_old_statement_with_its_return() {
    let lib = Lib::of(
        "fn f(){ begin(); weight += w; next(); }",
        "fn f(){ begin(); if overflow(w) { return failed; } next(); }",
    );
    let graph = Flow::build(&lib, "replace { weight += w; } => { if overflow(w) { return failed; } }");
    assert_eq!(graph.node("weight += w").status, Removed);
    assert_eq!(graph.node("if overflow(w)").status, Added);
    assert_eq!(graph.node("return failed").status, Added);
    graph.route("begin()", "weight += w", Some(""), None);
    graph.route("begin()", "if overflow(w)", None, Some(""));
    graph.route("if overflow(w)", "next()", None, Some("false"));
    graph.route("return failed", "Exit", None, Some("return"));
}

#[test]
fn a_moved_method_has_one_graph_with_the_new_file_and_unchanged_surroundings() {
    let lib = Lib::trees(
        &[
            ("a.rs", "fn stay() {}\nfn f(){ start(); if ok { done(); } }\n"),
            ("b.rs", "fn other() {}\n"),
        ],
        &[
            ("a.rs", "fn stay() {}\n"),
            ("b.rs", "fn other() {}\nfn f(){ start(); if !ok { done(); } }\n"),
        ],
    );
    let graph = Flow::build(&lib, r#"file "a.rs" { move { fn f … } to file "b.rs" { replace { ok } => { !ok } } }"#);
    assert_eq!(graph.0.old.as_ref().unwrap().file, "a.rs");
    assert_eq!(graph.0.new.as_ref().unwrap().file, "b.rs");
    assert_eq!(graph.node("start()").status, Same);
    assert_eq!(graph.node("if !ok").status, Changed);
    assert_eq!(graph.node("if !ok").statements, [2]);
}

#[test]
fn the_two_short_circuit_paths_loop_back_or_leave_at_the_named_target() {
    let graph = Flow::added("fn f(){ 'outer: while a && b { loop { if done { break 'outer; } continue 'outer; } } next(); }");
    assert!(graph.0.old.is_none());
    assert!(graph.0.nodes.iter().all(|node| node.status == Added && node.old.is_none()));
    graph.inside("a", Part::Condition, "'outer: while");
    graph.inside("&& b", Part::Condition, "a");
    graph.inside("loop", Part::Body, "'outer: while");
    graph.inside("if done", Part::Body, "loop");
    graph.inside("break 'outer", Part::Then, "if done");
    graph.inside("continue 'outer", Part::Body, "loop");
    assert_eq!(graph.node("next()").new.as_ref().unwrap().enclosing, None);
    graph.route("a", "&& b", None, Some("true"));
    graph.route("a", "next()", None, Some("false"));
    graph.route("&& b", "loop", None, Some("true"));
    graph.route("break 'outer", "next()", None, Some("break"));
    graph.route("continue 'outer", "'outer: while", None, Some("continue"));
    graph.route("next()", "Exit", None, Some(""));
}

#[test]
fn let_else_match_guards_and_propagation_have_explicit_successors() {
    let graph = Flow::added("fn f(){ let Some(x) = read() else { return }; match x { Some(y) if ok(y) => work(y)?, _ => fallback() } finish() }");
    graph.inside("return", Part::Else, "let Some(x) = read() else");
    graph.inside("Some(y)", Part::Arm, "match x");
    graph.inside("if ok(y)", Part::Guard, "Some(y)");
    graph.inside("work(y)?", Part::Body, "Some(y)");
    graph.inside("_", Part::Arm, "match x");
    graph.inside("fallback()", Part::Body, "_");
    graph.route("let Some(x) = read() else", "return", None, Some("else"));
    graph.route("return", "Exit", None, Some("return"));
    graph.route("match x", "Some(y)", None, Some(""));
    graph.route("Some(y)", "if ok(y)", None, Some("match"));
    graph.route("if ok(y)", "_", None, Some("false"));
    graph.route("if ok(y)", "work(y)?", None, Some("true"));
    graph.route("work(y)?", "Exit", None, Some("residual"));
    graph.route("work(y)?", "finish()", None, Some("success"));
    graph.route("fallback()", "finish()", None, Some(""));
}

#[test]
fn a_removed_method_keeps_its_entire_graph_and_closure_returns_stay_local() {
    let lib = Lib::trees(&[("a.rs", "fn gone(){ let get = || { return old; }; last(); }")], &[]);
    let (verdict, _) = lib.verdict(r#"remove file "a.rs""#, ViewFold::default());
    let mut graphs = verdict.method_graphs().unwrap();
    assert_eq!(graphs.len(), 2);
    let graph = Flow(graphs.remove(0));
    let closure = Flow(graphs.remove(0));
    assert!(closure.0.old.as_ref().unwrap().name.contains("closure at column"));
    closure.route("return old", "Exit", Some("return"), None);
    assert!(graph.0.new.is_none());
    assert_eq!(graph.0.nodes.len(), 4);
    assert!(graph.0.edges.iter().all(|edge| edge.status == Removed && edge.new.is_none()));
    graph.route("let get = || { return old; };", "last()", Some(""), None);
}

#[test]
fn inserted_guards_rewire_unchanged_nodes_and_keep_the_statement_owner() {
    let lib = Lib::of("fn f(){ start(); work(); end(); }", "fn f(){ start(); if ready { work(); } end(); }");
    let graph = Flow::build(&lib, "replace { work(); } => { if ready { work(); } }");
    graph.route("start()", "work()", Some(""), None);
    graph.route("start()", "if ready", None, Some(""));
    graph.route("if ready", "work()", None, Some("true"));
    graph.route("if ready", "end()", None, Some("false"));
    assert_eq!(graph.node("work()").status, Same);
    assert_eq!(graph.node("work()").old.as_ref().unwrap().enclosing, None);
    graph.inside("work()", Part::Then, "if ready");
    assert!(graph.0.edges.iter().filter(|e| e.status != Same).all(|e| e.statements == [1]));
}

#[test]
fn the_bypass_of_a_deleted_statement_belongs_to_the_deletion() {
    let lib = Lib::of("fn f(){ audit(); if a { stop(); } }", "fn f(){ if b { stop(); } }");
    let graph = Flow::build(&lib, r#"step "Remove." { remove { audit(); } } step "Guard." { replace { a } => { b } }"#);
    let incoming = graph
        .0
        .edges
        .iter()
        .find(|e| e.from == graph.id("Entry") && e.to == graph.id("if b"))
        .unwrap();
    assert_eq!(incoming.status, Added);
    assert_eq!(incoming.statements, [1]);
    assert_eq!(graph.node("if b").statements, [2]);
}

#[test]
fn separate_closures_on_one_line_have_distinct_graphs_and_local_exits() {
    let source = "fn f(){ run(|| { return 1 }, || { return 2 }); }";
    let lib = Lib::trees(&[], &[("a.rs", source)]);
    let (verdict, _) = lib.verdict(r#"add file "a.rs""#, ViewFold::default());
    let graphs = verdict.method_graphs().unwrap();
    let [outer, left, right] = graphs.as_slice() else {
        panic!("{graphs:#?}")
    };
    let run = outer.nodes.iter().find_map(|n| n.new.as_ref()?.chains.first()).unwrap();
    let callbacks = [left, right].map(|g| g.new.as_ref().unwrap().callback.unwrap());
    assert_eq!(run[0].name, "run");
    assert_eq!(run[0].callbacks, callbacks);
    assert_ne!(left.new.as_ref().unwrap().name, right.new.as_ref().unwrap().name);
    assert!(!outer.edges.iter().any(|e| e.new.as_deref() == Some("return")));
    assert!(left.edges.iter().any(|e| e.new.as_deref() == Some("return")));
    assert!(right.edges.iter().any(|e| e.new.as_deref() == Some("return")));
}

#[test]
fn nested_branches_belong_to_their_consumer_even_when_it_executes_last() {
    let graph = Flow::added("fn f(){ let x = if ready()? && ok { start(); run() } else if busy { wait() } else { skip() }; end(x); }");
    graph.inside("if …", Part::Value, "let x = … ;");
    graph.inside("ready()?", Part::Value, "if …");
    graph.inside("&& ok", Part::Condition, "if …");
    graph.inside("start()", Part::Then, "if …");
    graph.inside("run()", Part::Then, "if …");
    graph.inside("if busy", Part::Else, "if …");
    graph.inside("wait()", Part::Then, "if busy");
    graph.inside("skip()", Part::Else, "if busy");
    graph.route("run()", "let x = … ;", None, Some(""));
    assert_eq!(graph.node("end(x)").new.as_ref().unwrap().enclosing, None);
}

#[test]
fn removing_a_guard_lifts_its_body_but_keeps_the_old_scope() {
    let lib = Lib::of("fn f(){ if ready { audit(); work(); } end(); }", "fn f(){ work(); end(); }");
    let graph = Flow::build(&lib, "replace { if ready { audit(); work(); } } => { work(); }");
    let old = Some(Enclosing {
        parent: graph.id("if ready"),
        part: Part::Then,
    });
    assert_eq!(graph.node("work()").old.as_ref().unwrap().enclosing, old);
    assert_eq!(graph.node("audit()").old.as_ref().unwrap().enclosing, old);
    assert_eq!(graph.node("work()").new.as_ref().unwrap().enclosing, None);
    assert_eq!(graph.node("if ready").status, Removed);
}

#[test]
fn explicit_blocks_nest_without_creating_a_second_box_for_a_branch_body() {
    let graph = Flow::added("fn f(){ { start(); 'scope: { if stop { break 'scope; } run(); } end(); } finish(); }");
    graph.inside("start()", Part::Body, "{ … }");
    graph.inside("'scope: { … }", Part::Body, "{ … }");
    graph.inside("if stop", Part::Body, "'scope: { … }");
    graph.inside("break 'scope", Part::Then, "if stop");
    graph.inside("run()", Part::Body, "'scope: { … }");
    graph.inside("end()", Part::Body, "{ … }");
    graph.route("break 'scope", "end()", None, Some("break"));
    assert_eq!(graph.node("finish()").new.as_ref().unwrap().enclosing, None);
}

#[test]
fn the_index_keeps_unedited_siblings_and_files_that_replay_skips() {
    let extra = "mod m { fn helper() { let f = || { return 1; }; f() } }";
    let before = "fn main() { begin(); }\nfn stay() { end(); }";
    let after = "fn main() { begin();\n    added(); }\nfn stay() { end(); }";
    let lib = Lib::trees(
        &[("main.rs", before), ("util.rs", extra), ("README", "notes")],
        &[("main.rs", after), ("util.rs", extra), ("README", "notes")],
    );
    let (verdict, _) = lib.verdict("replace { begin(); } => { begin(); added(); }", ViewFold::default());
    let (graphs, mut project) = verdict.review_graphs().unwrap();
    assert_eq!(graphs, verdict.method_graphs().unwrap());
    assert_eq!(graphs.len(), 1);
    assert_eq!(project.context.len(), 1);
    let sibling = &project.context[0];
    assert_eq!(sibling.new.name, "fn stay");
    assert_eq!((sibling.old.line, sibling.new.line), (2, 3));
    assert_eq!(sibling.body[0].old_line, Some(2));
    verdict.index_project(&mut project);
    assert_eq!(project.files["README"], Same);
    assert_eq!(project.files["main.rs"], Changed);
    assert_eq!(project.files["util.rs"], Same);
    assert_eq!(project.context.len(), 3);
    assert_eq!(project.context[1].new.name, "mod m > fn helper");
    assert!(project.context[2].old.name.contains("closure at column"));
    let stage = &project.context[1].body[0].chains[0][0];
    assert_eq!(stage.callbacks, [project.context[2].new.callback.unwrap()]);
}

#[test]
fn a_moved_method_has_one_entry_and_the_old_file_remains_navigable() {
    let lib = Lib::trees(&[("a.rs", "fn f(){ work(); }")], &[("b.rs", "fn f(){ work(); }")]);
    let (verdict, _) = lib.verdict(r#"file "a.rs" => "b.rs" {}"#, ViewFold::default());
    let (graphs, mut project) = verdict.review_graphs().unwrap();
    verdict.index_project(&mut project);
    assert_eq!(project.moved_files, [("a.rs".into(), "b.rs".into())].into());
    assert_eq!(project.files["a.rs"], Removed);
    assert_eq!(project.files["b.rs"], Added);
    assert_eq!(graphs, Vec::<MethodGraph>::new());
    assert_eq!(project.context.len(), 1);
    assert_eq!(project.context[0].old.file, "a.rs");
    assert_eq!(project.context[0].new.file, "b.rs");
    assert_eq!(project.context[0].statements, [1]);
    assert_eq!(project.statement_files[&1], ["a.rs".into(), "b.rs".into()].into());
}

#[test]
fn one_rewrite_owns_both_files_and_both_methods_with_the_same_name() {
    let old = "fn run() { if n > limit { work(); } }";
    let new = "fn run() { if n >= limit { work(); } }";
    let lib = Lib::trees(&[("a.rs", old), ("b.rs", old)], &[("a.rs", new), ("b.rs", new)]);
    let (verdict, _) = lib.verdict("rewrite { n > limit } => { n >= limit }", ViewFold::Removed);
    let (graphs, project) = verdict.review_graphs().unwrap();
    assert_eq!(graphs.len(), 2);
    assert!(graphs.iter().all(|graph| graph.statements == [1]));
    assert_eq!(project.statement_files[&1], ["a.rs".into(), "b.rs".into()].into());
}

#[test]
fn moving_a_comment_preserves_the_method_link_without_building_the_unchanged_flow() {
    let old = "fn f() {
    // The place.
    first();
    last();
}
";
    let new = "fn f() {
    first();
    // The place.
    last();
}
";
    let lib = Lib::of(old, new);
    let (verdict, _) = lib.verdict(r#"move comment "The place" to before { last(); }"#, ViewFold::Removed);
    let (graphs, project) = verdict.review_graphs().unwrap();
    assert_eq!(graphs, Vec::<MethodGraph>::new());
    assert_eq!(project.context[0].statements, [1]);
    assert_eq!(project.statement_files[&1], ["src/lib.rs".into()].into());
}

#[test]
fn a_moved_body_with_a_rewritten_signature_and_an_extraction_has_one_graph() {
    let lib = Lib::trees(
        &[("a.rs", "impl S { fn run(&self) { first(); extra(); last(); } }"), ("b.rs", "impl S {}")],
        &[
            ("a.rs", "impl S {}"),
            (
                "b.rs",
                "impl S { pub fn run(&self) { first(); self.more(); last(); } fn more(&self) { extra(); } }",
            ),
        ],
    );
    let intent = r#"file "a.rs" { in impl { S } {
        move fn run to impl { S } in file "b.rs" {
            replace { fn run } => { pub fn run }
            move { extra(); } => { self.more(); } to fn more in impl { S } in file "b.rs"
        }
    } }"#;
    let (verdict, _) = lib.verdict(intent, ViewFold::Removed);
    let (graphs, project) = verdict.review_graphs().unwrap();
    assert_eq!(project.statement_files[&2], ["a.rs".into(), "b.rs".into()].into());
    assert_eq!(graphs.len(), 2);
    let run = graphs.iter().find(|graph| graph.old.is_some()).unwrap();
    assert_eq!(run.new.as_ref().unwrap().file, "b.rs");
    assert_eq!(run.statements, [1, 2, 3]);
    let owner = project
        .items
        .iter()
        .find(|i| i.old.as_ref().is_some_and(|s| s.file == "a.rs" && s.id == run.old.as_ref().unwrap().item))
        .unwrap();
    assert_eq!(owner.status, semilla_core::view::Status::Moved);
    assert_eq!(owner.new.as_ref().unwrap().file, "b.rs");
    assert_eq!(Flow(run.clone()).node("last()").status, Same);
}

#[test]
fn the_index_connects_implementations_to_paths_and_keeps_bodyless_items() {
    let model = "pub struct Boxed<T> { value: T } pub trait Read { type Output; fn read(&self); } enum State { Idle, Ready }";
    let old = "use crate::model::{Boxed as Cell,Read}; impl<T> Read for Cell<T> { type Output=T; fn read(&self){ before(); } }";
    let new = old.replace("before()", "after()");
    let lib = Lib::trees(&[("model.rs", model), ("lib.rs", old)], &[("model.rs", model), ("lib.rs", &new)]);
    let (verdict, _) = lib.verdict("replace { before() } => { after() }", ViewFold::default());
    let (graphs, mut project) = verdict.review_graphs().unwrap();
    verdict.index_project(&mut project);
    let at = |file: &str, name: &str| {
        project
            .items
            .iter()
            .find(|i| i.new.as_ref().is_some_and(|s| s.file == file && s.name == name))
            .unwrap()
    };
    let method = at("lib.rs", "fn read");
    let implementation = project.items.iter().find_map(|i| i.new.as_ref().filter(|s| s.kind == "impl")).unwrap();
    assert_eq!(implementation.target.as_deref(), Some("Cell"));
    assert_eq!(implementation.trait_path.as_deref(), Some("Read"));
    assert_eq!(method.new.as_ref().unwrap().parent, Some(implementation.id));
    assert_eq!(method.statements, [1]);
    assert_eq!(graphs.len(), 1);
    assert_eq!(graphs[0].new.as_ref().unwrap().item, method.new.as_ref().unwrap().id);
    let imports = project.items.iter().flat_map(|i| &i.new.as_ref().unwrap().imports).collect::<Vec<_>>();
    assert_eq!(imports[0], &("Cell".into(), "crate::model::Boxed".into()));
    assert_eq!(at("model.rs", "fn read").status, Same);
    assert_eq!(
        at("model.rs", "field value").new.as_ref().unwrap().parent,
        Some(at("model.rs", "struct Boxed").new.as_ref().unwrap().id)
    );
    assert_eq!(at("model.rs", "variant Ready").status, Same);
}

#[test]
fn the_source_impl_links_to_a_move_that_keeps_every_token() {
    let lib = Lib::trees(
        &[("a.rs", "impl S { fn run(&self) {} }"), ("b.rs", "impl S {}")],
        &[("a.rs", "impl S {}"), ("b.rs", "impl S { fn run(&self) {} }")],
    );
    let (verdict, _) = lib.verdict(
        r#"file "a.rs" { move fn run in impl { S } to impl { S } in file "b.rs" }"#,
        ViewFold::default(),
    );
    let (_, project) = verdict.review_graphs().unwrap();
    assert_eq!(project.items.len(), 3);
    for declaration in &project.items {
        assert_eq!(declaration.statements, [1], "{declaration:?}");
    }
}

#[test]
fn an_edit_in_a_callback_keeps_the_pipeline_and_the_local_flow() {
    let old = "fn f(){ xs.iter().enumerate().filter_map(|(id, él)| { if !él.ok {return None;} Some(S {value: él}) }).collect(); }";
    let new = old.replace("value: él", "item: id, value: él");
    let lib = Lib::trees(&[("a.rs", old)], &[("a.rs", &new)]);
    let (verdict, _) = lib.verdict("in fn f { add { item: id, } before { value: él } }", ViewFold::default());
    let graphs = verdict.method_graphs().unwrap();
    let [outer, closure] = graphs.as_slice() else { panic!("{graphs:#?}") };
    let label = outer.nodes.iter().find(|n| n.status == Changed).unwrap().new.as_ref().unwrap();
    let chain = &label.chains[0];
    assert_eq!(
        chain.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(),
        ["iter", "enumerate", "filter_map", "collect"]
    );
    assert_eq!(chain[2].callbacks, [closure.new.as_ref().unwrap().callback.unwrap()]);
    let edits = label.edits.iter().map(|&(lo, hi)| &label.text[lo..hi]).collect::<String>();
    assert_eq!(edits, "item:id,");
    assert!(closure.edges.iter().all(|edge| edge.status == Same));
}

#[test]
fn function_sources_own_calls_inside_callbacks_but_exclude_nested_functions() {
    let source = "impl A {\n    pub fn café(&self) {\n        run(|| self.go()); fn inner() { hidden(); } A::end();\n    }\n}";
    let lib = Lib::trees(&[], &[("a.rs", source)]);
    let (verdict, _) = lib.verdict(r#"add file "a.rs""#, ViewFold::default());
    let (_, project) = verdict.review_graphs().unwrap();
    let function = project
        .items
        .iter()
        .filter_map(|item| item.new.as_ref()?.function.as_ref())
        .find(|f| f.first == 2)
        .unwrap();
    let calls = function
        .calls
        .iter()
        .map(|call| {
            assert_eq!(call.line, 3);
            assert_eq!(&function.text[call.offset..call.offset + call.name.len()], call.name);
            (call.qualifier.as_str(), call.name.as_str())
        })
        .collect::<Vec<_>>();
    assert_eq!(calls, [("", "run"), ("Self", "go"), ("A", "end")]);
}
