//! The control flow and the declarations of Python and JavaScript.

use semilla_core::methodflow::ItemSite;

use crate::{Files, Mapping};

struct Flow;

impl Flow {
    fn files(files: &[(&str, &str)]) -> Files {
        Files::from_texts(files.iter().map(|(path, text)| ((*path).to_string(), (*text).to_string())).collect())
    }

    /// The index of a review that adds one file.
    fn added(path: &str, text: &str) -> Vec<ItemSite> {
        Flow::index(&[], &[(path, text)], &format!("add file {path:?}"))
    }

    /// The new side of each declaration in the index of a review.
    fn index(old: &[(&str, &str)], new: &[(&str, &str)], intent: &str) -> Vec<ItemSite> {
        let (old, new) = (Flow::files(old), Flow::files(new));
        let mapping = Mapping {
            old: &old,
            new: &new,
            text: intent,
        };
        let verdict = mapping.check();
        assert!(verdict.accepted(), "{}", verdict.report());
        let mut project = verdict.project().unwrap();
        verdict.index_project(&mut project);
        project.items.into_iter().filter_map(|item| item.new).collect()
    }
}

#[test]
fn the_code_of_a_module_has_declarations() {
    let text = "import D, { Cell as C } from './model.js';\nimport * as N from '../x/index.js';\nimport J from './a.json' with { type: 'json' };\nexport class A extends N.B {\n  go = () => { this.run(); };\n}\nconst App = () => { if (a) b(); };\napp.get('/', (q) => { send(q); });\nlet n = 1;\n";
    let items = Flow::added("src/app.js", text);
    let code = items.iter().filter(|item| item.function.is_some());
    let code: Vec<_> = code.map(|item| (item.kind.as_str(), item.name.as_str())).collect();
    assert_eq!(code, [("field", "field go"), ("const", "const App"), ("stmt", "stmt `app.get('/', …`")]);
    let imports: Vec<_> = items
        .iter()
        .flat_map(|item| &item.imports)
        .map(|(name, path)| format!("{name}={path}"))
        .collect();
    assert_eq!(imports, ["D=::src::model::D", "C=::src::model::Cell", "N=::x", "J=::src::a.json::J"]);
}

#[test]
fn a_declaration_of_python_has_the_offsets_and_the_text_of_the_file() {
    let text = "import os.path\nfrom ..pkg import thing\n\nclass A(B, m.C, metaclass=M):\n    def go(self):\n        x = 1\n        self.run(x)\n";
    let items = Flow::added("a/b/c.py", text);
    let imports: Vec<_> = items.iter().flat_map(|item| item.imports.clone()).collect();
    let pair = |name: &str, path: &str| (name.to_string(), path.to_string());
    assert_eq!(imports, [pair("os", "os"), pair("thing", "::a::pkg::thing")]);
    let class = items.iter().find(|item| item.kind == "class").unwrap();
    let method = items.iter().find(|item| item.kind == "fn").unwrap();
    assert_eq!((method.parent, method.start), (Some(class.id), text.find("def").unwrap()));
    let source = method.function.as_ref().unwrap();
    assert_eq!(source.text, "def go(self):\n        x = 1\n        self.run(x)");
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

/// No reader follows the code of a minified script, so an untouched one has no declarations. A
/// script that changes keeps them.
#[test]
fn an_untouched_minified_script_has_no_declarations_in_the_index() {
    let minified = format!("function packed(a){{first(a);return {}1}}\n", "a*2+".repeat(40));
    let changed = minified.replace("first(a)", "first(7)");
    let files = [("lib.js", "function read(a) {\n  return a\n}\n"), ("lib.min.js", &minified)];
    let old = [files[0], files[1], ("used.min.js", &minified)];
    let new = [files[0], files[1], ("used.min.js", &changed)];
    let items = Flow::index(&old, &new, "file \"used.min.js\" { replace { first(a) } => { first(7) } }");
    let files: Vec<_> = items.iter().map(|item| item.file.as_str()).collect();
    assert_eq!(files, ["used.min.js", "lib.js"]);
}
