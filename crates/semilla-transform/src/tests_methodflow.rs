//! Check the index of a review: the pairs of the declarations, their statements, and the files
//! of each statement.

use semilla_core::methodflow::ProjectItem;
use semilla_core::view::Status::{Changed, Moved, Same};

use crate::ViewFold;
use crate::tests_view37::Lib;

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
    let mut project = verdict.project().unwrap();
    let [main, sibling] = project.items.as_slice() else {
        panic!("{:#?}", project.items)
    };
    assert_eq!((main.status, sibling.status), (Changed, Same));
    let [old, new] = [&sibling.old, &sibling.new].map(|site| site.as_ref().unwrap());
    assert_eq!((new.name.as_str(), old.line, new.line), ("fn stay", 2, 3));
    verdict.index_project(&mut project);
    let added = project.items[2..].iter().map(|item| item.new.as_ref().unwrap());
    let added: Vec<_> = added.map(|site| (site.file.as_str(), site.name.as_str())).collect();
    assert_eq!(added, [("util.rs", "mod m"), ("util.rs", "fn helper")]);
}

#[test]
fn a_moved_method_has_one_entry_and_the_old_file_remains_navigable() {
    let lib = Lib::trees(&[("a.rs", "fn f(){ work(); }")], &[("b.rs", "fn f(){ work(); }")]);
    let (verdict, _) = lib.verdict(r#"file "a.rs" => "b.rs" {}"#, ViewFold::default());
    let mut project = verdict.project().unwrap();
    verdict.index_project(&mut project);
    assert_eq!(project.moved_files, [("a.rs".into(), "b.rs".into())].into());
    let [function] = project.items.as_slice() else {
        panic!("{:#?}", project.items)
    };
    let files = [&function.old, &function.new].map(|site| site.as_ref().unwrap().file.as_str());
    assert_eq!((files, function.status), (["a.rs", "b.rs"], Moved));
    assert_eq!(function.statements, [1]);
    assert_eq!(project.statement_files[&1], ["a.rs".into(), "b.rs".into()].into());
}

#[test]
fn one_rewrite_owns_both_files_and_both_methods_with_the_same_name() {
    let old = "fn run() { if n > limit { work(); } }";
    let new = "fn run() { if n >= limit { work(); } }";
    let lib = Lib::trees(&[("a.rs", old), ("b.rs", old)], &[("a.rs", new), ("b.rs", new)]);
    let (verdict, _) = lib.verdict("rewrite { n > limit } => { n >= limit }", ViewFold::Removed);
    let project = verdict.project().unwrap();
    assert_eq!(project.items.len(), 2);
    assert!(project.items.iter().all(|item| item.statements == [1]));
    assert_eq!(project.statement_files[&1], ["a.rs".into(), "b.rs".into()].into());
}

#[test]
fn moving_a_comment_changes_its_function() {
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
    let project = verdict.project().unwrap();
    assert_eq!(project.items[0].statements, [1]);
    assert_eq!(project.statement_files[&1], ["src/lib.rs".into()].into());
}

#[test]
fn a_moved_body_with_a_rewritten_signature_and_an_extraction_has_one_entry() {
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
    let project = verdict.project().unwrap();
    assert_eq!(project.statement_files[&2], ["a.rs".into(), "b.rs".into()].into());
    let at = |item: &ProjectItem| item.old.as_ref().is_some_and(|site| site.name == "fn run");
    let run = project.items.iter().find(|item| at(item)).unwrap();
    assert_eq!(run.statements, [1, 2, 3]);
    assert_eq!(run.status, Moved);
    assert_eq!(run.new.as_ref().unwrap().file, "b.rs");
}

#[test]
fn the_index_connects_implementations_to_paths_and_keeps_bodyless_items() {
    let model = "pub struct Boxed<T> { value: T } pub trait Read { type Output; fn read(&self); } enum State { Idle, Ready }";
    let old = "use crate::model::{Boxed as Cell,Read}; impl<T> Read for Cell<T> { type Output=T; fn read(&self){ before(); } }";
    let new = old.replace("before()", "after()");
    let lib = Lib::trees(&[("model.rs", model), ("lib.rs", old)], &[("model.rs", model), ("lib.rs", &new)]);
    let (verdict, _) = lib.verdict("replace { before() } => { after() }", ViewFold::default());
    let mut project = verdict.project().unwrap();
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
    assert_eq!(method.new.as_ref().unwrap().parent, Some(implementation.id));
    assert_eq!(method.statements, [1]);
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
    let project = verdict.project().unwrap();
    assert_eq!(project.items.len(), 3);
    for declaration in &project.items {
        assert_eq!(declaration.statements, [1], "{declaration:?}");
    }
}

#[test]
fn a_function_source_starts_at_its_first_line_and_a_function_with_no_body_has_none() {
    let source = "trait A {\n    /// Go.\n    fn go(&self) {\n        end();\n    }\n    fn stop(&self);\n}";
    let lib = Lib::trees(&[], &[("a.rs", source)]);
    let (verdict, _) = lib.verdict(r#"add file "a.rs""#, ViewFold::default());
    let project = verdict.project().unwrap();
    let sites = project.items.iter().map(|item| item.new.as_ref().unwrap());
    let functions: Vec<_> = sites.filter(|site| site.kind == "fn").collect();
    let [go, stop] = functions.as_slice() else { panic!("{functions:#?}") };
    let body = go.function.as_ref().unwrap();
    assert_eq!((body.first, go.line, go.end), (2, 3, 5));
    assert_eq!(body.text, "/// Go.\n    fn go(&self) {\n        end();\n    }");
    assert!(stop.function.is_none());
}
