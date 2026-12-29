//! The language server of the TypeScript compiler, for TypeScript and JavaScript.
//!
//! A folder with path aliases of its own is one project of the compiler, because two folders can
//! give one alias different targets. Each project has a reference to each other project, so a name
//! leads to its definition in all of them.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use anyhow::Result;
use regex::Regex;
use serde_json::{Map, Value, json};

use super::described::{Checkout, Described, Project};
use super::hover::Hover;
use super::npm::Npm;
use super::program::Workplace;
use super::setup::Setup;
use super::sources::Root;
use super::tool::Tool;
use crate::paths::TreePath;

/// TypeScript and JavaScript.
#[derive(Clone, Copy, Debug)]
pub struct TypeScript;

/// The targets of each path alias. A target is a path of the tree.
type Aliases = BTreeMap<String, Vec<String>>;

const MANIFEST: &str = "package.json";

/// A string, a comment, or a comma before a closing bracket.
static EXTRA: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?s)("(?:\\.|[^"\\])*")|//[^\n]*|/\*.*?\*/|,(\s*[}\]])"#).expect("a correct pattern"));

/// The end of the name of a source or of a declaration file.
static SOURCE_END: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?:\.d)?\.[cm]?[jt]sx?$").expect("a correct pattern"));

/// A declaration of a whole module, with the name of the module.
static MODULE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?m)^declare\s+module\s+["']([^"']+)"#).expect("a correct pattern"));

/// A line that makes a file a module.
static MODULE_LINE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?m)^(?:import|export)\b").expect("a correct pattern"));

/// The word in brackets before the text of some names: `(alias)`, `(method)`, `(parameter)`.
static LABEL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?m)^\([a-z ]+\) ").expect("a correct pattern"));

impl Tool for TypeScript {
    const NAME: &'static str = "tsc";

    /// The type acquisition runs a package manager for the dependencies of the project.
    fn configuration() -> Value {
        json!({ "js/ts": { "tsserver": { "automaticTypeAcquisition": { "enabled": false } } } })
    }

    fn signature(hover: &Hover, _: &str) -> String {
        hover.parts().map_or_default(|(code, _)| LABEL.replace(code, "").into_owned())
    }

    fn documentation(hover: &Hover) -> Option<&str> {
        hover.parts().map(|(_, text)| text).filter(|text| !text.is_empty())
    }
}

impl Described for TypeScript {
    type Installer = Npm;

    const SETTING: &'static str = "SEMILLA_TSC";
    const INSTALL: &'static str = "Install version 7 or later of the package `typescript`";
    const LANGUAGES: &'static [(&'static str, &'static str)] = &[
        ("ts", "typescript"),
        ("mts", "typescript"),
        ("cts", "typescript"),
        ("tsx", "typescriptreact"),
        ("js", "javascript"),
        ("mjs", "javascript"),
        ("cjs", "javascript"),
        ("jsx", "javascriptreact"),
    ];

    const UNKNOWN_IMPORT: &'static str = "tsc does not have each package that the project imports. A type from such a package shows as `any`.";

    fn version(program: &Path) -> Result<String> {
        Setup::version(program, "--version")
    }

    fn is_manifest(name: &str) -> bool {
        let is_config = name.starts_with("tsconfig") || name.starts_with("jsconfig");
        name == MANIFEST || (is_config && Path::new(name).extension().is_some_and(|end| end == "json"))
    }

    fn projects(_: &Path, tree: &Checkout) -> Vec<Project> {
        Workspace::of(tree).project(tree).into_iter().collect()
    }

    /// The package has a script that starts the program of the platform. The sandbox lets no
    /// program start the script engine, so the path leads to the program itself.
    fn program(path: PathBuf) -> PathBuf {
        let native = || {
            let script = std::fs::canonicalize(&path).ok()?;
            let packages = script
                .ancestors()
                .find(|folder| folder.file_name().is_some_and(|name| name == "node_modules"))?;
            let system = match std::env::consts::OS {
                "macos" => "darwin",
                "windows" => "win32",
                other => other,
            };
            let machine = if std::env::consts::ARCH == "aarch64" { "arm64" } else { "x64" };
            let program = packages.join(format!("@typescript/typescript-{system}-{machine}/lib/tsc"));
            std::fs::canonicalize(program).ok()
        };
        native().unwrap_or(path)
    }

    /// The text is `Version 7.1.2`.
    fn has_server(version: &str) -> bool {
        let number = version.rsplit(' ').next().and_then(|number| number.split('.').next());
        number.and_then(|number| number.parse::<u32>().ok()).is_some_and(|number| number >= 7)
    }

    fn setup(program: &Path, _: &Workplace) -> Result<Setup> {
        let folder = program.parent().map(Path::to_path_buf);
        let root = folder.map(|folder| Root {
            folder,
            shown: "/typescript/lib",
            grows: false,
        });
        Ok(Setup {
            program: program.to_path_buf(),
            arguments: ["--lsp", "--stdio"].map(OsString::from).into(),
            libraries: root.into_iter().collect(),
            ..Setup::default()
        })
    }
}

/// What the manifests of a tree say.
struct Workspace {
    /// The names of the packages whose types each file knows with no import.
    types: BTreeSet<String>,
    /// The aliases for the packages of the tree itself.
    packages: Aliases,
    /// The aliases of each folder whose configuration has some, and of the top.
    aliases: BTreeMap<String, Aliases>,
}

impl Workspace {
    fn of(tree: &Checkout) -> Workspace {
        // A folder nearer to the top comes first. The first configuration that has an alias wins.
        let mut manifests: Vec<(&str, &str)> = tree.manifests.iter().map(|(path, text)| (path.as_str(), text.as_str())).collect();
        manifests.sort_by_key(|(path, _)| (path.names().len(), path.len(), *path));
        let read = manifests
            .into_iter()
            .filter(|(path, _)| TypeScript::is_manifest(path.file_name()))
            .filter_map(|(path, text)| Some((path.folder(), path, Manifest::read(text)?)));
        let (packages, configs): (Vec<_>, Vec<_>) = read.partition(|(_, path, _)| path.names().last() == Some(&MANIFEST));

        let named = packages
            .iter()
            .filter_map(|(folder, _, data)| Some((data.0.get("name")?.as_str()?, *folder, data)));
        let named: Vec<(&str, &str, &Manifest)> = named.collect();
        let is_only = |name: &str| named.iter().filter(|(other, _, _)| *other == name).count() == 1;
        let own = named.iter().filter(|(name, _, _)| is_only(name));
        let top = std::iter::once((String::new(), Aliases::new()));
        Workspace {
            types: configs.iter().flat_map(|(_, _, data)| data.types()).collect(),
            packages: own.flat_map(|(name, folder, data)| data.entries(name, folder)).collect(),
            aliases: configs
                .iter()
                .fold(top.collect(), |mut all: BTreeMap<String, Aliases>, (folder, _, data)| {
                    let found = data.paths(folder);
                    if !found.is_empty() {
                        let known = all.entry((*folder).to_string()).or_default();
                        *known = found.into_iter().chain(std::mem::take(known)).collect();
                    }
                    all
                }),
        }
    }

    /// The folder with aliases that has a file.
    fn home(&self, path: &str) -> &str {
        let known = path.folders().find_map(|folder| self.aliases.get_key_value(folder));
        known.map_or("", |(folder, _)| folder.as_str())
    }

    /// The description of the tree, or `None` for a tree with no source.
    fn project(&self, tree: &Checkout) -> Option<Project> {
        let files: Vec<&str> = tree.files.keys().map(String::as_str).collect();
        let configs = self.aliases.keys().map(|folder| {
            let own = tree.files.iter().filter(|(path, _)| self.home(path) == folder);
            (Workspace::config_path(folder), self.config(folder, own).to_string())
        });
        let packages = tree.manifests.iter().filter(|(path, _)| path.file_name() == MANIFEST);
        let packages = packages.map(|(path, text)| (path.clone(), text.clone()));
        (!files.is_empty()).then(|| Project {
            config: packages.chain(configs).collect(),
            files: files.iter().map(|path| (*path).to_string()).collect(),
        })
    }

    fn config_path(folder: &str) -> String {
        if folder.is_empty() {
            "tsconfig.json".to_string()
        } else {
            format!("{folder}/tsconfig.json")
        }
    }

    /// The configuration of one folder. The compiler prefers an exact path to a pattern, but an
    /// alias of the project knows more than the name of a package.
    fn config<'t>(&self, folder: &str, files: impl Iterator<Item = (&'t String, &'t String)>) -> Value {
        let is_above = |above: &str| above.is_empty() || folder == above || folder.starts_with(&format!("{above}/"));
        // The folders are in order, so a folder comes after each folder that has it.
        let above = self.aliases.iter().filter(|(other, _)| is_above(other));
        let aliases: Aliases = above.flat_map(|(_, aliases)| aliases.clone()).collect();
        let packages = self.packages.iter().filter(|(name, _)| !aliases.covers(name));
        let all: Aliases = packages
            .map(|(name, targets)| (name.clone(), targets.clone()))
            .chain(aliases.clone())
            .collect();
        let local = |targets: &Vec<String>| targets.iter().map(|target| target.seen_from(folder)).collect::<Vec<_>>();
        let paths: Map<String, Value> = all.iter().map(|(alias, targets)| (alias.clone(), json!(local(targets)))).collect();
        let files = files.filter(|(path, text)| !all.has_source_for(path, text));
        let types: Vec<&str> = std::iter::once("*").chain(self.types.iter().map(String::as_str)).collect();
        let others = self.aliases.keys().filter(|other| *other != folder);
        json!({
            "compilerOptions": {
                "allowJs": true,
                "composite": true,
                "noEmit": true,
                "skipLibCheck": true,
                "jsx": "preserve",
                "target": "esnext",
                "module": "esnext",
                "moduleResolution": "bundler",
                "resolveJsonModule": true,
                "types": types,
                "paths": paths,
            },
            "typeAcquisition": { "enable": false },
            "files": files.map(|(path, _)| path.seen_from(folder)).collect::<Vec<_>>(),
            "references": others.map(|other| json!({ "path": other.seen_from(folder) })).collect::<Vec<_>>(),
        })
    }
}

/// The questions about a set of aliases.
trait Covers {
    /// True when an alias can stand for a module name. The alias `*` stands for each name.
    fn covers(&self, name: &str) -> bool;
    /// True for a script that declares a module whose sources the aliases give. The declaration
    /// would take the place of the sources.
    fn has_source_for(&self, path: &str, text: &str) -> bool;
}

impl Covers for Aliases {
    fn covers(&self, name: &str) -> bool {
        self.keys().filter(|alias| *alias != "*").any(|alias| match alias.split_once('*') {
            Some((first, last)) => name.starts_with(first) && name.ends_with(last),
            None => name == alias,
        })
    }

    fn has_source_for(&self, path: &str, text: &str) -> bool {
        path.ends_with(".d.ts") && !MODULE_LINE.is_match(text) && MODULE.captures_iter(text).any(|found| self.covers(&found[1]))
    }
}

/// One manifest: a table.
struct Manifest(Map<String, Value>);

impl Manifest {
    /// Reads JSON with comments and with a comma at the end of a list. Test data of a project can
    /// have a manifest with an error: it gives `None`.
    fn read(text: &str) -> Option<Manifest> {
        let plain = EXTRA.replace_all(text, |found: &regex::Captures<'_>| {
            let kept = found.get(1).or_else(|| found.get(2));
            kept.map_or_default(|kept| kept.as_str().to_string())
        });
        serde_json::from_str(&plain).ok().map(Manifest)
    }

    /// The packages of a configuration whose types each file knows with no import. The types of a
    /// file of the tree are there for each file anyway.
    fn types(&self) -> Vec<String> {
        let types = self.0.get("compilerOptions").and_then(|options| options.get("types")?.as_array());
        let names = types.into_iter().flatten().filter_map(Value::as_str);
        names.filter(|name| !name.starts_with(['.', '/'])).map(str::to_string).collect()
    }

    /// The path aliases of a configuration in `folder`.
    fn paths(&self, folder: &str) -> Aliases {
        let options = self.0.get("compilerOptions");
        let base = options.and_then(|options| options.get("baseUrl")?.as_str());
        let Some(start) = folder.join(base.unwrap_or(".")) else {
            return Aliases::new();
        };
        let targets = |targets: &Value| -> Option<Vec<String>> {
            let targets = targets.as_array()?.iter().filter_map(Value::as_str);
            Some(targets.filter_map(|target| start.join(target)).collect())
        };
        let paths = options.and_then(|options| options.get("paths")?.as_object());
        let paths = paths
            .into_iter()
            .flatten()
            .filter_map(|(alias, value)| Some((alias.clone(), targets(value)?)));
        let all = base.and_then(|_| Some(("*".to_string(), vec![start.join("*")?])));
        all.into_iter().chain(paths).collect()
    }

    /// The sources of each import path of the package `name` in `folder`.
    ///
    /// The output of a build is not in the tree, so the file with the same path in `src` comes
    /// first. A file that the package names can be a small script that loads the output.
    fn entries(&self, name: &str, folder: &str) -> Aliases {
        let exports = self.0.get("exports");
        let by_path = exports
            .and_then(Value::as_object)
            .filter(|table| table.keys().all(|key| key.starts_with('.')));
        let main = || {
            let fields = ["source", "types", "module", "main"].map(|field| self.0.get(field));
            let all: Vec<&Value> = exports.into_iter().chain(fields.into_iter().flatten()).collect();
            vec![(".", all)]
        };
        let entries = by_path.map_or_else(main, |table| table.iter().map(|(key, value)| (key.as_str(), vec![value])).collect());
        let paths = |files: Vec<String>| files.iter().filter_map(|file| folder.join(file)).collect::<Vec<_>>();
        let named = entries.into_iter().map(|(key, values)| {
            let leaves: Vec<&str> = values.into_iter().flat_map(Manifest::leaves).collect();
            let sources = leaves.iter().map(|leaf| Manifest::source(leaf));
            let all = sources.chain(leaves.iter().map(|leaf| (*leaf).to_string()));
            let mut seen = BTreeSet::new();
            (
                format!("{name}{}", &key[1..]),
                paths(all.filter(|path| seen.insert(path.clone())).collect()),
            )
        });
        let mut found: Aliases = std::iter::once((format!("{name}/*"), paths(vec!["src/*".into(), "*".into()])))
            .chain(named)
            .collect();
        let main = found.remove(name).unwrap_or_default();
        let first = paths(vec!["src/index".into()]).into_iter();
        found.insert(name.to_string(), first.chain(main).chain(paths(vec!["index".into()])).collect());
        found
    }

    /// The source of a file that a build writes: `src/a` for `./dist/a.d.ts`.
    fn source(leaf: &str) -> String {
        let names: Vec<&str> = leaf.names().into_iter().filter(|name| *name != ".").collect();
        let inside = if names.len() > 1 { &names[1..] } else { &names[..] };
        let path = std::iter::once("src").chain(inside.iter().copied()).collect::<Vec<_>>().join("/");
        SOURCE_END.replace(&path, "").into_owned()
    }

    /// The texts in a value, at each depth.
    fn leaves(value: &Value) -> Vec<&str> {
        match value {
            Value::String(text) => vec![text],
            Value::Array(all) => all.iter().flat_map(Manifest::leaves).collect(),
            Value::Object(table) => table.values().flat_map(Manifest::leaves).collect(),
            _ => Vec::new(),
        }
    }
}
