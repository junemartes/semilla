//! The method graphs, the control flow and the declarations of Python and JavaScript, and the
//! browser copy of the graph builder (`semilla-ui/assets/context-flow.js`), which must give
//! the same graph for an unchanged method.

use std::collections::BTreeSet;
use std::process::{Command, Stdio};

use semilla_core::methodflow::{MethodGraph, NodeLabel, ProjectFlow};

use crate::{Files, Mapping};

/// A route of a graph: the text of its two ends and its label.
type Route = (String, String, String);

/// The nodes and the edges of a graph that the browser builds.
type Drawn = (Vec<NodeLabel>, BTreeSet<(usize, usize, String)>);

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

    /// The graph of each method that the browser builds; `None` when Node is unavailable.
    fn browser(sources: &[semilla_core::methodflow::MethodSource]) -> Option<Vec<Drawn>> {
        let script = concat!(env!("CARGO_MANIFEST_DIR"), "/../semilla-ui/assets/context-flow.js");
        let mut node = match Command::new("node")
            .args(["-e", BROWSER, script])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
        {
            Ok(node) => node,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                eprintln!("skip the browser graphs because Node is unavailable");
                return None;
            }
            Err(error) => panic!("{error}"),
        };
        serde_json::to_writer(node.stdin.take().unwrap(), sources).unwrap();
        let output = node.wait_with_output().unwrap();
        assert!(output.status.success());
        Some(serde_json::from_slice(&output.stdout).unwrap())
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

/// Samples with each control structure of each language.
const PYTHON: &str = r#"def f(a, b):
    x = a and b
    if a or not b:
        return 1
    elif b:
        pass
    else:
        x = 2
    y = a if b else c
    for i in xs:
        continue
    else:
        g()
    while a:
        break
    try:
        h()
    except E as e:
        raise
    except (A, B):
        raise X from e
    else:
        k()
    finally:
        z()
    with open(p) as fh:
        fh.read()
    match a:
        case 1 if b:
            return 2
        case _:
            pass
import os.path as p, sys
from .model import Cell as C, D
from pkg.x import *
class A(B, m.C, metaclass=M):
    def go(self): return [x for x in a if b and c]
    f = lambda x: x
g = lambda x: x + 1
if __name__ == "__main__":
    main()
match a:
    case x if y: pass
def nested():
    while a and b:
        try:
            try:
                if c:
                    break
                continue
            finally:
                one()
        except E:
            return 1
        except:
            two()
        finally:
            three()
    else:
        four()
    match v:
        case 1:
            pass
"#;
const SCRIPT: &str = r#"function f(a, b) {
  const x = a && b;
  let y = a ?? b;
  if (a || !b) return 1;
  else if (b) { g(); }
  else x = 2;
  const z = a ? b : c;
  outer: for (const i of xs) { continue outer; }
  for (let i = 0; i < 3; i++) g(i);
  while (a) { break; }
  do { g(); } while (a);
  try { h(); } catch (e) { throw e; } finally { k(); }
  switch (a) {
    case 1:
    case 2: g(); break;
    case 3: { h(); }
    default: return 2;
  }
  const w = async (q) => { await q; return a?.b; };
  { g(); }
}
for (;;) { x: { break x; } }
const App = (a) => { return a; };
export const h = async function (a) { return a; };
export default function () { return 1; }
class A extends B { constructor(a) { super(a); } get x() { return 1; } go = () => { f(); }; static { a && b(); } }
app.get('/', (req, res) => { res.send(1); });
if (a) { b(); }
module.exports = { a() { return 1; }, b: () => 2 };
import D, { Cell as C, E } from './model';
import * as N from "../x/y.js";
const { q } = require('./z');
function g() { return function* named() { yield 1; }; }
function nested() {
  a: while (x && y) {
    try { switch (z) { case 1: continue a; default: break; case 2: break a; } }
    finally { one(); }
    do { if (p) continue; if (q) break; } while (r || s);
  }
  for (const k in o) { try { return k; } catch { two(); } }
  for (;;) { if (v ?? w) break; }
}
"#;
const RUST: &str = r"fn f(a: A) -> R {
    let x = a && b;
    if a || !b { return Err(1); } else if let Some(c) = b { g()?; } else { h(); }
    let Some(q) = z else { return Ok(2) };
    'o: for i in xs { if i { continue 'o; } break; }
    while a && c { loop { break; } }
    match a { A::B if t => { g(); } A::C => h(), _ => {} }
    let v = 'b: { if n { break 'b 1; } 2 };
    xs.iter().map(|i| { if i { return 1; } i })
}
";

/// Reads the methods with no edit, and prints the nodes and the routes that the browser draws
/// for each.
const BROWSER: &str = r"
global.window = global;
require(process.argv[1]);
const draw = source => { const { nodes, edges } = contextGraph(source); return [nodes.map(n => n.new), edges.map(e => [e.from, e.to, e.new])]; };
console.log(JSON.stringify(JSON.parse(require('node:fs').readFileSync(0, 'utf8')).map(draw)));
";

#[test]
fn the_browser_draws_the_graph_of_the_check_for_each_structure() {
    for (path, text) in [("a.py", PYTHON), ("a.js", SCRIPT), ("a.rs", RUST)] {
        let checked = Flow::added(path, text);
        let same = Flow::of(
            &[(path, text), ("n.md", "a\n")],
            &[(path, text), ("n.md", "b\n")],
            r#"file "n.md" changed"#,
        );
        let sources = &same.project.context;
        assert_eq!(checked.graphs.len(), sources.len(), "{path}");
        let Some(drawn) = Flow::browser(sources) else { return };
        drawn.into_iter().zip(sources).for_each(|((nodes, edges), source)| {
            let graph = checked.graphs.iter().find(|graph| graph.new.as_ref() == Some(&source.new)).unwrap();
            let own: Vec<NodeLabel> = graph.nodes.iter().filter_map(|node| node.new.clone()).collect();
            assert_eq!(nodes, own, "{path}: {}", source.new.name);
            let own = graph.edges.iter().map(|edge| (edge.from, edge.to, edge.new.clone().unwrap()));
            assert_eq!(edges, own.collect(), "{path}: {}", source.new.name);
        });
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
    let text = "import D, { Cell as C } from './model.js';\nimport * as N from '../x/index.js';\nexport class A extends N.B {\n  go = () => { this.run(); };\n}\nconst App = () => { if (a) b(); };\napp.get('/', (q) => { send(q); });\nlet n = 1;\n";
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
    assert_eq!(imports, ["D=::src::model::D", "C=::src::model::Cell", "N=::x"]);
    let class = items.iter().find(|item| item.kind == "class").unwrap();
    assert_eq!(
        (class.name.as_str(), class.bases.as_slice()),
        ("class A", ["N::B".to_string()].as_slice())
    );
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
    assert_eq!(class.bases, ["B", "m::C"]);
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
