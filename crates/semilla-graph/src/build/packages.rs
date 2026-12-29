//! The packages of the project, and the short name of a library file.

mod manifest;

use std::collections::BTreeMap;

use semilla_tools::paths::TreePath;
use semilla_transform::Files;

use self::manifest::Manifest;

/// The name of each package of some trees, by its folder. The folder of the root is empty.
struct Names<'a>(BTreeMap<&'a str, String>);

/// The packages of the two trees.
pub(super) struct Packages<'a> {
    /// The packages of all languages.
    all: Names<'a>,
    /// The packages of Rust. Only such a package has the modules of a crate.
    crates: Names<'a>,
}

/// The part of the map that has a file: its package, or its first folder when no package has it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct Region<'p> {
    /// Two packages can have the same name, but not the same folder.
    pub(super) folder: &'p str,
    pub(super) name: &'p str,
}

/// The place of a source file in the modules of its crate.
pub(super) struct Module<'a> {
    /// The folder of the package.
    pub(super) package: &'a str,
    pub(super) path: Vec<&'a str>,
}

/// The rules for the path of a file.
pub(super) trait SourcePath {
    /// A file of a library has an absolute path.
    fn in_library(&self) -> bool;
    /// The text after the last dot of the name: `rs` for a Rust file.
    fn extension(&self) -> &str;
    /// The path with no folder of the computer: `core/src/option.rs`, or
    /// `serde_json-1.0.154/src/lib.rs`.
    fn shown(&self) -> &str;
}

impl SourcePath for str {
    fn in_library(&self) -> bool {
        self.starts_with('/')
    }

    fn extension(&self) -> &str {
        self.file_name().rsplit_once('.').map_or("", |(_, extension)| extension)
    }

    fn shown(&self) -> &str {
        if !self.in_library() {
            return self;
        }
        // The libraries of a language server. The first folder after `typeshed` is a version.
        if let Some(path) = self.strip_prefix("/typeshed/") {
            return path.split_once('/').map_or(path, |(_, path)| path);
        }
        // A header that is in no folder of its own belongs to the system or to the compiler.
        let is_header = ["/include/", "/local/", "/clang/"].iter().any(|start| self.starts_with(start));
        if is_header && self.names().len() == 2 {
            return &self[1..];
        }
        if let Some(path) = ["/typescript/", "/packages/", "/go/", "/java/", "/include/", "/local/", "/clang/"]
            .iter()
            .find_map(|start| self.strip_prefix(start))
        {
            return path;
        }
        // The source of the standard library, of a registry, and of a git dependency.
        let homes = ["/rust/library/", "/registry/src/", "/git/checkouts/"];
        let home = homes.iter().filter_map(|home| Some((self.find(home)?, *home))).min();
        if let Some((at, home)) = home {
            let path = &self[at + home.len()..];
            // The first folder of a registry is the name of its server.
            return if home == "/registry/src/" {
                path.split_once('/').map_or(path, |(_, path)| path)
            } else {
                path
            };
        }
        // A different library: from the folder of its package.
        let package = self.rfind("/src/").and_then(|at| self[..at].rfind('/'));
        package.map_or(self.file_name(), |at| &self[at + 1..])
    }
}

impl<'a> Names<'a> {
    /// The names in some kinds of manifests. In a folder with two of them, the first kind gives the name.
    /// The name in a later tree replaces the name in an earlier tree.
    fn of(trees: &[&'a Files], kinds: &[Manifest]) -> Self {
        let names = kinds.iter().rev().flat_map(|manifest| {
            let texts = trees.iter().flat_map(|files| files.texts());
            let texts = texts.filter(|(path, _)| path.file_name() == manifest.file);
            texts.filter_map(|(path, text)| Some((path.folder(), (manifest.name)(text)?)))
        });
        Names(names.collect())
    }

    /// The folder and the name of the package of a file.
    fn package(&self, path: &str) -> Option<(&'a str, &str)> {
        path.folders()
            .find_map(|folder| self.0.get_key_value(folder))
            .map(|(folder, name)| (*folder, name.as_str()))
    }
}

impl<'a> Packages<'a> {
    pub(super) fn of(trees: &[&'a Files]) -> Self {
        Packages {
            all: Names::of(trees, &Manifest::ALL),
            crates: Names::of(trees, &[Manifest::CARGO]),
        }
    }

    pub(super) fn region<'p>(&'p self, path: &'p str) -> Region<'p> {
        let first = |path: &'p str| path.split_once('/').map(|(folder, _)| folder);
        let folder = |folder| Region { folder, name: folder };
        if path.in_library() {
            let shown = path.shown();
            // The name of a package can have more than one folder, and its version is in the last
            // one: `@types/node@24.1.0`.
            let version = shown.match_indices('@').map(|(at, _)| at).find(|at| *at > 0);
            let version = version.filter(|_| path.starts_with("/packages/")).unwrap_or_default();
            let name = first(&shown[version..]).map(|name| &shown[..version + name.len()]);
            return folder(name.unwrap_or(shown));
        }
        self.all
            .package(path)
            .map_or_else(|| folder(first(path).unwrap_or("(root)")), |(folder, name)| Region { folder, name })
    }

    /// The module of a file in the folder `src` of its package.
    pub(super) fn module(&self, path: &'a str) -> Option<Module<'a>> {
        let (package, _) = self.crates.package(path)?;
        let inside = path.strip_prefix(package)?;
        let inside = inside.strip_prefix('/').unwrap_or(inside).strip_prefix("src/")?.strip_suffix(".rs")?;
        let mut path: Vec<&str> = inside.split('/').collect();
        path.pop_if(|last| matches!(*last, "mod" | "lib" | "main"));
        Some(Module { package, path })
    }

    /// The folder of the package of a crate. Two packages with one name give no answer.
    pub(super) fn of_crate(&self, name: &str) -> Option<&'a str> {
        let mut found = self.crates.0.iter().filter(|(_, package)| package.replace('-', "_") == name);
        let (folder, _) = found.next()?;
        found.next().is_none().then_some(*folder)
    }
}

impl Module<'_> {
    /// The files that can have the text of the module.
    pub(super) fn files(&self) -> [String; 2] {
        let source = if self.package.is_empty() {
            "src".to_string()
        } else {
            format!("{}/src", self.package)
        };
        if self.path.is_empty() {
            return ["lib", "main"].map(|root| format!("{source}/{root}.rs"));
        }
        let path = self.path.join("/");
        [format!("{source}/{path}.rs"), format!("{source}/{path}/mod.rs")]
    }
}

#[cfg(test)]
mod tests {
    use semilla_transform::Files;

    use super::{Packages, Region, SourcePath};

    fn files(names: &[(&str, &str)]) -> Files {
        Files::from_texts(names.iter().map(|(path, text)| ((*path).to_string(), (*text).to_string())).collect())
    }

    #[test]
    fn a_path_of_a_library_has_no_folder_of_the_computer() {
        let shown = [
            "/home/u/.rustup/toolchains/x/lib/rustlib/src/rust/library/core/src/option.rs",
            "/home/u/.rustup/toolchains/x/lib/rustlib/src/rust/library/stdarch/crates/core_arch/src/lib.rs",
            "/home/u/.cargo/registry/src/index.crates.io-1/serde_json-1.0.154/src/lib.rs",
            "/home/u/.cargo/git/checkouts/tool-1/abc/src/lib.rs",
            "/home/u/project/dep/src/a/b.rs",
            "/home/u/build.rs",
            "/typeshed/54c96ec/stdlib/os/__init__.pyi",
            "/typescript/lib/lib.es5.d.ts",
            "/packages/@types/node@24.1.0/fs.d.ts",
            "/go/net/http/server.go",
            "/java/java.base/java/util/List.java",
            "/include/c++/14/vector",
            "/include/stdio.h",
            "/clang/stddef.h",
            "src/lib.rs",
        ]
        .map(SourcePath::shown);
        let expected = [
            "core/src/option.rs",
            "stdarch/crates/core_arch/src/lib.rs",
            "serde_json-1.0.154/src/lib.rs",
            "tool-1/abc/src/lib.rs",
            "dep/src/a/b.rs",
            "build.rs",
            "stdlib/os/__init__.pyi",
            "lib/lib.es5.d.ts",
            "@types/node@24.1.0/fs.d.ts",
            "net/http/server.go",
            "java.base/java/util/List.java",
            "c++/14/vector",
            "include/stdio.h",
            "clang/stddef.h",
            "src/lib.rs",
        ];
        assert_eq!(shown, expected);
    }

    #[test]
    fn the_nearest_package_has_a_file() {
        let files = files(&[
            ("Cargo.toml", "[workspace]\nmembers = [\"crates/*\"]"),
            ("crates/a/Cargo.toml", "[package]\nname = \"tool-a\""),
            ("crates/a/cases/one/Cargo.toml", "[package]\nname = \"case\""),
        ]);
        let packages = Packages::of(&[&files]);
        let region = |path| packages.region(path);
        let expected = |folder, name| Region { folder, name };
        assert_eq!(region("crates/a/src/lib.rs"), expected("crates/a", "tool-a"));
        assert_eq!(region("crates/a/cases/one/src/lib.rs"), expected("crates/a/cases/one", "case"));
        assert_eq!(region("docs/a.md"), expected("docs", "docs"));
        assert_eq!(region("README.md"), expected("(root)", "(root)"));
        let library = |path, name| assert_eq!(region(path), expected(name, name));
        library("/packages/@types/node@24.1.0/fs.d.ts", "@types/node@24.1.0");
        library("/packages/mitt@3.0.1/index.d.ts", "mitt@3.0.1");
        library("/packages/github.com/a/b@v1.2.0/c/d.go", "github.com/a/b@v1.2.0");
        library("/go/net/http/server.go", "net");
        library("/java/java.base/java/util/List.java", "java.base");
    }

    /// The manifest of a different language can be in the folder of a crate or in a folder of its sources.
    #[test]
    fn a_package_of_each_language_has_its_files() {
        let files = files(&[
            ("go.mod", "module example.com/shop\n"),
            ("web/package.json", "{ \"name\": \"@shop/web\" }"),
            ("web/test/package.json", "{ \"type\": \"module\" }"),
            ("native/package.json", "{ \"name\": \"@shop/native\" }"),
            ("native/Cargo.toml", "[package]\nname = \"shop-native\""),
            ("native/src/page/package.json", "{ \"name\": \"page\" }"),
            ("tools/pyproject.toml", "[project]\nname = \"shop-tools\""),
        ]);
        let packages = Packages::of(&[&files]);
        let name = |path| packages.region(path).name;
        assert_eq!(name("cart/cart.go"), "example.com/shop");
        assert_eq!(name("web/test/a.ts"), "@shop/web", "the nearest manifest has no name");
        assert_eq!(name("native/src/lib.rs"), "shop-native");
        assert_eq!(name("tools/src/shop/a.py"), "shop-tools");
        assert_eq!(packages.module("native/src/page/a.rs").unwrap().path, ["page", "a"]);
        assert_eq!(packages.of_crate("shop_tools"), None);
    }

    #[test]
    fn a_package_in_the_root_folder_has_its_modules_in_src() {
        let files = files(&[("Cargo.toml", "[package]\nname = \"graph-tool\"")]);
        let packages = Packages::of(&[&files]);
        let module = packages.module("src/map/mod.rs").unwrap();
        assert_eq!(
            (module.path.clone(), module.files()),
            (vec!["map"], ["src/map.rs", "src/map/mod.rs"].map(String::from))
        );
        assert_eq!(packages.of_crate("graph_tool"), Some(""));
        assert!(packages.module("tests/one.rs").is_none());
    }
}
