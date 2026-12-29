//! The program `go`: where it is, and the settings of the user.

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use semilla_normal::sandbox::Network;

use crate::setup::{Root, Setup};
use crate::wanted::Wanted;

/// How Semilla finds the program.
pub const GO: Wanted = Wanted {
    name: "go",
    setting: "SEMILLA_GO",
    install: "Install Go",
};

/// The program `go` with its library.
#[derive(Clone, Debug)]
pub struct Toolchain {
    /// The folder with the program and with the sources of the library.
    root: PathBuf,
    /// The version text: `go1.27.5`.
    pub version: String,
}

impl Toolchain {
    /// Finds the program on this computer.
    ///
    /// # Errors
    /// Returns how to install the program when it is not there.
    pub fn find() -> Result<Toolchain> {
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

    /// The variables of each run. The program reads no settings of the user, and it starts no
    /// different version of itself.
    const ENVIRONMENT: [(&'static str, &'static str); 2] = [("GOTOOLCHAIN", "local"), ("GOENV", "off")];

    /// The program itself. The path of [`GO`] can lead to a script of a version manager.
    #[must_use]
    pub fn program(&self) -> PathBuf {
        self.root.join("bin/go")
    }

    /// The setup of the program, or of a program that starts it. It asks no server for a module, and
    /// it finds the modules in the folder `modules`.
    #[must_use]
    pub fn setup(&self, modules: &Path) -> Setup {
        let programs = self.root.join("bin");
        let path = [programs.as_os_str(), OsStr::new(":"), OsStr::new(Setup::PATH)].into_iter().collect();
        let own = Toolchain::ENVIRONMENT.map(|(name, value)| (name, value.into()));
        Setup {
            program: self.program(),
            environment: [("PATH", path), ("GOPROXY", "off".into()), ("GOMODCACHE", modules.into())]
                .into_iter()
                .chain(own)
                .collect(),
            read: vec![self.root.clone(), modules.to_path_buf()],
            libraries: vec![Root {
                folder: self.root.join("src"),
                shown: "/go".to_string(),
                grows: false,
            }],
            ..Setup::default()
        }
    }
}

/// The settings of the user about the modules. A module that they name as private is no question to a
/// public server.
pub struct Settings(BTreeMap<String, String>);

impl Settings {
    /// The variables that name the proxy, the private modules, and the public list of the digests.
    const SERVERS: [&'static str; 5] = [Settings::PROXY, "GOPRIVATE", "GONOPROXY", "GONOSUMDB", "GOSUMDB"];

    const PROXY: &'static str = "GOPROXY";

    /// The variable of the folder of the modules, and the variable of the folder that has it.
    const FOLDERS: [&'static str; 2] = ["GOMODCACHE", "GOPATH"];

    /// The settings of this process, and the file that `go env -w` writes. The word `off` in place of
    /// the path of the file means no file.
    #[must_use]
    pub fn of_user() -> Settings {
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
        let names = Settings::SERVERS.iter().chain(&Settings::FOLDERS);
        let variables = names.filter_map(|name| Some(((*name).to_string(), variable(name)?)));
        Settings(lines.chain(variables).filter(|(_, value)| !value.is_empty()).collect())
    }

    /// The variables of an installation. The program gets a module only from a proxy. It asks the
    /// server in the path of a module only when the user marks the module as private, and it starts
    /// no program of a repository.
    pub fn environment(&self) -> impl Iterator<Item = (&'static str, OsString)> {
        let proxies = self.0.get(Settings::PROXY).map_or("https://proxy.golang.org", String::as_str);
        let proxies: Vec<&str> = proxies.split([',', '|']).filter(|proxy| *proxy != "direct").collect();
        let proxies = if proxies.is_empty() { "off".to_string() } else { proxies.join(",") };
        let others = Settings::SERVERS.iter().filter(|name| **name != Settings::PROXY);
        let others = others.filter_map(|name| Some((*name, OsString::from(self.0.get(*name)?))));
        [(Settings::PROXY, proxies.into()), ("GOVCS", "*:off".into())].into_iter().chain(others)
    }

    /// The folder of the modules that the user has. `GOPATH` can name more than one folder, and the
    /// first one has the modules.
    #[must_use]
    pub fn modules(&self) -> Option<PathBuf> {
        let [own, folders] = Settings::FOLDERS.map(|name| self.0.get(name));
        let first = || std::env::split_paths(folders?).next();
        let above = || first().or_else(|| Some(std::env::home_dir()?.join("go")));
        own.map(PathBuf::from).or_else(|| Some(above()?.join("pkg/mod")))
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::Settings;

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
    fn the_folder_of_the_modules_of_the_user() {
        let folder = |file: &str| Settings::of(file, |_| None).modules().unwrap();
        assert_eq!(folder("GOPATH=/a:/b\n"), Path::new("/a/pkg/mod"));
        assert_eq!(folder("GOPATH=/a\nGOMODCACHE=/c\n"), Path::new("/c"));
        assert!(folder("").ends_with("go/pkg/mod"));
    }
}
