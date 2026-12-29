//! The language server `clangd`, for C and C++.

mod commands;
mod database;
mod headers;
#[cfg(test)]
mod tests;

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use anyhow::Result;
use regex::Regex;
use semilla_tools::setup::Setup;

use self::commands::Commands;
use self::database::Database;
use self::headers::Headers;
use super::build::{Build, Origin};
use super::described::{Checkout, Described, Project};
use super::hover::Hover;
use super::packages::NoInstaller;
use super::program::Workplace;
use super::tool::{Opens, Tool};

#[derive(Clone, Copy, Debug)]
pub struct Clang;

/// The type of a variable in a line such as ``Type: `size_t (aka unsigned long)` ``.
static TYPE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?m)^Type: `([^`]*)`").expect("a correct pattern"));

/// The facts about a name that come before its documentation.
static FACTS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?:(?:→ |Parameters:|Template Parameters:|- `|Type: `|Value = `|Offset: |Size: |Passed )[^\n]*\n*)*").expect("a correct pattern")
});

/// What the code of a name has around it: the access in a class, and an empty body.
static AROUND: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(?:public|protected|private): | \{\}$").expect("a correct pattern"));

/// The number of a version: `clangd version 23.1.0`.
static VERSION: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"version (\d+)").expect("a correct pattern"));

/// The identity of a variable of a function, or of a `using` line.
static LOCAL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^c:[^@]+@\d+(?:@|$)|@UD@").expect("a correct pattern"));

impl Clang {
    /// The marks of a class, a union, an enum, an alias, and a template in an identity.
    const TYPES: [&'static str; 7] = ["S", "U", "E", "C", "T", "ST", "SP"];
}

/// A text of the server: the kind and the name, what the compiler knows, and the code.
struct Shown<'h> {
    head: &'h str,
    facts: &'h str,
    code: &'h str,
}

impl<'h> From<&'h Hover> for Shown<'h> {
    fn from(hover: &'h Hover) -> Shown<'h> {
        let (text, code) = hover.text().rsplit_once("\n---\n```cpp\n").unwrap_or((hover.text(), ""));
        let (head, facts) = text.split_once("\n---\n").unwrap_or((text, ""));
        Shown {
            head,
            facts: facts.trim(),
            code: code.trim_end().trim_end_matches("```").trim_end(),
        }
    }
}

impl Shown<'_> {
    /// The type of a variable, in the shorter one of its two forms.
    fn variable_type(&self) -> Option<&str> {
        let is_variable = self.head.starts_with("### variable") || self.head.starts_with("### param");
        let kind = TYPE.captures(self.facts).filter(|_| is_variable)?.get(1)?.as_str();
        let forms = kind.strip_suffix(')').and_then(|kind| kind.split_once(" (aka "));
        let (written, full) = forms.unwrap_or((kind, kind));
        [written, full].into_iter().min_by_key(|kind| kind.len())
    }

    /// The declaration with no comment about its place, or the first line of a macro.
    fn declaration(&self) -> String {
        let lines = self.code.lines().skip_while(|line| line.starts_with("// In "));
        let is_macro = self.code.starts_with("#define");
        let lines: Vec<&str> = lines.take(if is_macro { 1 } else { usize::MAX }).collect();
        AROUND.replace_all(lines.join("\n").trim_end_matches('\\').trim(), "").into_owned()
    }
}

impl Tool for Clang {
    const NAME: &'static str = "clangd";
    /// The server keeps the syntax of three files when no question about them runs.
    const OPENS: Opens = Opens::Few(3);
    const LIBRARY: Option<&'static str> = Some("cpp");
    const SYMBOLS: Option<&'static str> = Some("textDocument/symbolInfo");

    /// An identity with the name of a file has no folder. A source file can be a program of its own:
    /// two of them can each have a function `main`.
    fn is_shared(id: &str, path: &str) -> bool {
        id.starts_with("c:@") && Commands::is_header(path)
    }

    /// The identity has the steps to the item with a mark before each name:
    /// `c:@N@shop@S@Box@F@size#`. A variable of a function has an offset after the file, and `UD` marks
    /// a `using` line. The name of a class template can have its parameters.
    fn symbol_text(id: &str, name: &str) -> Option<String> {
        if LOCAL.is_match(id) {
            return None;
        }
        let name = name
            .split_once('<')
            .map_or(name, |(start, _)| if start == "operator" { name } else { start });
        let is_function = id.contains(&format!("@F@{name}#")) || id.contains("@FT@") && id.contains(&format!("{name}#"));
        let mark = id.strip_suffix(name).and_then(|start| start.rsplit('@').nth(1)).unwrap_or_default();
        let mark = mark.split('>').next().unwrap_or_default();
        let end = if is_function {
            "()."
        } else if mark == "N" {
            "/"
        } else if Clang::TYPES.contains(&mark) {
            "#"
        } else {
            "."
        };
        Some(format!("{name}{end}"))
    }

    fn signature(hover: &Hover, name: &str) -> String {
        let shown = Shown::from(hover);
        let variable = shown.variable_type().map(|kind| format!("{kind} {name}"));
        variable.unwrap_or_else(|| shown.declaration())
    }

    /// A type can have a name in small letters. The server gives no definition for `int`.
    fn names_a_type(_: &str) -> bool {
        true
    }

    fn documentation(hover: &Hover) -> Option<&str> {
        let facts = Shown::from(hover).facts;
        let known = FACTS.find(facts).map_or(0, |known| known.end());
        Some(&facts[known..]).filter(|text| !text.is_empty())
    }
}

impl Described for Clang {
    type Installer = NoInstaller;

    const SETTING: &'static str = "SEMILLA_CLANGD";
    const INSTALL: &'static str = "Install version 16 or later of `clangd`";
    const LANGUAGES: &'static [(&'static str, &'static str)] = Commands::LANGUAGES;
    const UNKNOWN_IMPORT: &'static str = "clangd does not find each file that the project includes: a library is missing on this computer, the build writes the file, or a condition of the preprocessor leaves out the line. A name from such a file has no type. A `compile_commands.json` in your build folder tells clangd the folders and the macros.";
    const WORDS: usize = 100_000;

    /// The headers of the computer are a part of the facts.
    fn version(program: &Path) -> Result<String> {
        Ok(format!("{} {}", Setup::version(program, "--version")?, Headers::digest()?))
    }

    fn is_manifest(_: &str) -> bool {
        false
    }

    fn build(origin: Origin<'_>) -> Result<Build> {
        let database = Database::read(origin)?;
        database.map_or_else(|| Ok(Build::default()), |database| database.build())
    }

    fn projects(folder: &Path, tree: &Checkout) -> Vec<Project> {
        vec![Project {
            config: vec![(Commands::FILE.to_string(), Commands::of(&tree.files, &tree.build).description(folder))],
            files: tree.files.keys().cloned().collect(),
        }]
    }

    /// The path can be a link into the folder with the headers of the compiler.
    fn program(path: PathBuf) -> PathBuf {
        std::fs::canonicalize(&path).unwrap_or(path)
    }

    /// An older version does not give the places of a symbol.
    fn has_server(version: &str) -> bool {
        let number = VERSION.captures(version).and_then(|number| number[1].parse::<u32>().ok());
        number.is_some_and(|number| number >= 16)
    }

    /// The server reads the description in the folder of the tree, also for a library file. It gets
    /// no settings of the project and of the user.
    fn setup(program: &Path, _: &Workplace) -> Result<Setup> {
        let arguments = [
            "--compile-commands-dir=.",
            "--enable-config=false",
            "--background-index=false",
            "--clang-tidy=false",
            "--limit-results=0",
            "--pch-storage=memory",
            "--log=error",
        ];
        Ok(Setup {
            program: program.to_path_buf(),
            arguments: arguments.map(OsString::from).into(),
            libraries: Headers::of(program).roots(),
            ..Setup::default()
        })
    }
}
