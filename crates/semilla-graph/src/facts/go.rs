//! The language server `gopls`, for Go.

mod modules;
#[cfg(test)]
mod tests;

use std::path::Path;
use std::sync::LazyLock;

use anyhow::Result;
use regex::Regex;
use semilla_normal::sandbox::OwnGroup;
use semilla_tools::go::Toolchain;
use semilla_tools::setup::Setup;
use serde_json::{Value, json};

use self::modules::Modules;
use super::described::{Checkout, Described, Project};
use super::hover::Hover;
use super::program::Workplace;
use super::text::Columns;
use super::tool::Tool;

#[derive(Clone, Copy, Debug)]
pub struct Go;

/// The size of a type or of a field in the memory, after its line.
static SIZE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?m) // size=\d.*$").expect("a correct pattern"));

impl Tool for Go {
    const NAME: &'static str = "gopls";
    const COLUMNS: Columns = Columns::Units;
    const LIBRARY: Option<&'static str> = Some("go");

    /// The texts have no address of a web page, and the server looks for no problem in the code.
    fn configuration() -> Value {
        json!({ "gopls": { "linksInHover": false, "diagnosticsTrigger": "Save" } })
    }

    fn signature(hover: &Hover, _: &str) -> String {
        let code = hover.parts().map_or("", |(code, _)| code);
        SIZE.replace_all(code, "").into_owned()
    }

    /// The library has a text for each type, also for `int`.
    fn names_a_type(text: &str) -> bool {
        text.starts_with("var ")
    }

    /// The package `unsafe` is a part of the compiler and has no file.
    fn knows_import(text: &str) -> bool {
        text.starts_with("package ")
    }

    /// The text about a type ends with a block of code that has its methods.
    fn documentation(hover: &Hover) -> Option<&str> {
        let (_, text) = hover.parts()?;
        let text = text
            .split("```go\n")
            .next()?
            .trim_matches(|letter: char| letter == '-' || letter.is_whitespace());
        (!text.is_empty()).then_some(text)
    }
}

impl Described for Go {
    type Installer = Modules;

    const SETTING: &'static str = "SEMILLA_GOPLS";
    const INSTALL: &'static str = "Run `go install golang.org/x/tools/gopls@latest`";
    const LANGUAGES: &'static [(&'static str, &'static str)] = &[("go", "go")];
    const UNKNOWN_IMPORT: &'static str = "gopls does not know each import: it does not have the package, or a build tag leaves out the file. A type from such a package shows as `invalid type`.";

    fn version(program: &Path) -> Result<String> {
        Setup::version(program, "version")
    }

    fn is_manifest(_: &str) -> bool {
        false
    }

    /// The server finds the modules itself, from the files that are open.
    fn projects(_: &Path, tree: &Checkout) -> Vec<Project> {
        let project = Project {
            config: tree.manifests.clone().into_iter().collect(),
            files: tree.files.keys().cloned().collect(),
        };
        vec![project]
    }

    fn setup(program: &Path, place: &Workplace) -> Result<Setup> {
        Ok(Setup {
            program: program.to_path_buf(),
            arguments: vec!["serve".into()],
            // The server asks for a group for each `go` that it starts.
            own_group: OwnGroup::Ignored,
            ..Modules::setup(&Toolchain::find()?, place)
        })
    }
}
