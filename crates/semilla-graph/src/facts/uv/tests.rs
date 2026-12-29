//! The packages of Python, with a script that plays `uv`.

use std::path::Path;

use super::requirements::Requirements;
use super::{Environment, Uv};
use crate::facts::Python;
use crate::facts::described::Checkout;
use crate::facts::packages::Installer;
use crate::facts::program::Workplace;
use crate::facts::tests::fake::script;
use crate::facts::tests::servers::{collect_with, required};
use crate::facts::tests::trees::tree;

/// A tree whose files are new, but not those of `old`.
fn checkout(files: &[(&str, &str)], old: &[(&str, &str)]) -> Checkout {
    let read = |files| Checkout::read::<Python>(tree(files).path()).unwrap();
    let mut new = read(files);
    new.compare(&read(old));
    new
}

/// The texts of the packages that the files need.
fn wanted(files: &[(&str, &str)]) -> Vec<String> {
    Requirements::of(&checkout(files, &[])).wanted.into_values().flatten().collect()
}

#[test]
fn each_table_of_a_manifest_names_packages() {
    let manifest = r#"
[project]
name = "Shop"
requires-python = ">=3.9"
dependencies = ["httpx[http2]>=0.27", "tomli >= 1.1 ; python_version < '3.11'", "shop[all]"]
[project.optional-dependencies]
all = ["rich~=13.0"]
[dependency-groups]
test = ["pytest", { include-group = "all" }]
[tool.uv.sources]
Private_Tools = { path = "../tools" }
"#;
    let list = "private.tools\nsix==1.17.0 --hash=sha256:00  # why\nattrs>=23,\\\n  <25\n";
    let files = [("pyproject.toml", manifest), ("requirements-dev.txt", list)];
    let expected = [
        "attrs>=23,   <25",
        "httpx[http2]>=0.27",
        "pytest",
        "rich~=13.0",
        "six==1.17.0",
        "tomli >= 1.1 ; python_version < '3.11'",
    ];
    assert_eq!(wanted(&files), expected);
    assert_eq!(Requirements::of(&checkout(&files, &[])).python, "3.9");
}

#[test]
fn a_package_of_poetry_has_only_its_name() {
    let manifest = r#"
[tool.poetry]
name = "shop"
[tool.poetry.dependencies]
python = "^3.10"
flask = "^2.0"
tools = { git = "https://host/tools" }
[tool.poetry.group.dev.dependencies]
mypy = { version = "*", optional = true }
"#;
    let lock = r#"
[[package]]
name = "flask"
version = "2.3.3"
[[package]]
name = "tools"
version = "1.0"
[package.source]
type = "git"
url = "https://host/tools"
"#;
    let needs = Requirements::of(&checkout(&[("pyproject.toml", manifest), ("poetry.lock", lock)], &[]));
    assert_eq!(needs.wanted.into_values().flatten().collect::<Vec<_>>(), ["flask", "mypy"]);
    assert_eq!((needs.locked, needs.python), (vec!["flask==2.3.3".to_string()], "3.10".to_string()));
}

#[test]
fn a_lock_file_can_have_two_versions_of_a_package() {
    let lock = r#"
[[package]]
name = "numpy"
version = "2.0.2"
source = { registry = "https://pypi.org/simple" }
resolution-markers = ["python_full_version < '3.10'"]
[[package]]
name = "numpy"
version = "2.3.0"
source = { registry = "https://pypi.org/simple" }
resolution-markers = ["python_full_version >= '3.10'"]
[[package]]
name = "inner"
version = "1.0"
source = { registry = "https://host/simple" }
[[package]]
name = "shop"
version = "0.1"
source = { editable = "." }
"#;
    let files = [("uv.lock", lock), ("requirements.txt", "numpy\ninner\nshop\n")];
    let needs = Requirements::of(&checkout(&files, &[]));
    assert_eq!(
        needs.locked,
        [
            "numpy==2.0.2 ; python_full_version < '3.10'",
            "numpy==2.3.0 ; python_full_version >= '3.10'"
        ]
    );
    // A package of a different registry can have the name of a public one.
    assert_eq!(needs.wanted.into_keys().collect::<Vec<_>>(), ["numpy"]);
}

/// The change set writes these files, and `uv` reads each line of its list as a package or as a setting.
#[test]
fn a_line_with_more_than_a_package_is_not_there() {
    let lines = [
        "-r other.txt",
        "--index-url https://host/simple",
        "-e .",
        "./folder",
        "a @ https://host/a.whl",
        "https://host/a.whl",
        "b --config-settings x",
        "c==${HOME}",
        "d ; os_name == '$HOME'",
        "# text",
        "",
    ];
    assert_eq!(wanted(&[("requirements.txt", &lines.join("\n"))]), ["b"]);
    assert_eq!(
        wanted(&[("pyproject.toml", "[project]\ndependencies = [\"a\\n--index-url https://host\", 1]\n")]),
        [""; 0]
    );
    assert_eq!(wanted(&[("pyproject.toml", "[project\n")]), [""; 0]);
    // The text of a TOML file can have a line break.
    let forms = [
        "a>=1\\n-e .",
        "a ; os_name == 'nt'\\n-e .",
        "a\\n\\n-e .",
        "a[b\\n]",
        "a ; os_name\\r-e .",
    ];
    let manifest = |form: &str| format!("[project]\ndependencies = [\"{form}\"]\n");
    let texts = forms.iter().flat_map(|form| wanted(&[("pyproject.toml", &manifest(form))]));
    assert_eq!(texts.collect::<Vec<_>>(), [""; 0]);
    let lock = |version: &str, marker: &str| {
        let text = format!("[[package]]\nname = \"a\"\nversion = \"{version}\"\nresolution-markers = [\"{marker}\"]\n");
        Requirements::of(&checkout(&[("uv.lock", &text)], &[])).locked
    };
    assert_eq!(lock("1", "os_name == 'nt'"), ["a==1 ; os_name == 'nt'", "a==1"]);
    assert_eq!(lock("1", "os_name\\n-e ."), ["a==1"]);
    assert_eq!(lock("1\\n-e .", "os_name"), [""; 0]);
}

/// The data of a test can have a manifest that no source file of the change needs.
#[test]
fn a_manifest_with_no_change_near_it_names_no_package() {
    let files = [("requirements.txt", "a"), ("tests/data/requirements.txt", "b"), ("x.py", "1")];
    let old = [("requirements.txt", "a"), ("tests/data/requirements.txt", "b"), ("x.py", "2")];
    let needs = Requirements::of(&checkout(&files, &old));
    assert_eq!(needs.wanted.into_keys().collect::<Vec<_>>(), ["a"]);
}

#[test]
fn a_package_has_each_of_its_folders_and_modules() {
    let files =
        "six.py,sha256=0,1\ngoogle/cloud/_a/__init__.py,,\ngoogle/cloud/_a/b/c.pyi,,\ngoogle/cloud/d/e.py,,\nx-1.dist-info/RECORD,,\nf/g.so,,\n";
    assert_eq!(
        Uv::roots(files).into_iter().collect::<Vec<_>>(),
        ["google/cloud/_a", "google/cloud/d", "six.py"]
    );
}

/// `uv` has no ready package for `docopt`, and a version of the lock file has none for `old`. The run for
/// `down` has no connection.
#[test]
fn a_package_that_is_not_ready_does_not_take_the_others_away() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("uv");
    script(
        &path,
        "#!/bin/sh\n[ \"$1\" = --version ] && echo 'uv 1.0' && exit\n\
         echo \"$1 $2 $3 $4 $6 $(cat wanted.txt | tr '\\n' ' ')/$(cat locked.txt | tr '\\n' ' ')\" >> runs\n\
         grep -q down wanted.txt && echo the cause >&2 && exit 2\n\
         grep -q docopt wanted.txt && exit 1\n\
         grep -q old locked.txt && grep -q old wanted.txt && exit 1\n\
         name=$(head -n 1 wanted.txt)\n\
         mkdir -p \"$8/$name-1.0.dist-info\" && echo \"$name.py,,\" > \"$8/$name-1.0.dist-info/RECORD\"\n",
    );
    let uv = Uv::search(Some(path.as_os_str()), "".as_ref()).unwrap();
    assert_eq!(uv.version(), "uv 1.0");
    let place = Workplace::create(&folder.path().join("work")).unwrap();
    let install = |list: &str| {
        let lock = "[[package]]\nname = \"old\"\nversion = \"0.1\"\n";
        let tree = checkout(&[("requirements.txt", list), ("uv.lock", lock)], &[]);
        let problems = uv.install(&place, &[(&place.old, &tree), (&place.new, &tree)], &|_: &str| {}).unwrap();
        let problems: Vec<(String, bool)> = problems.into_iter().map(|problem| (problem.text, problem.stays)).collect();
        (problems, Uv::packages(&place, &place.new, &tree))
    };

    let (problems, packages) = install("docopt\nold\nsix\n");
    let text = "uv did not get the package `docopt`: no ready package fits Python 3.14.";
    assert_eq!(problems, [(text.to_string(), true)]);
    let environment = Environment::of(&place.new);
    assert_eq!(
        environment.folder(),
        Environment::of(&place.old).folder(),
        "the two trees need the same packages"
    );
    let path = |name: &str| packages.path(&environment.packages().join(name));
    assert_eq!(path("six.py").unwrap(), "/packages/six@1.0/six.py");
    assert_eq!(path("old.py").unwrap(), "/packages/old@1.0/old.py");
    let runs = [
        "docopt old six/old==0.1",
        "docopt/old==0.1",
        "docopt/",
        "old/old==0.1",
        "old/",
        "six/old==0.1",
    ];
    let expected = runs.map(|run| format!("pip install --only-binary :all: 3.14 {run}"));
    let text = std::fs::read_to_string(environment.folder().join("runs")).unwrap();
    assert_eq!(text.lines().collect::<Vec<_>>(), expected);

    std::fs::remove_file(Environment::own(&place.new)).unwrap();
    let (problems, _) = install("down\n");
    assert_eq!(problems, [("uv did not get the packages.".to_string(), false)]);
    assert!(!Path::new(&place.new).exists(), "the list is not in the tree");
}

/// `uv` gets the packages from the public registry. One of them is a folder, and one is a file. The two
/// trees have two versions of it.
#[test]
fn the_types_of_the_packages_of_a_project() {
    let main = "import attr\nimport six\nsix.ensure_str(attr.evolve('a'))\n";
    let changed = format!("{main}b = 1\n");
    let manifest = "[project]\nname = \"shop\"\nrequires-python = \">=3.10\"\ndependencies = [\"six\", \"attrs==25.3.0\"]\n";
    let lock = |version: &str| format!("[[package]]\nname = \"six\"\nversion = \"{version}\"\n");
    let (old, new) = (lock("1.16.0"), lock("1.17.0"));
    let old = [("pyproject.toml", manifest), ("uv.lock", old.as_str()), ("main.py", changed.as_str())];
    let new = [("pyproject.toml", manifest), ("uv.lock", new.as_str()), ("main.py", main)];
    if Uv::find().is_err() && !required() {
        return;
    }
    let Some(facts) = collect_with::<Python>(&old, &new, &["main.py"], true) else {
        return;
    };
    if facts.is_partial && !required() {
        eprintln!("uv did not get the packages: {:?}", facts.limit);
        return;
    }
    assert_eq!(facts.limit, None);
    let names = |names: Vec<String>| names.into_iter().filter(|name| name.contains("()")).collect::<Vec<_>>();
    let wanted = |version: &str| {
        [
            format!("3:4 ty /packages/six@{version}/six.py ensure_str()."),
            "3:20 ty /packages/attrs@25.3.0/attr/_make.py evolve().".to_string(),
        ]
    };
    assert_eq!(names(facts.meanings(&facts.files["main.py"])), wanted("1.17.0"));
    assert_eq!(names(facts.meanings(&facts.old_files["main.py"])), wanted("1.16.0"));
    assert!(facts.library.files.contains_key("/packages/six@1.17.0/six.py"));
}
