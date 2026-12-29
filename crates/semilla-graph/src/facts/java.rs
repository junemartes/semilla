//! The language server `jdtls`, for Java.

mod home;
mod project;
#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use anyhow::Result;
use regex::Regex;
use semilla_tools::setup::{Root, Setup};
use serde_json::{Value, json};

use self::home::{Jdk, Jdtls};
use self::project::Roots;
use super::described::{Checkout, Described, Project};
use super::hover::Hover;
use super::packages::NoInstaller;
use super::program::Workplace;
use super::sources::Uri;
use super::text::Columns;
use super::tool::{Opens, Tool};

#[derive(Clone, Copy, Debug)]
pub struct Java;

/// The function of a variable, after its text: `int sum - Shelf.total()`. For a parameter of a lambda,
/// this has more than one pair of brackets.
static FUNCTION: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#" - [^"()]*\([^"]*\)$"#).expect("a correct pattern"));

/// The address of a file in a library: its module or its archive, its package, and its name.
static ADDRESS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^jdt://contents/(\w[\w.-]*)/((?:\w+\.)*\w+)/([\w$-]+)\.(?:class|java)\?").expect("a correct pattern"));

/// The first folder of each library file in the facts.
const LIBRARY: &str = "/java";

impl Tool for Java {
    const NAME: &'static str = "jdtls";
    const COLUMNS: Columns = Columns::Units;
    const OPENS: Opens = Opens::None;
    const READY: Option<[&'static str; 2]> = Some(["language/status", "ServiceReady"]);
    const CONTENTS: Option<&'static str> = Some("java/classFileContents");
    const GUESSES: bool = true;

    fn library_path(address: &str) -> Option<String> {
        let parts = ADDRESS.captures(address)?;
        Some(format!("{LIBRARY}/{}/{}/{}.java", &parts[1], parts[2].replace('.', "/"), &parts[3]))
    }

    fn signature(hover: &Hover, _: &str) -> String {
        let code = hover.parts().map_or("", |(code, _)| code);
        FUNCTION.replace(code, "").into_owned()
    }

    /// The type is before the name, and a constant has its value after the name.
    fn names_a_type(text: &str) -> bool {
        let variable = text.split(" = ").next().unwrap_or_default();
        variable.rsplit_once(' ').is_some_and(|(kind, _)| Java::has_type_name(kind))
    }

    /// The server says the name of each package that it knows.
    fn knows_import(text: &str) -> bool {
        !text.starts_with("import ")
    }

    /// The last part names the project or the library of the definition.
    fn documentation(hover: &Hover) -> Option<&str> {
        hover.notes().next().filter(|text| !text.is_empty() && !text.starts_with("Source: "))
    }
}

impl Described for Java {
    type Installer = NoInstaller;

    const SETTING: &'static str = "SEMILLA_JDTLS";
    const INSTALL: &'static str = "Install the Eclipse JDT language server";
    const LANGUAGES: &'static [(&'static str, &'static str)] = &[("java", "java")];
    const UNKNOWN_IMPORT: &'static str =
        "Semilla gets no packages for Java, so jdtls knows only the project and the library of the JDK. A name from an other package has no type.";
    const WORDS: usize = 100_000;

    /// The library of the JDK is a part of the facts.
    fn version(program: &Path) -> Result<String> {
        Ok(format!("{} {}", Jdtls::of(program)?.version, Jdk::find()?.version))
    }

    /// The server gets the sources from the description that Semilla writes. It must not run a build
    /// tool, and it must not compile the project. It reads the folders of the project only here.
    fn options(folder: &Uri) -> Value {
        let off = json!({ "enabled": false });
        json!({
            "workspaceFolders": [folder],
            "settings": { "java": { "import": { "gradle": off, "maven": off }, "autobuild": off } },
            "extendedClientCapabilities": { "classFileContentsSupport": true },
        })
    }

    fn is_manifest(_: &str) -> bool {
        false
    }

    fn projects(_: &Path, tree: &Checkout) -> Vec<Project> {
        vec![Project {
            config: Roots::of(&tree.files).description(),
            files: tree.files.keys().cloned().collect(),
        }]
    }

    fn program(path: PathBuf) -> PathBuf {
        Jdtls::home(&path).unwrap_or(path)
    }

    fn setup(program: &Path, place: &Workplace) -> Result<Setup> {
        let server = Jdtls::of(program)?;
        Ok(Setup {
            libraries: vec![Root {
                folder: place.library.clone(),
                shown: LIBRARY.to_string(),
                grows: false,
            }],
            ..server.setup(Jdk::find()?, &place.temporary)
        })
    }
}
