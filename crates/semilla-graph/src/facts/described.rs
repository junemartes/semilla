//! The collector of the languages whose project Semilla describes itself.
//!
//! A server of such a language gets the sources of a tree and a description of the project that
//! Semilla writes. Of the project itself, the description has at most each `package.json`. The
//! server reads no other configuration: it can start a program, and it can name packages that the
//! server asks a registry for. The server runs in the sandbox of a check build with no network, and
//! no code of the project runs.

use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::marker::PhantomData;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use semilla_normal::sandbox::{OpenCommand, Sandbox};
use semilla_syntax::lang::Lang;
use serde_json::Value;

use super::asked::{Asked, NewNames};
use super::collect::{Analyzer, FactSource};
use super::library::Reader;
use super::program::Workplace;
use super::server::{Limits, Server, Start};
use super::sources::{Questions, Root, Uri};
use super::tool::Tool;
use super::trees::Tree;
use super::{Facts, Library};

/// The time limit for the version text.
const VERSION_LIMIT: Duration = Duration::from_secs(30);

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
    /// The setting that names the program.
    const SETTING: &'static str;
    /// How to install the program.
    const INSTALL: &'static str;
    const ARGUMENTS: &'static [&'static str];
    /// The end of the name of each file that the server reads, and the name of its language in the
    /// protocol.
    const LANGUAGES: &'static [(&'static str, &'static str)];
    /// The type of a value that the server knows nothing about.
    const UNKNOWN: &'static str;

    /// True for the name of a file whose text helps to describe the project.
    fn is_manifest(name: &str) -> bool;

    /// The descriptions of the project. Each file of the tree is in one of them.
    fn projects(tree: &Checkout) -> Vec<Project>;

    /// The program that `path` starts.
    fn program(path: PathBuf) -> PathBuf {
        path
    }

    /// True for a version that has a server.
    fn has_server(_version: &str) -> bool {
        true
    }

    /// The folders with the library files of the program at `program`, whose home folder is `home`.
    fn libraries(program: &Path, home: &Path) -> Vec<Root>;

    /// The name in the protocol of the language of a file.
    fn language(path: &str) -> Option<&'static str> {
        let end = Path::new(path).extension()?.to_str()?;
        Self::LANGUAGES.iter().find(|(known, _)| *known == end).map(|(_, name)| *name)
    }
}

/// The files of one tree that a server reads, by their paths in the tree.
pub(super) struct Checkout {
    /// The sources, in the order of their paths.
    pub(super) files: Vec<(String, String)>,
    pub(super) manifests: Vec<(String, String)>,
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
            manifests: tree.texts(|path| T::is_manifest(&name(path))).collect(),
        })
    }

    /// Writes the sources to the new folder `to`.
    fn write(&self, to: &Path) -> Result<()> {
        std::fs::create_dir_all(to).with_context(|| format!("cannot make the folder {}", to.display()))?;
        self.files.iter().try_for_each(|(path, text)| Checkout::write_file(&to.join(path), text))
    }

    fn write_file(path: &Path, text: &str) -> Result<()> {
        let written = path
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(path, text));
        written.with_context(|| format!("cannot write {}", path.display()))
    }

    fn text(&self, path: &str) -> &str {
        let found = self.files.binary_search_by(|(known, _)| known.as_str().cmp(path));
        found.map_or("", |number| &self.files[number].1)
    }
}

impl<T: Described> Host<T> {
    /// Finds the program: the one that the setting names, or the first one of the search path that
    /// has a server.
    pub(super) fn search(named: Option<&OsStr>, folders: &OsStr) -> Result<Host<T>> {
        if let Some(path) = named {
            let program = std::path::absolute(path).map_err(anyhow::Error::from).and_then(Host::at);
            return program.with_context(|| format!("{} names the program {}", T::SETTING, path.display()));
        }
        std::env::split_paths(folders)
            .map(|folder| folder.join(T::NAME))
            .filter(|path| path.is_file())
            .find_map(|path| Host::at(path).ok())
            .with_context(|| format!("cannot find {}. {}, or set {}", T::NAME, T::INSTALL, T::SETTING))
    }

    /// The program that `path` starts, with the version that it gives.
    fn at(path: PathBuf) -> Result<Host<T>> {
        let path = T::program(path);
        let mut command = Host::<T>::sandbox(&path, vec![path.clone()], None)?;
        command.arg("--version").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
        let mut child = command.start().with_context(|| format!("cannot start {}", path.display()))?;
        let output = child.output();
        let Some(status) = child.wait(VERSION_LIMIT)? else {
            bail!("{} gives no version in {} seconds", path.display(), VERSION_LIMIT.as_secs());
        };
        let version = output.map(std::io::read_to_string).transpose()?.unwrap_or_default().trim().to_string();
        if !status.success() || version.is_empty() {
            bail!("{} gives no version ({status})", path.display());
        }
        if !T::has_server(&version) {
            bail!("{version} has no language server. {}", T::INSTALL);
        }
        Ok(Host {
            path,
            version,
            language: PhantomData,
        })
    }

    /// The command of a program that reads `read` and writes only its home folder. It gets no
    /// variable of this process.
    fn sandbox(path: &Path, read: Vec<PathBuf>, home: Option<&Path>) -> Result<OpenCommand> {
        let sandbox = Sandbox {
            folders: home.into_iter().map(Path::to_path_buf).collect(),
            files: Vec::new(),
            read,
        };
        let command = sandbox.open(path);
        let mut command = command.map_err(|cause| anyhow!("cannot start the sandbox for {}: {cause}", T::NAME))?;
        command.env_clear().env("PATH", "/usr/bin:/bin");
        if let Some(home) = home {
            command.env("HOME", home).env("TMPDIR", home);
        }
        Ok(command)
    }

    /// Starts the server on the tree in `folder`.
    fn start(&self, place: &Workplace, folder: &PathBuf, limits: Limits) -> Result<Server<T>> {
        let home = &place.temporary;
        let libraries = T::libraries(&self.path, home).into_iter().map(|root| root.folder);
        let read = libraries.chain([&self.path, &place.old, &place.new].map(PathBuf::clone));
        let mut command = Host::<T>::sandbox(&self.path, read.collect(), Some(home))?;
        command.args(T::ARGUMENTS).current_dir(folder);
        let start = Start {
            command,
            log: place.log("server"),
            settings: Value::Null,
        };
        Server::start(start, &[folder], limits)
    }

    /// Writes a description, and starts the server with its files.
    fn load(&self, place: &Workplace, folder: &PathBuf, (tree, project): (&Checkout, &Project), limits: Limits) -> Result<Server<T>> {
        let mut config = project.config.iter();
        config.try_for_each(|(path, text)| Checkout::write_file(&folder.join(path), text))?;
        let server = self.start(place, folder, limits)?;
        let files = project.files.iter().filter_map(|path| Some((path, T::language(path)?)));
        files
            .into_iter()
            .try_for_each(|(path, language)| server.open(&Uri::of(&folder.join(path)), language, tree.text(path)))?;
        Ok(server)
    }

    fn questions<'s>(&self, server: &'s mut Server<T>, place: &Workplace, folder: &Path) -> Questions<'s, T> {
        Questions::new(server, folder, T::libraries(&self.path, &place.temporary))
    }

    /// Asks about the names of the files that `wanted` accepts.
    fn ask(&self, place: &Workplace, folder: &PathBuf, tree: &Checkout, limits: Limits, wanted: impl Fn(&str) -> bool) -> Result<Asked> {
        let projects = T::projects(tree).into_iter();
        projects.into_iter().try_fold(Asked::default(), |mut asked, project| {
            let files: Vec<String> = project.files.iter().filter(|path| wanted(path)).cloned().collect();
            if !files.is_empty() {
                let mut server = self.load(place, folder, (tree, &project), limits)?;
                asked.add(&mut self.questions(&mut server, place, folder), &files)?;
            }
            Ok(asked)
        })
    }

    fn collect(&self, source: &FactSource<LanguageServer<T>>, limits: Limits, progress: impl Fn(&str)) -> Result<Facts> {
        let place = Workplace::create(&source.work)?;
        let new = Checkout::read::<T>(&source.new)?;
        new.write(&place.new)?;
        let old_files: BTreeSet<&str> = source
            .old_files
            .iter()
            .map(String::as_str)
            .filter(|path| T::language(path).is_some())
            .collect();

        progress(&format!("{} gives the definitions", T::NAME));
        let asked = self.ask(&place, &place.new, &new, limits, |_| true)?;
        let has_unknown_import = asked.has_unknown_import;
        let NewNames {
            mut index,
            mut by_place,
            syntax,
        } = asked.into_new();
        let old = if old_files.is_empty() {
            Asked::default()
        } else {
            let old = Checkout::read::<T>(&source.old)?;
            old.write(&place.old)?;
            self.ask(&place, &place.old, &old, limits, |path| old_files.contains(path))?
        };
        let has_unknown_import = has_unknown_import || old.has_unknown_import;
        let old = old.merge_into(&mut index)?;
        by_place.extend(old.by_place);

        progress(&format!("{} gives the text of the libraries", T::NAME));
        let locals = index.files.values().flat_map(|file| file.locals.values());
        let types = locals.flat_map(|local| &local.types).map(|home| home.place.clone()).collect();
        let library = match T::projects(&new).first() {
            None => Library::default(),
            Some(project) => {
                let mut server = self.load(&place, &place.new, (&new, project), limits)?;
                let questions = self.questions(&mut server, &place, &place.new);
                let reader = Reader::new(questions, &mut index.symbols, by_place, syntax);
                reader.read(types).context("cannot read the libraries")?
            }
        };
        Ok(Facts {
            symbols: index.symbols,
            files: index.files,
            old_files: old.files,
            library,
            limit: has_unknown_import.then(Host::<T>::limit),
            ..Facts::default()
        })
    }

    /// The text for the reviewer about a project that imports a package.
    fn limit() -> String {
        format!(
            "{} does not have each package that the project imports. A type from such a package shows as `{}`.",
            T::NAME,
            T::UNKNOWN
        )
    }
}

impl<T: Described> Analyzer for LanguageServer<T> {
    const NAME: &'static str = T::NAME;

    fn find() -> Result<LanguageServer<T>> {
        let named = std::env::var_os(T::SETTING).filter(|path| !path.is_empty());
        Host::search(named.as_deref(), &std::env::var_os("PATH").unwrap_or_default()).map(LanguageServer)
    }

    fn version(&self) -> String {
        format!("{} {}", T::NAME, self.0.version)
    }

    fn reads(path: &str) -> bool {
        T::language(path).is_some()
    }

    fn collect(source: &FactSource<Self>, progress: impl Fn(&str)) -> Result<Facts> {
        source.program.0.collect(source, Limits::DEFAULT, progress)
    }
}
