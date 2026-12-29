//! The language server `ty`, for Python.

use std::path::Path;
use std::sync::LazyLock;

use anyhow::Result;
use regex::Regex;
use semilla_tools::python::{Roots, TY};
use semilla_tools::setup::{Root, Setup};
use serde_json::json;

use super::described::{Checkout, Described, Project};
use super::hover::Hover;
use super::program::Workplace;
use super::tool::Tool;
use super::uv::{Environment, Uv};

#[derive(Clone, Copy, Debug)]
pub struct Python;

/// The end of the text about a type parameter: how the type changes with it.
static VARIANCE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r" \((?:in|co|contra|bi)variant\)$").expect("a correct pattern"));

/// The text about a special form of `typing`, such as an alias of a union.
static SPECIAL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^<(?:[\w.]+ )?special-form '(.*)'>$").expect("a correct pattern"));

/// The folders of the stubs in the home folder of `ty`.
const STUBS: &str = ".cache/ty/vendored/typeshed";

impl Tool for Python {
    const NAME: &'static str = "ty";

    /// The text about a variable is only its type. The text about a class can be the value of the
    /// class: `<class 'Box'>`. The text about a module says only its name.
    fn signature(hover: &Hover, name: &str) -> String {
        let code = hover.parts().map_or("", |(code, _)| code);
        let code = VARIANCE.find(code).map_or(code, |found| &code[..found.start()]);
        let is_item = ["def ", "class ", "async def ", "(", "bound method "]
            .iter()
            .any(|start| code.starts_with(start));
        if code.starts_with("<module ") {
            String::new()
        } else if code.is_empty() || is_item {
            code.to_string()
        } else if code.starts_with("<class ") {
            format!("class {name}")
        } else if let Some(form) = SPECIAL.captures(code) {
            format!("{name} = {}", &form[1])
        } else {
            format!("{name}: {code}")
        }
    }

    fn documentation(hover: &Hover) -> Option<&str> {
        let (_, text) = hover.parts()?;
        text.strip_prefix("---").map(str::trim).filter(|text| !text.is_empty())
    }
}

impl Described for Python {
    type Installer = Uv;

    const SETTING: &'static str = TY.setting;
    const INSTALL: &'static str = TY.install;
    const LANGUAGES: &'static [(&'static str, &'static str)] = &[("py", "python"), ("pyi", "python")];

    const UNKNOWN_IMPORT: &'static str = "ty does not have each package that the project imports. A type from such a package shows as `Unknown`.";

    fn version(program: &Path) -> Result<String> {
        Setup::version(program, "--version")
    }

    fn is_manifest(_: &str) -> bool {
        false
    }

    /// With no environment, `ty` reads the packages of this computer. So a tree with no package has an
    /// empty one.
    fn projects(folder: &Path, tree: &Checkout) -> Vec<Project> {
        let environment = Environment::of(folder);
        let start = environment.packages().join("README.txt").to_string_lossy().into_owned();
        let lines = format!("python = {}\npython-platform = \"all\"\n", json!(environment.folder()));
        let projects = Roots::projects(tree.files.keys().map(String::as_str)).into_iter();
        let projects = projects.map(|(imports, files)| Project {
            config: vec![("ty.toml".to_string(), imports.settings(&lines)), (start.clone(), String::new())],
            files,
        });
        projects.collect()
    }

    fn setup(program: &Path, place: &Workplace) -> Result<Setup> {
        Ok(Setup {
            program: program.to_path_buf(),
            arguments: vec!["server".into()],
            libraries: vec![Root {
                folder: place.temporary.join(STUBS),
                shown: "/typeshed".to_string(),
                grows: true,
            }],
            ..Setup::default()
        })
    }
}
