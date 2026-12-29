//! The checks with the real programs. A test does nothing when its program is missing, unless
//! `SEMILLA_LANGUAGE_SERVER_TESTS` has the value `required`.

use std::collections::BTreeSet;
use std::path::Path;

use super::{Checker, Comparison, GoList, Tree, Tsc, Ty};

type Files<'f> = &'f [(&'f str, &'f str)];

/// A step in a folder of an author.
struct Step<'f> {
    /// The files that the two trees have.
    both: Files<'f>,
    old: Files<'f>,
    new: Files<'f>,
    /// The files that only the author has: packages, and the output of a program.
    author: Files<'f>,
}

impl Step<'_> {
    const EMPTY: Step<'static> = Step {
        both: &[],
        old: &[],
        new: &[],
        author: &[],
    };

    fn write(folder: &Path, files: &[&(&str, &str)]) {
        for (path, text) in files {
            let path = folder.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
    }

    /// What the program says about the step, or `None` when the program is missing.
    fn compare<C: Checker>(&self) -> Option<Comparison> {
        let folder = tempfile::tempdir().unwrap();
        let [author, copies, work] = ["author", "copies", "work"].map(|name| folder.path().join(name));
        let of = |files| self.both.iter().chain(files).collect::<Vec<_>>();
        Step::write(&author, &of(self.new));
        Step::write(&author, &self.author.iter().collect::<Vec<_>>());
        let tree = |name: &str, own| {
            let files = of(own).into_iter().map(|(path, _)| (*path).to_string());
            Tree {
                hash: name.to_string(),
                copy: copies.join(name),
                files: files.collect(),
                author: author.clone(),
                work: work.clone(),
            }
        };
        let (before, after) = (tree("before", self.old), tree("after", self.new));
        let found = C::find(&after);
        let required = std::env::var("SEMILLA_LANGUAGE_SERVER_TESTS").is_ok_and(|value| value == "required");
        assert!(found.is_ok() || !required, "the tests require {}: {:?}", C::NAME, found.err());
        let checker = found.ok()?;
        let changed = self.old.iter().chain(self.new).map(|(path, _)| (*path).to_string());
        let trees = Trees {
            changed: changed.collect(),
            before,
            after,
        };
        let result = trees.compare::<C>(|tree| {
            Step::write(&tree.copy, &of(if tree.hash == "before" { self.old } else { self.new }));
            Ok(())
        });
        // The answers of a slow program are stored, so the second run needs no copy.
        if checker.key(&trees.after).is_some() {
            assert_eq!(trees.compare::<C>(|_| panic!("the answer is stored")), result);
        }
        result
    }
}

struct Trees {
    before: Tree,
    after: Tree,
    changed: BTreeSet<String>,
}

impl Trees {
    fn compare<C: Checker>(&self, write: impl Fn(&Tree) -> anyhow::Result<()>) -> Option<Comparison> {
        let step = super::Step {
            before: &self.before,
            after: &self.after,
            changed: &self.changed,
            write,
        };
        Comparison::of::<C>(&step).unwrap()
    }
}

const CONFIG: &str =
    r#"{ "compilerOptions": { "strict": true, "module": "esnext", "moduleResolution": "bundler", "types": [] }, "include": ["src"] }"#;

#[test]
fn a_type_error_of_a_step_in_typescript() {
    let step = Step {
        both: &[("tsconfig.json", CONFIG), ("src/old.ts", "export const old: string = 1;\n")],
        old: &[("src/a.ts", "export const a = 1;\n")],
        new: &[(
            "src/a.ts",
            "import { gone } from \"./gone\";\nexport const a: { b: string } = { b: gone };\nexport const c: { d: string } = { d: 1 };\n",
        )],
        ..Step::EMPTY
    };
    let Some(result) = step.compare::<Tsc>() else { return };
    assert!(result.program.starts_with("tsc "), "{result:?}");
    assert_eq!(result.made.len(), 2, "{result:?}");
    assert!(
        result.made[0].starts_with("src/a.ts:1:22: TS2307: Cannot find module './gone'"),
        "{result:?}"
    );
    assert!(result.made[1].starts_with("src/a.ts:3:35: TS2322: "), "{result:?}");
    assert_eq!(result.limits, ["the tree has 1 error before the step too"]);
}

/// The packages of the author are there for the check, and a package of the tree itself leads to the
/// checked tree. An import of a package that the author does not have is no error of the step.
#[test]
fn the_check_of_typescript_uses_the_packages_of_the_author() {
    let step = Step {
        both: &[("tsconfig.json", CONFIG), ("package.json", "{}")],
        old: &[("src/a.ts", "")],
        new: &[
            (
                "src/a.ts",
                "import { size } from \"@big/box\";\nimport { x } from \"nowhere\";\nexport const a: string = size;\nexport { x };\n",
            ),
            ("src/b.ts", "import { size } from \"@big/box\";\nexport const b: string = size;\n"),
        ],
        author: &[
            (
                "node_modules/@big/box/package.json",
                r#"{ "name": "@big/box", "version": "1.0.0", "types": "x.d.ts" }"#,
            ),
            ("node_modules/@big/box/x.d.ts", "export declare const size: number;\n"),
        ],
    };
    let Some(result) = step.compare::<Tsc>() else { return };
    assert_eq!(result.made, ["src/b.ts:2:14: TS2322: Type 'number' is not assignable to type 'string'."]);
    assert!(result.limits[0].ends_with("the code that uses them: `nowhere`"), "{result:?}");
    assert!(
        result.limits[1].contains("the program does not know each import of the file: src/a.ts:3:14"),
        "{result:?}"
    );
}

/// Each project has its own settings, one project uses the declarations of a different one, and the
/// settings of a far project say nothing about a file.
#[test]
fn the_projects_of_typescript_with_references() {
    let part = |more: &str| {
        format!(
            r#"{{ "compilerOptions": {{ "composite": true, "strict": false, "module": "esnext", "moduleResolution": "bundler", "types": [], "outDir": "out", "rootDir": "src" }}, "include": ["src"]{more} }}"#
        )
    };
    let (util, app) = (part(""), part(r#", "references": [{ "path": "../util" }]"#));
    let step = Step {
        both: &[
            ("tsconfig.json", r#"{ "files": [], "references": [{ "path": "./app" }] }"#),
            ("app/tsconfig.json", &app),
            ("util/tsconfig.json", &util),
            ("util/src/index.ts", "export function size(name) { return 1; }\n"),
            (
                "strict/tsconfig.json",
                r#"{ "compilerOptions": { "strict": true, "types": [] }, "include": ["../util/src"] }"#,
            ),
            ("other.ts", ""),
        ],
        old: &[("app/src/main.ts", ""), ("lone.ts", "")],
        new: &[
            (
                "app/src/main.ts",
                "import { size } from \"../../util/src/index\";\nexport const a: string = size(1);\n",
            ),
            ("lone.ts", "const a: string = 1;\n"),
        ],
        ..Step::EMPTY
    };
    let Some(result) = step.compare::<Tsc>() else { return };
    assert_eq!(
        result.made,
        ["app/src/main.ts:2:14: TS2322: Type 'number' is not assignable to type 'string'."]
    );
    assert_eq!(
        result.limits,
        ["the program did not check these changed files, because no part of the project has them: `lone.ts`"]
    );
}

/// The old tree has an error in its settings, so it has no other error.
#[test]
fn an_error_in_the_settings_of_typescript_hides_the_other_errors() {
    let broken = r#"{ "compilerOptions": { "types": ["nowhere"] }, "include": ["src"] }"#;
    let step = Step {
        old: &[("tsconfig.json", broken), ("src/a.ts", "")],
        new: &[("tsconfig.json", CONFIG), ("src/a.ts", "export const a: string = 1;\n")],
        ..Step::EMPTY
    };
    let Some(result) = step.compare::<Tsc>() else { return };
    assert_eq!(result.made, [] as [&str; 0]);
    assert!(result.limits[0].contains("a different error hides the errors of this part"), "{result:?}");
}

const CART: &str = "class Cart:\n    size: int = 1\n";
const SHOP: &str = "from shop.cart import Cart\nfrom shop.gone import X\nimport nowhere\n\n\ndef run() -> str:\n    return Cart().size\n";
const NAMES: &str = "from .cart import Cart\n\n\ndef run(cart: Cart) -> str:\n    print(missing)\n    return cart.size\n";

/// A project with no settings of `ty` can run with an error of the types. A name with no definition is
/// an error in each project.
#[test]
fn an_error_of_a_step_in_python() {
    let step = Step {
        both: &[("src/shop/__init__.py", ""), ("src/shop/cart.py", CART)],
        old: &[("src/shop/main.py", ""), ("src/shop/names.py", "")],
        new: &[("src/shop/main.py", SHOP), ("src/shop/names.py", NAMES)],
        ..Step::EMPTY
    };
    let Some(result) = step.compare::<Ty>() else { return };
    assert_eq!(
        result.made,
        [
            "src/shop/main.py:2:6: import-not-found: Cannot resolve imported module `shop.gone`",
            "src/shop/names.py:5:11: unresolved-reference: Name `missing` used when not defined",
        ]
    );
    assert!(result.limits[0].ends_with("the code that uses them: `nowhere`"), "{result:?}");
    assert!(
        result.limits[1].contains("the program does not know each import of the file: src/shop/main.py:7:"),
        "{result:?}"
    );
    assert!(result.limits[2].contains("the project has no settings of the program"), "{result:?}");

    let settings = [("pyproject.toml", "[tool.ty.src]\ninclude = [\"src\"]\n")];
    let both: Vec<_> = settings.into_iter().chain(step.both.iter().copied()).collect();
    let result = Step { both: &both, ..step }.compare::<Ty>().unwrap();
    assert!(
        result.made[2].starts_with("src/shop/names.py:6:12: invalid-explicit-return"),
        "{result:?}"
    );
}

/// A step that removes a name must remove each import of it. An import in a `try` can fail, and a module
/// can make its names when it runs. An unknown import does not explain a name with no definition, but
/// an import of all names does.
#[test]
fn a_step_in_python_that_removes_a_name() {
    let step = Step {
        both: &[
            ("shop/__init__.py", ""),
            ("shop/made.py", "globals()[\"box\"] = 1\n"),
            ("shop/a.py", "import nowhere\nfrom shop.cart import size\n\nprint(nowhere, size)\n"),
            (
                "shop/b.py",
                "try:\n    from shop.cart import (\n        size,\n    )\nexcept ImportError:\n    size = 1\n",
            ),
        ],
        old: &[("shop/cart.py", "size = 1\n")],
        new: &[
            ("shop/cart.py", "width = 1\n"),
            ("shop/c.py", "from shop.made import box\n\nprint(box)\n"),
            ("shop/d.py", "import nowhere\n\nprint(nowhere, gone)\n"),
            ("shop/e.py", "from nowhere import *\n\nprint(all_of_it)\n"),
        ],
        ..Step::EMPTY
    };
    let Some(result) = step.compare::<Ty>() else { return };
    assert_eq!(
        result.made,
        [
            "shop/a.py:2:23: missing-module-member: Module `shop.cart` has no member `size`",
            "shop/d.py:3:16: unresolved-reference: Name `gone` used when not defined",
        ]
    );
    let marked = |cause: &str| result.limits.iter().find(|limit| limit.contains(cause)).unwrap();
    assert!(marked("each import of the file").contains("shop/e.py:3:7: "), "{result:?}");
    let run = marked("the code can run with it");
    assert!(run.contains("shop/b.py:3:9: ") && run.contains("shop/c.py:1:23: "), "{result:?}");
}

/// The environment of the author has a package, and only the author has a file that a tool made.
#[test]
fn the_check_of_python_uses_the_environment_of_the_author() {
    let step = Step {
        both: &[("shop/__init__.py", "")],
        old: &[("shop/main.py", "")],
        new: &[("shop/main.py", "import box\nfrom shop.made import x\n\nprint(x, box.size, box.gone)\n")],
        author: &[
            (".venv/pyvenv.cfg", "home = /usr/bin\nversion = 3.13.5\n"),
            (".venv/lib/python3.13/site-packages/box.py", "size = 1\n"),
            ("shop/made.py", "x = 1\n"),
        ],
    };
    let Some(result) = step.compare::<Ty>() else { return };
    assert_eq!(result.made, [] as [&str; 0]);
    assert!(result.limits[0].ends_with("the code that uses them: `shop.made`"), "{result:?}");
    assert!(result.limits[1].contains("Module `box` has no member `gone`"), "{result:?}");
}

const MODULE: &str = "module a.b/shop\n\ngo 1.24\n";

#[test]
fn an_error_of_a_step_in_go() {
    let step = Step {
        both: &[
            ("go.mod", MODULE),
            ("kit/kit.go", "package kit\n\nfunc Size() int { return 1 }\n"),
            ("old/old.go", "package old\n\nvar Old string = 1\n"),
        ],
        old: &[("main.go", "package main\n\nfunc main() {}\n"), ("web/web.go", "package web\n")],
        new: &[
            (
                "main.go",
                "package main\n\nimport \"a.b/shop/kit\"\n\nfunc main() { var a string = kit.Size(); _ = a }\n",
            ),
            (
                "main_test.go",
                "package main\n\nimport \"testing\"\n\nfunc TestIt(t *testing.T) { gone() }\n",
            ),
            (
                "web/web.go",
                "package web\n\nimport (\n\t\"a.b/shop/none\"\n\t\"c.d/other\"\n)\n\nvar A, B = none.A, other.B\n",
            ),
            ("win/win_windows.go", "package win\n\nvar Win string = 1\n"),
        ],
        ..Step::EMPTY
    };
    let Some(mut result) = step.compare::<GoList>() else { return };
    result.made.sort();
    assert_eq!(result.made.len(), 3, "{result:?}");
    assert!(result.made[0].starts_with("main.go:5:30: cannot use kit.Size()"), "{result:?}");
    assert_eq!(result.made[1], "main_test.go:5:29: undefined: gone");
    assert!(
        result.made[2].starts_with("web/web.go:4:2: ") && result.made[2].contains("a.b/shop/none"),
        "{result:?}"
    );
    let limits = [
        "the code that uses them: `c.d/other`",
        "these parts of the project: `a.b/shop/web`",
        "no part of the project has them: `win/win_windows.go`",
        "the tree has 1 error before the step too",
    ];
    assert_eq!(result.limits.len(), limits.len(), "{result:?}");
    result
        .limits
        .iter()
        .zip(limits)
        .for_each(|(limit, end)| assert!(limit.ends_with(end), "{limit}"));
}

/// A module of the tree uses the published version of a different one, or its folder.
#[test]
fn a_module_of_go_that_uses_a_different_module_of_the_tree() {
    let made = |manifest: &str| {
        let step = Step {
            both: &[
                ("go.mod", MODULE),
                ("kit/kit.go", "package kit\n\nfunc Size() int { return 1 }\n"),
                ("demo/go.mod", manifest),
            ],
            old: &[("demo/a.go", "package demo\n")],
            new: &[(
                "demo/a.go",
                "package demo\n\nimport (\n\t\"a.b/shop/kit\"\n\t\"a.b/shop/none\"\n)\n\nvar A, B = kit.Size(), none.B\n",
            )],
            ..Step::EMPTY
        };
        step.compare::<GoList>().map(|result| result.made)
    };
    let published = "module demo\n\ngo 1.24\n\nrequire a.b/shop v1.0.0\n";
    let Some(result) = made(published) else { return };
    assert_eq!(result, [] as [&str; 0]);
    let folder = made(&format!("{published}\nreplace a.b/shop => ../\n")).unwrap();
    assert_eq!(folder.len(), 1, "{folder:?}");
    assert!(folder[0].starts_with("demo/a.go:5:2: "), "{folder:?}");
}

/// Two modules of a tree have their own checks. A module can need a newer version of the program.
#[test]
fn a_module_of_go_that_the_program_cannot_read() {
    let step = Step {
        both: &[
            ("new/go.mod", "module new\n\ngo 9.1\n"),
            ("new/new.go", "package new\n"),
            ("own/go.mod", MODULE),
        ],
        old: &[("own/a.go", "package own\n")],
        new: &[("own/a.go", "package own\n\nvar A int = 1\n")],
        ..Step::EMPTY
    };
    let Some(result) = step.compare::<GoList>() else { return };
    assert_eq!(result.made, [] as [&str; 0]);
    assert_eq!(result.limits.len(), 1, "{result:?}");
    assert!(
        result.limits[0].starts_with("the program did not check the module of `new/go.mod`: go: "),
        "{result:?}"
    );
}

#[test]
fn a_step_with_no_file_of_the_program_and_a_tree_with_no_project() {
    let tree = Tree {
        hash: "a".to_string(),
        copy: "/none".into(),
        files: BTreeSet::from(["a.ts".to_string()]),
        author: "/none".into(),
        work: "/none".into(),
    };
    let causes = [Tsc::find(&tree).err(), Ty::find(&tree).err(), GoList::find(&tree).err()];
    let causes = causes.map(|cause| cause.unwrap().to_string());
    assert_eq!(
        causes,
        [
            "the tree has no `tsconfig.json`",
            "the tree has no file of Python",
            "the tree has no `go.mod`"
        ]
    );
    let trees = Trees {
        before: tree.clone(),
        after: tree,
        changed: BTreeSet::from(["README.md".to_string()]),
    };
    assert_eq!(trees.compare::<Tsc>(|_| panic!("the check makes no copy")), None);
}

/// A commit can hold a folder of packages, or a link with its name.
#[test]
fn a_folder_that_git_tracks_is_not_from_the_author() {
    let author = tempfile::tempdir().unwrap();
    let names = ["node_modules", ".venv", "venv"];
    for name in names {
        std::fs::create_dir(author.path().join(name)).unwrap();
    }
    let tree = Tree {
        hash: "a".to_string(),
        copy: "/none".into(),
        files: ["a.py", "node_modules", ".venv/bin/ty", "venv.py"].map(str::to_string).into(),
        author: author.path().into(),
        work: "/none".into(),
    };
    let found = names.map(|name| tree.installed(name));
    assert_eq!(found, [None, None, Some(author.path().join("venv"))]);
    assert_eq!(tree.installed("env"), None);
}
