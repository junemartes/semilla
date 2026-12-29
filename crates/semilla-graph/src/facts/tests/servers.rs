//! The collector of the languages with a language server. The tests with a real server do nothing
//! when it is missing. With `SEMILLA_LANGUAGE_SERVER_TESTS=required`, a missing server fails them.

use std::ffi::OsStr;

use super::fake::script;
use super::trees::tree;
use crate::facts::described::Host;
use crate::facts::hover::Hover;
use crate::facts::tool::Tool;
use crate::facts::{Analyzer, FactSource, Facts, FileNames, Home, LanguageServer, Meaning, Python, TypeScript};

/// True when a missing server or a missing network fails a test.
pub(in crate::facts) fn required() -> bool {
    std::env::var("SEMILLA_LANGUAGE_SERVER_TESTS").is_ok_and(|value| value == "required")
}

/// Collects the facts of two trees with the real server. The files of the old tree with a removed
/// line are `old_files`. Semilla gets no packages.
pub(in crate::facts) fn collect<T>(old: &[(&str, &str)], new: &[(&str, &str)], old_files: &[&str]) -> Option<Facts>
where
    LanguageServer<T>: Analyzer + std::fmt::Debug,
{
    collect_with::<T>(old, new, old_files, false)
}

pub(in crate::facts) fn collect_with<T>(old: &[(&str, &str)], new: &[(&str, &str)], old_files: &[&str], project_code: bool) -> Option<Facts>
where
    LanguageServer<T>: Analyzer + std::fmt::Debug,
{
    let program = LanguageServer::<T>::find();
    assert!(program.is_ok() || !required(), "the tests require a language server: {program:?}");
    let (old, new, work) = (tree(old), tree(new), tempfile::tempdir().unwrap());
    let source = FactSource {
        program: program.ok()?,
        old: old.path().to_path_buf(),
        new: new.path().to_path_buf(),
        author: None,
        old_files: old_files.iter().map(|path| (*path).to_string()).collect(),
        project_code,
        work: work.path().to_path_buf(),
    };
    Some(source.collect(|_| {}).unwrap())
}

impl Facts {
    /// The meaning of each name of a file: its line, its first column, and its symbol or the text
    /// of the variable. A path of a library has no version here.
    pub(in crate::facts) fn meanings(&self, file: &FileNames) -> Vec<String> {
        let names = file.names.iter().map(|name| {
            let meaning = match name.meaning {
                Meaning::Item(number) => self.symbols[number as usize].id.clone(),
                Meaning::Local(number) => file.locals[&number].text.clone(),
            };
            format!("{}:{} {}{meaning}", name.line, name.first, if name.definition { "= " } else { "" })
        });
        names.collect()
    }

    pub(in crate::facts) fn signature(&self, end: &str) -> &str {
        &self.symbols.iter().find(|symbol| symbol.id.ends_with(end)).unwrap().signature
    }

    /// The name and the file of each type of the variables of a file.
    pub(in crate::facts) fn types(file: &FileNames) -> Vec<(&str, &str)> {
        let types = file.locals.values().flat_map(|local| &local.types);
        types.map(|home| (home.name.as_str(), home.place.path.as_str())).collect()
    }
}

#[test]
fn the_facts_of_a_typescript_project() {
    let kit = "/** A box. */\nexport class Box {\n  size = 1\n}\n";
    let old = "import { Box } from 'kit'\nconst gone: Box = new Box()\ngone.size\n";
    let new = "import { Box } from 'kit'\nimport { a } from 'other'\nfunction run(box: Box) {\n  return [box.size].map(String)\n}\n";
    let files = |main| [("kit/package.json", r#"{ "name": "kit" }"#), ("kit/src/index.ts", kit), ("main.ts", main)];
    let Some(facts) = collect::<TypeScript>(&files(old), &files(new), &["main.ts"]) else {
        return;
    };
    let main = &facts.files["main.ts"];
    let wanted = [
        "1:9 tsc kit/src/index.ts Box#",
        "2:9 = import { a } from 'other'",
        "3:9 = tsc main.ts run().",
        "3:13 = box: Box",
        "3:18 tsc kit/src/index.ts Box#",
        "4:10 box: Box",
        "4:14 tsc kit/src/index.ts Box#size.",
        "4:20 tsc /typescript/lib/lib.es5.d.ts Array#map().",
        "4:24 tsc /typescript/lib/lib.es5.d.ts String#",
    ];
    assert_eq!(facts.meanings(main), wanted);
    assert_eq!(Facts::types(main), [("Box", "kit/src/index.ts")]);
    assert_eq!(facts.signature("main.ts run()."), "function run(box: Box): string[]");
    let class = facts.symbols.iter().find(|symbol| symbol.id.ends_with("Box#")).unwrap();
    assert_eq!((class.docs.as_deref(), &class.home), (Some("A box."), &Home::Index));
    assert!(facts.library.files["/typescript/lib/lib.es5.d.ts"].text.contains("map<U>"));
    let limit = facts.limit.as_deref().unwrap();
    assert!(limit.contains("A type from such a package shows as `any`."), "{limit}");

    let old = facts.meanings(&facts.old_files["main.ts"]);
    assert!(old.contains(&"3:5 tsc kit/src/index.ts Box#size.".to_string()), "{old:?}");
    assert_eq!(facts.old_files.len(), 1);
}

/// npm gets the packages from the registry. `mitt` has its own types, and the types of `ms` are in
/// a different package. The old tree has a different version of `mitt`.
#[test]
fn the_types_of_the_packages_of_a_project() {
    let manifest = |mitt: &str| format!(r#"{{ "dependencies": {{ "mitt": "{mitt}", "ms": "2.1.3" }} }}"#);
    let (old, new) = (manifest("2.1.0"), manifest("3.0.1"));
    let part = "import mitt from 'mitt'\nimport ms from 'ms'\nexport const all = mitt(), time = ms('1d')\n";
    // The folder and the file have one name.
    let files = |manifest, main| {
        [
            ("package.json", manifest),
            ("part/a.ts", part),
            ("part.ts", "export * from './part/a'\n"),
            ("main.ts", main),
        ]
    };
    let (old, new) = (
        files(&old, "import mitt from 'mitt'\nmitt()\n"),
        files(&new, "import { time } from './part'\n"),
    );
    let Some(facts) = collect::<TypeScript>(&old, &new, &["main.ts"]) else {
        return;
    };
    assert!(!facts.is_partial, "a different run has the same result");
    let end = "Semilla did not get the packages: this command runs no code of the project.";
    assert!(facts.limit.as_ref().is_some_and(|limit| limit.ends_with(end)), "{:?}", facts.limit);

    let facts = collect_with::<TypeScript>(&old, &new, &["main.ts"], true).unwrap();
    if facts.is_partial && !required() {
        eprintln!("npm did not get the packages: {:?}", facts.limit);
        return;
    }
    assert_eq!(facts.limit, None);
    let names = facts.meanings(&facts.files["part/a.ts"]);
    assert_eq!(names[0], "1:7 tsc /packages/mitt@3.0.1/index.d.ts mitt().");
    assert!(
        names[1].starts_with("2:7 tsc /packages/@types/ms@2.") && names[1].ends_with("/index.d.ts ms()."),
        "{names:?}"
    );
    assert_eq!(facts.signature("part/a.ts time."), "const time: number");
    assert_eq!(facts.meanings(&facts.files["main.ts"]), ["1:9 tsc part/a.ts time."]);
    assert!(facts.library.files["/packages/mitt@3.0.1/index.d.ts"].text.contains("interface Emitter"));

    let old = facts.meanings(&facts.old_files["main.ts"]);
    assert_eq!(old[0], "1:7 tsc /packages/mitt@2.1.0/index.d.ts mitt().");
    let gone = facts.symbols.iter().find(|symbol| symbol.id.contains("mitt@2.1.0")).unwrap();
    assert!(matches!(&gone.home, Home::Nowhere { name } if name == "mitt"), "{gone:?}");
}

/// JavaScript has no types in its text, and the server infers them.
#[test]
fn the_facts_of_a_javascript_project() {
    let files = [
        ("a.js", "export const $rate = 2\nexport function twice(n = 1) { return n * $rate }\n"),
        ("b.jsx", "import * as a from './a'\nconst C = () => <p>{a.twice(3)}</p>\n"),
    ];
    let Some(facts) = collect::<TypeScript>(&[], &files, &[]) else {
        return;
    };
    assert_eq!(facts.signature("a.js twice()."), "function twice(n?: number): number");
    let names = facts.meanings(&facts.files["a.js"]);
    assert_eq!(names.last().unwrap(), "2:42 tsc a.js $rate.");
    let names = facts.meanings(&facts.files["b.jsx"]);
    assert_eq!(names[2..], ["2:20 module \"./a\"", "2:22 tsc a.js twice()."]);
    assert_eq!(facts.limit, None, "each import leads to a file of the tree");
}

/// The old forms of a module: an import with an equals sign, and a function at a property.
#[test]
fn the_facts_of_an_old_module() {
    let files = [
        ("a.ts", "const kit = { size: 1 };\nexport = kit;\n"),
        ("b.ts", "import kit = require(\"./a\");\nexport const b = kit.size;\n"),
        ("c.js", "exports.run = function (n = 1) { return n };\nexports.run(2);\n"),
        ("d.js", "const c = require('./c');\nc.run(3);\n"),
    ];
    let Some(facts) = collect::<TypeScript>(&[], &files, &[]) else {
        return;
    };
    let names = |path: &str| facts.meanings(&facts.files[path]);
    assert_eq!(names("b.ts"), ["1:7 tsc a.ts kit.", "2:13 = tsc b.ts b.", "2:17 tsc a.ts kit."]);
    assert_eq!(
        names("c.js"),
        ["1:8 = tsc c.js run.", "1:24 = n: number", "1:40 n: number", "2:8 tsc c.js run."]
    );
    assert_eq!(names("d.js"), ["1:6 = tsc d.js c.", "2:2 tsc c.js run."]);
}

/// The top folder can be a package. A format in a string can have a value.
#[test]
fn the_facts_of_a_python_package_at_the_top() {
    let main = "from .model import Box\nfrom .part import wide\n\ndef run(box: Box, width: int):\n    return f\"{wide(box):>{width}}\"\n";
    let files = [
        ("__init__.py", ""),
        ("model.py", "class Box:\n    size = 1\n"),
        ("part/__init__.py", "from ..model import Box\n\ndef wide(box: Box): return box.size\n"),
        ("main.py", main),
    ];
    let Some(facts) = collect::<Python>(&[], &files, &[]) else {
        return;
    };
    let wanted = [
        "1:19 ty model.py Box#",
        "2:18 ty part/__init__.py wide().",
        "4:4 = ty main.py run().",
        "4:8 = box: Box",
        "4:13 ty model.py Box#",
        "4:18 = width: int",
        "5:14 ty part/__init__.py wide().",
        "5:19 box: Box",
        "5:26 width: int",
    ];
    let names = facts.meanings(&facts.files["main.py"]);
    let own: Vec<&str> = names.iter().map(String::as_str).filter(|name| !name.contains("/typeshed/")).collect();
    assert_eq!(own, wanted);
    assert_eq!(facts.meanings(&facts.files["part/__init__.py"])[0], "1:20 ty model.py Box#");
}

#[test]
fn the_facts_of_a_python_project() {
    let kit = "class Box:\n    \"\"\"A box.\"\"\"\n\n    def __init__(self, size: int):\n        self.size = size\n";
    let main = "import os\nfrom kit import Box\nimport absent\n\ndef run(box: Box):\n    return os.getcwd(), box.size\n";
    let files = [("src/kit/__init__.py", kit), ("main.py", main)];
    let Some(facts) = collect::<Python>(&[], &files, &[]) else {
        return;
    };
    let main = &facts.files["main.py"];
    let names = facts.meanings(main);
    let own: Vec<&str> = names.iter().map(String::as_str).filter(|name| !name.contains("/typeshed/")).collect();
    let wanted = [
        "1:7 = import os",
        "2:16 ty src/kit/__init__.py Box#",
        "3:7 = import absent",
        "5:4 = ty main.py run().",
        "5:8 = box: Box",
        "5:13 ty src/kit/__init__.py Box#",
        "6:11 import os",
        "6:24 box: Box",
        "6:28 ty src/kit/__init__.py Box#size.",
    ];
    assert_eq!(own, wanted);
    assert!(names.iter().any(|name| name.ends_with("stdlib/os/__init__.pyi getcwd().")), "{names:?}");
    assert_eq!(Facts::types(main), [("Box", "src/kit/__init__.py")]);
    assert_eq!(facts.signature("Box#size."), "size: int");
    let limit = facts.limit.as_deref().unwrap();
    assert!(limit.contains("A type from such a package shows as `Unknown`."), "{limit}");
}

/// Each server has its own form of the text about a name.
#[test]
fn the_text_about_a_name() {
    let typescript = |text: &str| TypeScript::signature(&Hover::new(text), "a");
    assert_eq!(
        typescript("```typescript\n(alias) function a(): void\n```\nThe text."),
        "function a(): void"
    );
    assert_eq!(typescript("```typescript\n(property) A.a: () => void\n```"), "A.a: () => void");
    let hover = Hover::new("```typescript\nconst a: 1\n```\nThe text.");
    assert_eq!(TypeScript::documentation(&hover), Some("The text."));
    assert_eq!(TypeScript::documentation(&Hover::new("```typescript\nconst a: 1\n```\n")), None);

    let python = |code: &str| Python::signature(&Hover::new(&format!("```python\n{code}\n```")), "a");
    assert_eq!(python("def a() -> int"), "def a() -> int");
    assert_eq!(python("int | None"), "a: int | None");
    assert_eq!(python("T@a (invariant)"), "a: T@a");
    assert_eq!(python("<class 'a'>"), "class a");
    assert_eq!(python("<module 'a'>"), "");
    assert_eq!(python("<types.UnionType special-form 'int | str'>"), "a = int | str");
    let hover = Hover::new("```python\nint\n```\n---\nThe text.");
    assert_eq!(Python::documentation(&hover), Some("The text."));
}

/// A version 6 of the compiler has no server.
#[test]
fn a_compiler_with_no_server_is_not_the_program() {
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path();
    script(&root.join("six/tsc"), "#!/bin/sh\necho Version 6.0.2\n");
    script(&root.join("seven/tsc"), "#!/bin/sh\necho Version 7.1.2\n");
    let version = |named: Option<&str>, folders: &[&str]| {
        let named = named.map(|path| root.join(path).into_os_string());
        let folders = std::env::join_paths(folders.iter().map(|folder| root.join(folder))).unwrap();
        let found = Host::<TypeScript>::search(named.as_deref(), &folders);
        found.map(|host| host.version).map_err(|error| format!("{error:#}"))
    };
    assert_eq!(version(None, &["none", "six", "seven"]).unwrap(), "Version 7.1.2");
    let error = version(Some("six/tsc"), &["seven"]).unwrap_err();
    assert!(
        error.starts_with("SEMILLA_TSC names the program") && error.contains("Version 6.0.2 has no language server"),
        "{error}"
    );
    let error = Host::<Python>::search(None, OsStr::new("")).unwrap_err().to_string();
    assert_eq!(error, "cannot find ty. Install the package `ty`, or set SEMILLA_TY");
}
