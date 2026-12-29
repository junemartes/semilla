//! The files that name the packages of a project.

use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;
use toml_edit::ImDocument;

/// The module of a `go.mod`. The name can be in quotes.
static MODULE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?m)^module[ \t]+"?([^\s"]+)"#).expect("a correct pattern"));

/// A kind of file that names the package in its folder.
#[derive(Clone, Copy)]
pub(super) struct Manifest {
    pub(super) file: &'static str,
    /// The name in the text of such a file. The manifest of a workspace can have none.
    pub(super) name: fn(&str) -> Option<String>,
}

impl Manifest {
    pub(super) const CARGO: Manifest = Manifest {
        file: "Cargo.toml",
        name: |text| Manifest::toml(text, &["package", "name"]),
    };

    const NPM: Manifest = Manifest {
        file: "package.json",
        name: |text| Some(serde_json::from_str::<Value>(text).ok()?.get("name")?.as_str()?.to_string()),
    };

    const PYTHON: Manifest = Manifest {
        file: "pyproject.toml",
        name: |text| Manifest::toml(text, &["project", "name"]).or_else(|| Manifest::toml(text, &["tool", "poetry", "name"])),
    };

    const GO: Manifest = Manifest {
        file: "go.mod",
        name: |text| Some(MODULE.captures(text)?[1].to_string()),
    };

    /// The kinds for all languages. In a folder with two manifests, the first kind names the package.
    pub(super) const ALL: [Manifest; 4] = [Manifest::CARGO, Manifest::NPM, Manifest::PYTHON, Manifest::GO];

    /// The text at a place in a TOML file.
    fn toml(text: &str, keys: &[&str]) -> Option<String> {
        let document = ImDocument::parse(text).ok()?;
        let value = keys.iter().try_fold(document.as_item(), |item, key| item.get(key))?;
        Some(value.as_str()?.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::Manifest;

    #[test]
    fn each_manifest_has_the_name_of_its_package() {
        let name = |manifest: Manifest, text: &str| (manifest.name)(text).unwrap_or_default();
        assert_eq!(name(Manifest::CARGO, "[package]\nname = \"tool\""), "tool");
        assert_eq!(name(Manifest::CARGO, "[workspace]\nmembers = []"), "");
        assert_eq!(name(Manifest::NPM, r#"{ "name": "@shop/ui", "private": true }"#), "@shop/ui");
        assert_eq!(name(Manifest::NPM, r#"{ "type": "module" }"#), "");
        assert_eq!(name(Manifest::NPM, "{ name }"), "");
        assert_eq!(name(Manifest::PYTHON, "[project]\nname = \"shop\""), "shop");
        assert_eq!(name(Manifest::PYTHON, "[tool.poetry]\nname = \"shop\""), "shop");
        assert_eq!(name(Manifest::PYTHON, "[tool.ruff]\nline-length = 100"), "");
        let go = "// Package shop sells.\nmodule example.com/shop/v2 // the second version\n\ngo 1.27\n";
        assert_eq!(name(Manifest::GO, go), "example.com/shop/v2");
        assert_eq!(name(Manifest::GO, "module \"shop\"\n"), "shop");
    }
}
