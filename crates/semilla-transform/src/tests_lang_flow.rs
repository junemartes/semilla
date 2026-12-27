//! The method graphs, the control flow and the declarations of Python and JavaScript.

use std::collections::BTreeSet;

use semilla_core::methodflow::{MethodGraph, ProjectFlow};

use crate::{Files, Mapping};

/// A route of a graph: the text of its two ends and its label.
type Route = (String, String, String);

struct Flow {
    graphs: Vec<MethodGraph>,
    project: ProjectFlow,
}

impl Flow {
    fn files(files: &[(&str, &str)]) -> Files {
        Files::from_texts(files.iter().map(|(path, text)| ((*path).to_string(), (*text).to_string())).collect())
    }

    /// The graphs of a new file.
    fn added(path: &str, text: &str) -> Flow {
        Flow::of(&[], &[(path, text)], &format!("add file {path:?}"))
    }

    fn of(old: &[(&str, &str)], new: &[(&str, &str)], intent: &str) -> Flow {
        let (old, new) = (Flow::files(old), Flow::files(new));
        let mapping = Mapping {
            old: &old,
            new: &new,
            text: intent,
        };
        let verdict = mapping.check();
        assert!(verdict.accepted(), "{}", verdict.report());
        let (graphs, mut project) = verdict.review_graphs().unwrap();
        verdict.index_project(&mut project);
        Flow { graphs, project }
    }

    /// The routes of the one graph whose name ends with `name`.
    fn routes(&self, name: &str) -> BTreeSet<Route> {
        let graph = self
            .graphs
            .iter()
            .find(|graph| graph.new.as_ref().is_some_and(|site| site.name.ends_with(name)));
        let names: Vec<_> = self.graphs.iter().filter_map(|graph| Some(&graph.new.as_ref()?.name)).collect();
        Flow::edges(graph.unwrap_or_else(|| panic!("no graph {name} in {names:?}")))
    }

    fn edges(graph: &MethodGraph) -> BTreeSet<Route> {
        let text = |at: usize| {
            graph.nodes[at]
                .new
                .as_ref()
                .map_or_else(String::new, |label| format!("{}:{}", label.line, label.text))
        };
        let edges = graph
            .edges
            .iter()
            .filter_map(|edge| Some((text(edge.from), text(edge.to), edge.new.clone()?)));
        edges.collect()
    }
}

/// The routes of the graph of the function `f` of a file: `from -LABEL-> to`.
fn drawn(path: &str, text: &str) -> Vec<String> {
    let flow = Flow::added(path, text);
    let bare = |end: &str| end.split_once(':').map_or(String::new(), |(_, text)| text.to_string());
    let routes = flow.routes("fn f").into_iter();
    routes
        .map(|(from, to, label)| format!("{} -{label}-> {}", bare(&from), bare(&to)))
        .collect()
}

fn has(routes: &[String], wanted: &[&str]) {
    let missing: Vec<&&str> = wanted.iter().filter(|route| !routes.iter().any(|own| own == **route)).collect();
    assert!(missing.is_empty(), "no route {missing:?} in {routes:#?}");
}

#[test]
fn a_python_try_leads_to_its_handlers_and_each_path_runs_the_finally() {
    let routes = drawn(
        "a.py",
        "def f():\n    for x in xs:\n        try:\n            a()\n            return 1\n        except E:\n            continue\n        else:\n            b()\n        finally:\n            c()\n    else:\n        d()\n",
    );
    has(
        &routes,
        &[
            "try -body-> a()",
            "try -throw-> except E",
            "except E -match-> continue",
            "except E -throw-> c()",
            "return 1 -return-> c()",
            "continue -continue-> c()",
            "c() --> finally",
            "finally -done-> for x in xs",
            "finally -return-> Exit",
            "finally -continue-> for x in xs",
            "finally -throw-> Exit",
            "for x in xs -done-> d()",
        ],
    );
}

#[test]
fn a_switch_runs_into_the_next_case_and_tests_its_default_last() {
    let routes = drawn(
        "a.ts",
        "function f(a: A) {\n  switch (a) {\n    case 1: b();\n    default: c(); break;\n    case 2: return d;\n  }\n  e();\n}\n",
    );
    has(
        &routes,
        &[
            "switch (a) --> 1",
            "1 -next arm-> 2",
            "2 -next arm-> default",
            "b() --> c()",
            "break -break-> e()",
            "return d -return-> Exit",
        ],
    );
}

#[test]
fn a_python_match_with_no_arm_for_a_value_goes_on() {
    let routes = drawn("a.py", "def f(a):\n    match a:\n        case 1:\n            b()\n    c()\n");
    has(&routes, &["match a --> 1", "1 -match-> b()", "1 -no match-> c()", "b() --> c()"]);
}

#[test]
fn the_code_of_a_module_has_graphs_and_declarations() {
    let text = "import D, { Cell as C } from './model.js';\nimport * as N from '../x/index.js';\nimport J from './a.json' with { type: 'json' };\nexport class A extends N.B {\n  go = () => { this.run(); };\n}\nconst App = () => { if (a) b(); };\napp.get('/', (q) => { send(q); });\nlet n = 1;\n";
    let flow = Flow::added("src/app.js", text);
    let names: Vec<&str> = flow.graphs.iter().filter_map(|graph| Some(graph.new.as_ref()?.name.as_str())).collect();
    assert_eq!(
        names,
        [
            "class A > field `go = () => …`",
            "const App",
            "stmt `app.get('/', …`",
            "stmt `app.get('/', …` > closure at column 14"
        ]
    );
    let items: Vec<_> = flow.project.items.iter().filter_map(|item| item.new.as_ref()).collect();
    let imports: Vec<_> = items
        .iter()
        .flat_map(|item| &item.imports)
        .map(|(name, path)| format!("{name}={path}"))
        .collect();
    assert_eq!(imports, ["D=::src::model::D", "C=::src::model::Cell", "N=::x", "J=::src::a::J"]);
    let field = items.iter().find(|item| item.kind == "field").unwrap().function.as_ref().unwrap();
    assert_eq!((field.calls[0].name.as_str(), field.calls[0].qualifier.as_str()), ("run", "Self"));
    assert_eq!(&field.text[field.calls[0].offset..][..3], "run");
}

#[test]
fn a_declaration_of_python_has_the_offsets_and_the_text_of_the_file() {
    let text = "import os.path\nfrom ..pkg import thing\n\nclass A(B, m.C, metaclass=M):\n    def go(self):\n        x = 1\n        self.run(x)\n";
    let flow = Flow::added("a/b/c.py", text);
    let items: Vec<_> = flow.project.items.iter().filter_map(|item| item.new.as_ref()).collect();
    let imports: Vec<_> = items.iter().flat_map(|item| item.imports.clone()).collect();
    let pair = |name: &str, path: &str| (name.to_string(), path.to_string());
    assert_eq!(imports, [pair("os", "os"), pair("thing", "::a::pkg::thing")]);
    let class = items.iter().find(|item| item.kind == "class").unwrap();
    let method = items.iter().find(|item| item.kind == "fn").unwrap();
    assert_eq!((method.parent, method.start), (Some(class.id), text.find("def").unwrap()));
    let source = method.function.as_ref().unwrap();
    assert_eq!(source.text, "def go(self):\n        x = 1\n        self.run(x)");
    assert_eq!(&source.text[source.calls[0].offset..], "run(x)");
}

/// The lines of the control flow of one change to the function `f`.
fn control(path: &str, old: &str, new: &str, intent: &str) -> Vec<String> {
    let (old, new) = (Flow::files(&[(path, old)]), Flow::files(&[(path, new)]));
    let mapping = Mapping {
        old: &old,
        new: &new,
        text: intent,
    };
    let verdict = mapping.check();
    assert!(verdict.accepted(), "{}", verdict.report());
    verdict.control_flow().unwrap().into_values().flatten().collect()
}

#[test]
fn the_control_flow_of_python_names_each_decision_and_each_exit() {
    let old = "def f(a):\n    if a:\n        g()\n    elif b and c:\n        h()\n    try:\n        g()\n    except E:\n        k()\n    finally:\n        h()\n";
    let change = |from: &str, to: &str| control("a.py", old, &old.replace(from, to), &format!("replace {{ {from} }} => {{ {to} }}"));
    assert_eq!(
        change("b and c", "b or c"),
        [
            "- a.py:4  fn f → if a • else → elif b and c",
            "+ a.py:4  fn f → if a • else → elif b or c",
            "- a.py:4  fn f → if a • else → short circuit b and c",
            "+ a.py:4  fn f → if a • else → short circuit b or c",
        ]
    );
    assert_eq!(change("k()", "raise"), ["+ a.py:9  fn f → try → except E → raise"]);
    assert_eq!(
        change("except E", "except (E, F)"),
        ["- a.py:8  fn f → try → except E", "+ a.py:8  fn f → try → except (E, F)"]
    );
}

#[test]
fn the_control_flow_of_javascript_names_each_decision_and_each_exit() {
    let old = "function f(a) {\n  const x = a ? b : c;\n  switch (x) { case 1: g(); break; default: h(); }\n  do { k(); } while (a);\n  try { g(); } catch (e) { h(e); } finally { n(); }\n}\n";
    let change = |from: &str, to: &str| control("a.js", old, &old.replace(from, to), &format!("replace {{ {from} }} => {{ {to} }}"));
    assert_eq!(change("a ? b : c", "d ? b : c"), ["- a.js:2  fn f → if a ?", "+ a.js:2  fn f → if d ?"]);
    assert_eq!(change("h(e);", "throw e;"), ["+ a.js:5  fn f → try → catch (e) → throw e"]);
    assert_eq!(change("n();", "return n;"), ["+ a.js:5  fn f → try • finally → return n"]);
    assert_eq!(change("k();", "continue;"), ["+ a.js:4  fn f → do … while (a) → continue"]);
    assert_eq!(
        change("1", "2"),
        ["- a.js:3  fn f → switch (x) → case 1", "+ a.js:3  fn f → switch (x) → case 2"]
    );
}

/// The index has the methods of an untouched script, and only the name of a minified one: no
/// reader follows its code. A minified script that changes keeps its graphs.
#[test]
fn an_untouched_minified_script_has_no_methods_in_the_index() {
    let minified = format!("function packed(a){{first(a);return {}1}}\n", "a*2+".repeat(40));
    let changed = minified.replace("first(a)", "first(7)");
    let files = [("lib.js", "function read(a) {\n  return a\n}\n"), ("lib.min.js", &minified)];
    let old = [files[0], files[1], ("used.min.js", &minified)];
    let new = [files[0], files[1], ("used.min.js", &changed)];
    let flow = Flow::of(&old, &new, "file \"used.min.js\" { replace { first(a) } => { first(7) } }");
    let names = |of: &[semilla_core::methodflow::MethodSource]| of.iter().map(|m| m.new.file.clone()).collect::<Vec<_>>();
    assert_eq!(names(&flow.project.context), ["lib.js"]);
    assert_eq!(flow.project.files.keys().collect::<Vec<_>>(), ["lib.js", "lib.min.js", "used.min.js"]);
    assert_eq!(flow.graphs.len(), 1);
}
