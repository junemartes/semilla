//! The modules of Go, with the program `go`.
//!
//! Each `go.mod` of a project names modules with their versions, and `go.sum` has the digest of each
//! of them. The program gets their files from a proxy and runs no code of them. The change set can
//! choose the text of these files. A `go.mod` can ask for a different version of the program, and it
//! can name a repository on an unknown server. The environment stops the two (see [`Settings`]).

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use semilla_normal::sandbox::Network;

use super::super::described::Checkout;
use super::super::packages::{Installer, Packages, Report};
use super::super::program::Workplace;
use super::super::setup::Setup;
use super::super::sources::Root;
use super::super::wanted::Wanted;
use crate::paths::TreePath as _;

const GO: Wanted = Wanted {
    name: "go",
    setting: "SEMILLA_GO",
    install: "Install Go",
};

/// The files that name the modules of a project. The last one lists the modules in the folder
/// `vendor` of a project.
const MANIFESTS: [&str; 5] = [Modules::MANIFEST, "go.sum", "go.work", "go.work.sum", "modules.txt"];

/// The program `go` with its library.
#[derive(Clone, Debug)]
pub(super) struct Toolchain {
    /// The folder with the program and with the sources of the library.
    root: PathBuf,
    version: String,
}

impl Toolchain {
    /// Finds the program on this computer.
    pub(super) fn find() -> Result<Toolchain> {
        let (named, folders) = GO.places();
        GO.search(named.as_deref(), &folders, |path| Toolchain::at(&path))
    }

    /// The tool chain of the program that `path` starts. The path can lead to a script of a version
    /// manager, and the program says where its own folder is.
    fn at(path: &Path) -> Result<Toolchain> {
        let real = std::fs::canonicalize(path).with_context(|| format!("cannot find {}", path.display()))?;
        let ask = |name: &str| {
            let setup = Setup {
                program: real.clone(),
                arguments: ["env", name].map(OsString::from).into(),
                environment: Toolchain::ENVIRONMENT.map(|(name, value)| (name, value.into())).into(),
                read: real.ancestors().nth(2).map(Path::to_path_buf).into_iter().collect(),
                ..Setup::default()
            };
            Wanted::version(path, setup.command(None, &[], Network::None)?)
        };
        Ok(Toolchain {
            root: ask("GOROOT")?.into(),
            version: ask("GOVERSION")?,
        })
    }

    /// The variables of each run. The program reads no settings of the user, starts no different
    /// version of itself, and starts no compiler of C.
    const ENVIRONMENT: [(&'static str, &'static str); 3] = [("GOTOOLCHAIN", "local"), ("GOENV", "off"), ("CGO_ENABLED", "0")];

    /// The setup of a program that starts `go`. The modules are there after an installation.
    pub(super) fn setup(&self, place: &Workplace) -> Setup {
        let programs = self.root.join("bin");
        let path = [programs.as_os_str(), OsStr::new(":"), OsStr::new(Setup::PATH)].into_iter().collect();
        let own = Toolchain::ENVIRONMENT.map(|(name, value)| (name, value.into()));
        Setup {
            environment: [("PATH", path), ("GOPROXY", "off".into()), ("GOMODCACHE", Modules::shown(place).into())]
                .into_iter()
                .chain(own)
                .collect(),
            read: vec![self.root.clone(), Modules::downloads(place)],
            libraries: vec![Root {
                folder: self.root.join("src"),
                shown: "/go",
                grows: false,
            }],
            ..Setup::default()
        }
    }
}

/// The settings of the user about the servers of modules. A module that they name as private is no
/// question to a public server.
struct Settings(BTreeMap<String, String>);

impl Settings {
    /// The variables that name the proxy, the private modules, and the public list of the digests.
    const NAMES: [&'static str; 5] = [Settings::PROXY, "GOPRIVATE", "GONOPROXY", "GONOSUMDB", "GOSUMDB"];

    const PROXY: &'static str = "GOPROXY";

    /// The settings of this process, and the file that `go env -w` writes. The word `off` in place of
    /// the path of the file means no file.
    fn of_user() -> Settings {
        let folder = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from);
        let folder = folder.or_else(|| Some(std::env::home_dir()?.join(".config")));
        let file = std::env::var_os("GOENV").map(PathBuf::from).or_else(|| Some(folder?.join("go/env")));
        let file = file.filter(|file| file.is_absolute());
        let text = file.and_then(|file| std::fs::read_to_string(file).ok()).unwrap_or_default();
        Settings::of(&text, |name| std::env::var(name).ok())
    }

    /// A variable comes before a line of the file.
    fn of(file: &str, variable: impl Fn(&str) -> Option<String>) -> Settings {
        let lines = file.lines().filter_map(|line| line.split_once('='));
        let lines = lines.map(|(name, value)| (name.to_string(), value.to_string()));
        let variables = Settings::NAMES.iter().filter_map(|name| Some(((*name).to_string(), variable(name)?)));
        Settings(lines.chain(variables).filter(|(_, value)| !value.is_empty()).collect())
    }

    /// The variables of an installation. The program gets a module only from a proxy. It asks the
    /// server in the path of a module only when the user marks the module as private, and it starts
    /// no program of a repository.
    fn environment(&self) -> impl Iterator<Item = (&'static str, OsString)> {
        let proxies = self.0.get(Settings::PROXY).map_or("https://proxy.golang.org", String::as_str);
        let proxies: Vec<&str> = proxies.split([',', '|']).filter(|proxy| *proxy != "direct").collect();
        let proxies = if proxies.is_empty() { "off".to_string() } else { proxies.join(",") };
        let others = Settings::NAMES.iter().filter(|name| **name != Settings::PROXY);
        let others = others.filter_map(|name| Some((*name, OsString::from(self.0.get(*name)?))));
        [(Settings::PROXY, proxies.into()), ("GOVCS", "*:off".into())].into_iter().chain(others)
    }
}

/// The installer of the modules.
#[derive(Clone, Debug)]
pub(in crate::facts) struct Modules(Toolchain);

impl Modules {
    /// The file at the top of each module.
    const MANIFEST: &'static str = "go.mod";

    /// The folder of the modules. It stays for the next run.
    fn downloads(place: &Workplace) -> PathBuf {
        place.downloads.join("go")
    }

    /// The folder of the modules for the server. It is a link that only an installation makes: the
    /// facts of a run with no installation do not depend on an earlier run.
    fn shown(place: &Workplace) -> PathBuf {
        place.temporary.join("modules")
    }

    /// Gets the modules that a manifest names.
    fn get(&self, place: &Workplace, folder: &Path) -> Result<()> {
        let mut setup = self.0.setup(place);
        setup.program = self.0.root.join("bin/go");
        setup.arguments = ["mod", "download"].map(OsString::from).into();
        setup
            .environment
            .extend([("GOMODCACHE", Modules::downloads(place).into()), ("GOFLAGS", "-modcacherw".into())]);
        setup.environment.extend(Settings::of_user().environment());
        setup.install(place, folder, GO.name)
    }

    /// The folders of the modules of a tree that have a changed file.
    fn folders(tree: &Checkout) -> impl Iterator<Item = &str> {
        let manifests = tree.manifests.keys().filter(|path| path.file_name() == Modules::MANIFEST);
        let is_changed = |folder: &&str| tree.changed.iter().any(|path| path.inside(folder).is_some());
        manifests.map(|path| path.folder()).filter(is_changed)
    }

    /// Adds the modules in a folder: `github.com/spf13/cobra@v1.10.2`. A capital letter has the form
    /// `!a` in the name of a folder.
    fn add(folder: &Path, above: &str, found: &mut Packages) {
        let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
        entries.filter(|entry| entry.path().is_dir()).for_each(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let full = if above.is_empty() { name } else { format!("{above}/{name}") };
            match full.split_once('@') {
                Some((name, version)) => found.add(entry.path(), &Modules::plain(name), version),
                None if full == "cache" => {}
                None => Modules::add(&entry.path(), &full, found),
            }
        });
    }

    /// The name of a module from the name of its folder.
    fn plain(name: &str) -> String {
        let mut parts = name.split('!');
        let first = parts.next().unwrap_or_default().to_string();
        parts.fold(first, |plain, part| {
            let (letter, rest) = part.split_at(part.len().min(1));
            plain + &letter.to_ascii_uppercase() + rest
        })
    }
}

impl Installer for Modules {
    const USES_NETWORK: bool = true;

    fn find() -> Result<Modules> {
        Toolchain::find().map(Modules)
    }

    fn version(&self) -> String {
        self.0.version.clone()
    }

    fn is_manifest(name: &str) -> bool {
        MANIFESTS.contains(&name)
    }

    fn install(&self, place: &Workplace, trees: &[(&Path, &Checkout)], progress: &impl Fn(&str)) -> Result<Vec<String>> {
        let mut report = Report::new(GO.name, progress);
        for (folder, tree) in trees {
            tree.manifests
                .iter()
                .try_for_each(|(path, text)| Checkout::write_file(&folder.join(path), text))?;
            Modules::folders(tree).for_each(|own| {
                let part = if own.is_empty() {
                    "modules".to_string()
                } else {
                    format!("modules of `{own}`")
                };
                progress(&format!("{} gets the {part}", GO.name));
                report.add(&part, self.get(place, &folder.join(own)));
            });
        }
        std::fs::create_dir_all(Modules::downloads(place))?;
        std::os::unix::fs::symlink(Modules::downloads(place), Modules::shown(place)).context("cannot show the modules")?;
        Ok(report.problems)
    }

    fn packages(place: &Workplace, _: &Path, _: &Checkout) -> Packages {
        let mut found = Packages::default();
        Modules::add(&Modules::shown(place), "", &mut found);
        found
    }
}

#[cfg(test)]
mod tests {
    use super::{Modules, Settings};

    #[test]
    fn a_module_comes_only_from_a_proxy_of_the_user() {
        let environment = |file: &str, variable: &str| {
            let settings = Settings::of(file, |name| (name == "GOPROXY" && !variable.is_empty()).then(|| variable.to_string()));
            let all = settings.environment().map(|(name, value)| format!("{name}={}", value.display()));
            all.collect::<Vec<_>>()
        };
        assert_eq!(environment("", ""), ["GOPROXY=https://proxy.golang.org", "GOVCS=*:off"]);
        assert_eq!(
            environment("GOPRIVATE=a.b/*\nGOPROXY=https://one\nGOFLAGS=-x\n", "https://two|https://three,direct"),
            ["GOPROXY=https://two,https://three", "GOVCS=*:off", "GOPRIVATE=a.b/*"]
        );
        assert_eq!(environment("GOPROXY=direct\n", "")[0], "GOPROXY=off");
    }

    #[test]
    fn a_capital_letter_of_a_module_is_a_small_one_in_its_folder() {
        assert_eq!(Modules::plain("github.com/!burnt!sushi/toml"), "github.com/BurntSushi/toml");
        assert_eq!(Modules::plain("golang.org/x/net"), "golang.org/x/net");
    }
}
