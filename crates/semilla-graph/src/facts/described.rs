//! The collector of the languages whose project Semilla describes itself.
//!
//! A server of such a language gets the sources of a tree and a description of the project that
//! Semilla writes. Of the project itself, the description has at most each `package.json`. The
//! server reads no other configuration: it can start a program, and it can name packages that the
//! server asks a registry for. The server runs in the sandbox of a check build with no network, and
//! no code of the project runs. An [`Installer`] gets the packages that the project imports, before
//! the server starts.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ffi::OsStr;
use std::marker::PhantomData;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use semilla_normal::sandbox::Network;
use semilla_syntax::lang::Lang;
use semilla_tools::paths::TreePath;
use semilla_tools::setup::Setup;
use semilla_tools::wanted::Wanted;
use serde_json::Value;

use super::asked::{Asked, Gaps, NewNames};
use super::build::{Build, Origin};
use super::collect::{Analyzer, FactSource};
use super::library::Reader;
use super::packages::{Installer, Packages, Problem};
use super::program::{Launch, Workplace};
use super::server::{Limits, Server, Start};
use super::sources::{Libraries, Questions, Uri};
use super::tool::{Opens, Tool};
use super::trees::Tree;
use super::{Facts, Library};

/// The language server of `T` on this computer.
#[derive(Clone, Debug)]
pub struct LanguageServer<T>(Host<T>);

/// A program that Semilla found.
#[derive(Clone, Debug)]
pub(super) struct Host<T> {
    path: PathBuf,
    pub(super) version: String,
    language: PhantomData<T>,
}

/// A server that needs a description of the project.
pub(super) trait Described: Tool {
    /// The program that gets the packages of a project.
    type Installer: Installer;
    /// The setting that names the program.
    const SETTING: &'static str;
    /// How to install the program.
    const INSTALL: &'static str;
    /// The end of the name of each file that the server reads, and the name of its language in the
    /// protocol.
    const LANGUAGES: &'static [(&'static str, &'static str)];
    /// The text for the reviewer about an import that the server does not know.
    const UNKNOWN_IMPORT: &'static str;

    /// The count of the words of one tree that a slow server gets a question about. The files of the
    /// change come first (see [`Asked::choose`]).
    const WORDS: usize = usize::MAX;

    /// The version text of the program. It is a part of the identity of the facts.
    fn version(program: &Path) -> Result<String>;

    /// The settings in the first message to a server for the project in `folder`.
    fn options(_folder: &Uri) -> Value {
        Value::Null
    }

    /// True for the name of a file whose text helps to describe the project.
    fn is_manifest(name: &str) -> bool;

    /// What the last build of the author tells about the project.
    fn build(_origin: Origin<'_>) -> Result<Build> {
        Ok(Build::default())
    }

    /// The descriptions of the project in `folder`. Each file of the tree is in one of them.
    fn projects(folder: &Path, tree: &Checkout) -> Vec<Project>;

    /// The program that `path` starts.
    fn program(path: PathBuf) -> PathBuf {
        path
    }

    /// True for a version that has a server.
    fn has_server(_version: &str) -> bool {
        true
    }

    /// How the server at `program` runs with the folders of `place`.
    fn setup(program: &Path, place: &Workplace) -> Result<Setup>;

    /// The name in the protocol of the language of a file.
    fn language(path: &str) -> Option<&'static str> {
        let end = Path::new(path).extension()?.to_str()?;
        Self::LANGUAGES.iter().find(|(known, _)| *known == end).map(|(_, name)| *name)
    }
}

/// The files of one tree that a server reads, by their paths in the tree.
pub(super) struct Checkout {
    /// The text of each source.
    pub(super) files: BTreeMap<String, String>,
    pub(super) manifests: BTreeMap<String, String>,
    /// The sources and the manifests that the other tree does not have with the same text.
    pub(super) changed: BTreeSet<String>,
    /// The packages that the tree has after an installation.
    packages: Packages,
    pub(super) build: Build,
}

/// One description, and the files that the server reads with it.
pub(super) struct Project {
    /// The files of the description. A path starts at the top of the tree.
    pub(super) config: Vec<(String, String)>,
    pub(super) files: Vec<String>,
}

impl Checkout {
    /// Reads the files of a tree. A file that is not a UTF-8 text and a file that a tool wrote for
    /// a machine have no names for a reader.
    pub(super) fn read<T: Described>(root: &Path) -> Result<Checkout> {
        let tree = Tree::read(root)?;
        let is_source = |path: &str, text: &str| T::language(path).is_some() && !Lang::of_path(path).is_some_and(|lang| lang.is_minified(text));
        let name = |path: &str| path.rsplit('/').next().unwrap_or_default().to_string();
        Ok(Checkout {
            files: tree
                .texts(|path| T::language(path).is_some())
                .filter(|(path, text)| is_source(path, text))
                .collect(),
            manifests: tree
                .texts(|path| T::is_manifest(&name(path)) || T::Installer::is_manifest(&name(path)))
                .collect(),
            changed: BTreeSet::new(),
            packages: Packages::default(),
            build: Build::default(),
        })
    }

    /// Writes the sources to the new folder `to`.
    fn write(&self, to: &Path) -> Result<()> {
        std::fs::create_dir_all(to).with_context(|| format!("cannot make the folder {}", to.display()))?;
        self.files.iter().try_for_each(|(path, text)| Checkout::write_file(&to.join(path), text))
    }

    pub(super) fn write_file(path: &Path, text: &str) -> Result<()> {
        let written = path
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(path, text));
        written.with_context(|| format!("cannot write {}", path.display()))
    }

    /// True for a folder with a changed file.
    pub(super) fn has_change_in(&self, folder: &str) -> bool {
        self.changed.iter().any(|path| path.inside(folder).is_some())
    }

    /// Finds the files that `other` does not have with the same text.
    pub(super) fn compare(&mut self, other: &Checkout) {
        let files = self.files.iter().filter(|(path, text)| other.files.get(*path) != Some(text));
        let manifests = self.manifests.iter().filter(|(path, text)| other.manifests.get(*path) != Some(text));
        self.changed = files.chain(manifests).map(|(path, _)| path.clone()).collect();
    }
}

/// A server in one work folder.
struct Run<'p, T> {
    place: &'p Workplace,
    setup: Setup,
    limits: Limits,
    language: PhantomData<T>,
}

impl<T: Described> Run<'_, T> {
    /// Writes a description, and starts the server with its files.
    fn load(&self, folder: &PathBuf, (tree, project): (&Checkout, &Project)) -> Result<Server<T>> {
        let mut config = project.config.iter();
        config.try_for_each(|(path, text)| Checkout::write_file(&folder.join(path), text))?;
        let place = self.place;
        if let Some(state) = self.setup.state.as_ref().filter(|state| state.exists()) {
            std::fs::remove_dir_all(state).with_context(|| format!("cannot remove {}", state.display()))?;
        }
        let mut command = self.setup.command(Some(&place.trees), &[&place.temporary], Network::None)?;
        command.current_dir(folder);
        let start = Start {
            command,
            log: place.log("server"),
            settings: T::options(&Uri::of(folder)),
        };
        let server = Server::start(start, &[folder], self.limits)?;
        let files = project.files.iter().filter(|_| T::OPENS == Opens::All);
        let mut files = files.filter_map(|path| Some((path, T::language(path)?, tree.files.get(path)?)));
        files.try_for_each(|(path, language, text)| server.open(&Uri::of(&folder.join(path)), language, text))?;
        Ok(server)
    }

    /// `addresses` has the library files that a former server gave.
    fn questions<'s>(&self, server: &'s mut Server<T>, folder: &Path, tree: &Checkout, addresses: HashMap<String, Uri>) -> Questions<'s, T> {
        let libraries = Libraries {
            own: self.setup.libraries.clone(),
            packages: tree.packages.clone(),
            addresses,
        };
        Questions::new(server, folder, libraries)
    }

    /// Asks about the names of the files that `wanted` accepts, up to [`Described::WORDS`] words.
    fn ask(&self, folder: &PathBuf, tree: &Checkout, wanted: impl Fn(&str) -> bool) -> Result<Asked> {
        let mut projects = T::projects(folder, tree).into_iter();
        let mut asked = projects.try_fold(Asked::new(T::WORDS), |mut asked, project| {
            let files: Vec<String> = project.files.iter().filter(|path| wanted(path)).cloned().collect();
            if !files.is_empty() {
                let mut server = self.load(folder, (tree, &project))?;
                let known = std::mem::take(&mut asked.addresses);
                let mut questions = self.questions(&mut server, folder, tree, known);
                let files = asked.choose(&questions.sources, files, &tree.changed)?;
                let mut parts = files.chunks(T::OPENS.count());
                parts.try_for_each(|files| asked.add(&mut questions, files))?;
                asked.addresses = questions.sources.addresses();
            }
            anyhow::Ok(asked)
        })?;
        asked.settle();
        Ok(asked)
    }
}

impl Gaps {
    fn join(self, other: Gaps) -> Gaps {
        Gaps {
            unknown_import: self.unknown_import || other.unknown_import,
            files: self.files + other.files,
        }
    }

    /// The text for the reviewer. `causes` tells why packages are missing.
    fn text<'c, T: Described>(self, causes: impl Iterator<Item = &'c String>) -> Option<String> {
        let imports = self.unknown_import.then(|| {
            let causes = causes.map(String::as_str);
            std::iter::once(T::UNKNOWN_IMPORT).chain(causes).collect::<Vec<_>>().join(" ")
        });
        let files = (self.files > 0).then(|| {
            format!(
                "{} is slow, so Semilla asked it about {} words of the project at most. {} files have no definitions and no types for their names.",
                T::NAME,
                T::WORDS,
                self.files
            )
        });
        let texts: Vec<String> = imports.into_iter().chain(files).collect();
        (!texts.is_empty()).then(|| texts.join("\n"))
    }
}

impl<T: Described> Host<T> {
    const WANTED: Wanted = Wanted {
        name: T::NAME,
        setting: T::SETTING,
        install: T::INSTALL,
    };

    /// Finds the program that has a server.
    pub(super) fn search(named: Option<&OsStr>, folders: &OsStr) -> Result<Host<T>> {
        Host::<T>::WANTED.search(named, folders, Host::at)
    }

    /// The program that `path` starts, with the version that it gives.
    fn at(path: PathBuf) -> Result<Host<T>> {
        let path = T::program(path);
        let version = T::version(&path)?;
        if !T::has_server(&version) {
            bail!("{version} has no language server. {}", T::INSTALL);
        }
        Ok(Host {
            path,
            version,
            language: PhantomData,
        })
    }

    /// The last build of the author. Without the folder of the author, there is none.
    fn build(source: &FactSource<LanguageServer<T>>) -> Result<Build> {
        let origin = source.author.as_deref().map(|author| Origin {
            author,
            trees: [&source.new, &source.old],
        });
        origin.map_or_else(|| Ok(Build::default()), T::build)
    }

    /// Why Semilla gets no packages for the server, or `None` when it can get them.
    fn no_packages(project_code: bool) -> Option<String> {
        let cause = Launch::no_code(project_code).filter(|_| T::Installer::USES_NETWORK)?;
        Some(format!("Semilla did not get the packages: {cause}."))
    }

    /// Gets the packages of the trees. The result is the reason of each missing part.
    fn install(place: &Workplace, new: &mut Checkout, old: Option<&mut Checkout>, progress: &impl Fn(&str)) -> Result<Vec<Problem>> {
        let mut trees: Vec<(&Path, &mut Checkout)> = old.into_iter().map(|old| (place.old.as_path(), old)).collect();
        trees.push((&place.new, new));
        let installer = match T::Installer::find() {
            Ok(installer) => installer,
            Err(error) => {
                let text = format!("{error:#}.");
                return Ok(vec![Problem { text, stays: false }]);
            }
        };
        let all: Vec<(&Path, &Checkout)> = trees.iter().map(|(folder, tree)| (*folder, &**tree)).collect();
        let problems = installer.install(place, &all, progress)?;
        for (folder, tree) in trees {
            tree.packages = T::Installer::packages(place, folder, tree);
        }
        Ok(problems)
    }

    fn collect(&self, source: &FactSource<LanguageServer<T>>, limits: Limits, progress: impl Fn(&str)) -> Result<Facts> {
        let place = Workplace::create(&source.work)?;
        let (mut new, mut old) = (Checkout::read::<T>(&source.new)?, Checkout::read::<T>(&source.old)?);
        new.compare(&old);
        old.compare(&new);
        new.build = Host::<T>::build(source)?;
        old.build = new.build.clone();
        new.write(&place.new)?;
        let old_files = source.old_files.iter().map(String::as_str);
        let old_files: BTreeSet<&str> = old_files.filter(|path| T::language(path).is_some()).collect();
        let mut old = (!old_files.is_empty()).then_some(old);
        old.as_ref().map_or(Ok(()), |old| old.write(&place.old))?;
        let no_packages = Host::<T>::no_packages(source.project_code);
        let problems = match no_packages {
            None => Host::<T>::install(&place, &mut new, old.as_mut(), &progress)?,
            Some(_) => Vec::new(),
        };

        progress(&format!("{} gives the definitions", T::NAME));
        let mut setup = T::setup(&self.path, &place)?;
        setup.libraries.extend(new.build.folders.iter().cloned());
        let run = Run::<T> {
            setup,
            place: &place,
            limits,
            language: PhantomData,
        };
        let asked = run.ask(&place.new, &new, |_| true)?;
        let gaps = asked.gaps;
        let NewNames {
            mut index,
            mut by_place,
            syntax,
            mut addresses,
        } = asked.into_new();
        let old = old.map(|tree| {
            let mut asked = run.ask(&place.old, &tree, |path| old_files.contains(path))?;
            // The questions about the libraries go to the server of the new tree. It knows a file of
            // a package only when a name of the new tree leads to it.
            asked.leave(|path| tree.packages.file(path).is_some() && !syntax.contains_key(path));
            anyhow::Ok(asked)
        });
        let mut old = old.transpose()?.unwrap_or_default();
        let gaps = gaps.join(old.gaps);
        addresses.extend(std::mem::take(&mut old.addresses));
        let old = old.merge_into(&mut index)?;
        by_place.extend(old.by_place);

        progress(&format!("{} gives the text of the libraries", T::NAME));
        let locals = index.files.values().flat_map(|file| file.locals.values());
        let types = locals.flat_map(|local| &local.types).map(|home| home.place.clone()).collect();
        let library = match T::projects(&place.new, &new).first() {
            None => Library::default(),
            Some(project) => {
                let mut server = run.load(&place.new, (&new, project))?;
                let questions = run.questions(&mut server, &place.new, &new, addresses);
                let reader = Reader::new(questions, &mut index.symbols, by_place, syntax);
                reader.read(types).context("cannot read the libraries")?
            }
        };
        Ok(Facts {
            symbols: index.symbols,
            files: index.files,
            old_files: old.files,
            library,
            is_partial: problems.iter().any(|problem| !problem.stays),
            limit: gaps.text::<T>(no_packages.iter().chain(problems.iter().map(|problem| &problem.text))),
            ..Facts::default()
        })
    }
}

impl<T: Described> Analyzer for LanguageServer<T> {
    const NAME: &'static str = T::NAME;

    fn find() -> Result<LanguageServer<T>> {
        let (named, folders) = Host::<T>::WANTED.places();
        Host::search(named.as_deref(), &folders).map(LanguageServer)
    }

    fn runs_code(allowed: bool) -> bool {
        T::Installer::USES_NETWORK && Host::<T>::no_packages(allowed).is_none()
    }

    /// The packages depend on the installer, so its version is in the text too.
    fn version(&self) -> String {
        let installer = T::Installer::find().map_or_default(|installer| installer.version());
        format!("{} {} {installer}", T::NAME, self.0.version).trim_end().to_string()
    }

    fn reads(path: &str) -> bool {
        T::language(path).is_some()
    }

    fn surroundings(source: &FactSource<Self>) -> Result<String> {
        Host::<T>::build(source).map(|build| build.digest)
    }

    fn collect(source: &FactSource<Self>, progress: impl Fn(&str)) -> Result<Facts> {
        source.program.0.collect(source, Limits::DEFAULT, progress)
    }
}
