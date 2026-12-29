//! The modules of Go, with the program `go`.
//!
//! Each `go.mod` of a project names modules with their versions, and `go.sum` has the digest of each
//! of them. The program gets their files from a proxy and runs no code of them. The change set can
//! choose the text of these files. A `go.mod` can ask for a different version of the program, and it
//! can name a repository on an unknown server. The environment stops the two (see [`Settings`]).

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use semilla_tools::go::{GO, Settings, Toolchain};
use semilla_tools::paths::TreePath as _;
use semilla_tools::setup::Setup;

use super::super::described::Checkout;
use super::super::packages::{Installer, Packages, Report};
use super::super::program::Workplace;

/// The files that name the modules of a project. The last one lists the modules in the folder
/// `vendor` of a project.
const MANIFESTS: [&str; 5] = [Modules::MANIFEST, "go.sum", "go.work", "go.work.sum", "modules.txt"];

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

    /// The setup of a program that starts `go`. The modules are there after an installation. No
    /// compiler of C starts.
    pub(super) fn setup(toolchain: &Toolchain, place: &Workplace) -> Setup {
        let mut setup = toolchain.setup(&Modules::shown(place));
        setup.environment.push(("CGO_ENABLED", "0".into()));
        setup.read.push(Modules::downloads(place));
        setup
    }

    /// Gets the modules that a manifest names.
    fn get(&self, place: &Workplace, folder: &Path) -> Result<()> {
        let mut setup = Modules::setup(&self.0, place);
        setup.arguments = ["mod", "download"].map(OsString::from).into();
        setup
            .environment
            .extend([("GOMODCACHE", Modules::downloads(place).into()), ("GOFLAGS", "-modcacherw".into())]);
        setup.environment.extend(Settings::of_user().environment());
        place.install(&setup, folder, GO.name)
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
    use super::Modules;

    #[test]
    fn a_capital_letter_of_a_module_is_a_small_one_in_its_folder() {
        assert_eq!(Modules::plain("github.com/!burnt!sushi/toml"), "github.com/BurntSushi/toml");
        assert_eq!(Modules::plain("golang.org/x/net"), "golang.org/x/net");
    }
}
