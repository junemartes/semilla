//! The packages with the types of other packages.
//!
//! A package that is written in JavaScript can have no types. The collection `@types` has a package
//! with the types of most of them: `@types/express` for `express`. A project in JavaScript does not
//! name these packages, so Semilla gets them. They are in the folder above the trees, and the
//! compiler looks there last.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;

use super::super::described::Checkout;
use super::manifest::Manifest;

/// The first folder of the packages with types.
const TYPES: &str = "@types/";

/// An import of a module that is a part of Node.js.
static ENGINE: LazyLock<Regex> = LazyLock::new(|| {
    let names = "node:[a-z_/]+|assert|buffer|child_process|crypto|events|fs|http|https|net|os|path|process|stream|url|util|zlib";
    Regex::new(&format!(r#"(?:from|import|require\()\s*["'](?:{names})["']"#)).expect("a correct pattern")
});

/// The version of each package with types, by its name.
pub(super) struct Declarations(BTreeMap<String, String>);

impl Declarations {
    /// The packages with types that some trees need, after the installation of their own packages.
    /// The version in a later tree replaces the version in an earlier tree.
    pub(super) fn of(trees: &[(&Path, &Checkout)]) -> Declarations {
        Declarations(trees.iter().flat_map(|(folder, tree)| Declarations::of_tree(folder, tree)).collect())
    }

    fn of_tree(folder: &Path, tree: &Checkout) -> BTreeMap<String, String> {
        let manifests = Manifest::all(tree).filter_map(|(own, text)| Some((own, Manifest::parse(text)?)));
        let packages = manifests.flat_map(|(own, manifest)| {
            let names: Vec<String> = manifest.names().map(str::to_string).collect();
            names.into_iter().filter_map(move |name| Declarations::missing(folder, own, &name))
        });
        let needs_engine = tree.files.iter().any(|(_, text)| ENGINE.is_match(text));
        let has_engine = Manifest::all(tree).any(|(own, _)| Manifest::installed(folder, own, "@types/node").is_some());
        let engine = (needs_engine && !has_engine).then(|| (format!("{TYPES}node"), "*".to_string()));
        packages.chain(engine).collect()
    }

    /// The package with the types of the package `name`, if the project has none.
    fn missing(folder: &Path, own: &str, name: &str) -> Option<(String, String)> {
        let (place, manifest) = Manifest::installed(folder, own, name)?;
        let types = format!("{TYPES}{}", name.trim_start_matches('@').replace('/', "__"));
        let has_types = name.starts_with(TYPES) || manifest.has_types(&place) || Manifest::installed(folder, own, &types).is_some();
        (!has_types).then_some(())?;
        // The two packages have the same first number. Before the version 1, the second one counts.
        let mut numbers = manifest.text("version")?.split('.');
        let version = match (numbers.next()?, numbers.next()?) {
            ("0", second) => format!("0.{second}"),
            (first, _) => first.to_string(),
        };
        Some((types, version))
    }

    /// The manifest that names the packages, or `None` with no package.
    pub(super) fn manifest(self) -> Option<Manifest> {
        let packages = self.0.into_iter().map(|(name, version)| (name, Value::String(version)));
        (packages.len() > 0).then(|| Manifest::of_optional(packages.collect()))
    }
}
