//! The commands that a build tool wrote for the compiler: a `compile_commands.json`.
//!
//! The build of the author knows the folders of the headers, the macros, and the standard of each file.
//! The database has the paths of the author, and Semilla gives them the paths of the copy. An option can
//! load a library into the compiler, so only the options of an allow list stay.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};
use std::sync::LazyLock;
use std::time::SystemTime;

use anyhow::{Context, Result};
use regex::{Captures, Regex};
use semilla_tools::setup::Root;
use serde::Deserialize;
use sha2::{Digest, Sha256};

use super::super::build::{Build, Origin};
use super::commands::Commands;
use super::headers::Headers;

/// The options with a folder of headers.
const FOLDERS: [&str; 4] = ["-iquote", "-isystem", "-idirafter", "-I"];

/// The options with a macro.
const MACROS: [&str; 2] = ["-D", "-U"];

/// A word of a command. A part of it can be in quotes.
static WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?s)(?:[^\s"'\\]|\\.|"(?:[^"\\]|\\.)*"|'[^']*')+"#).expect("a correct pattern"));

/// A part of a word with a sign that the shell removes.
static QUOTED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?s)\\(.)|"((?:[^"\\]|\\.)*)"|'([^']*)'"#).expect("a correct pattern"));

/// A sign after a `\` in double quotes.
static ESCAPED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"\\(["\\$`])"#).expect("a correct pattern"));

/// One command of the database.
#[derive(Deserialize)]
struct Entry {
    directory: PathBuf,
    file: PathBuf,
    command: Option<String>,
    arguments: Option<Vec<String>>,
}

/// An option of the allow list.
enum Choice<'e> {
    Folder(&'static str, &'e str),
    /// A macro or the standard: a text with no path.
    Plain(String),
}

/// The database of a project, and the folders of its paths.
pub(super) struct Database<'p> {
    origin: Origin<'p>,
    entries: Vec<Entry>,
    /// The paths of the folders of the trees.
    known: BTreeSet<PathBuf>,
}

impl<'p> Database<'p> {
    /// Reads the newest database of the author: at the top of the project, or in a folder there. A
    /// database that is a file of a tree is not from the build of the author.
    pub(super) fn read(origin: Origin<'p>) -> Result<Option<Database<'p>>> {
        let folders = std::fs::read_dir(origin.author).into_iter().flatten().flatten();
        let folders = folders.map(|entry| entry.path()).filter(|path| path.is_dir());
        let files = std::iter::once(origin.author.to_path_buf())
            .chain(folders)
            .map(|folder| folder.join(Commands::FILE));
        let is_own = |file: &PathBuf| {
            let path = file.strip_prefix(origin.author).unwrap_or(file);
            file.is_file() && !origin.trees.iter().any(|tree| tree.join(path).exists())
        };
        let time = |file: &PathBuf| file.metadata().and_then(|data| data.modified()).unwrap_or(SystemTime::UNIX_EPOCH);
        let Some(file) = files.filter(is_own).max_by_key(time) else {
            return Ok(None);
        };
        let context = || format!("cannot read {}", file.display());
        let entries = serde_json::from_str(&std::fs::read_to_string(&file).with_context(context)?).with_context(context)?;
        let mut known = BTreeSet::new();
        origin.trees.iter().for_each(|tree| Database::add_folders(tree, tree, &mut known));
        Ok(Some(Database { origin, entries, known }))
    }

    fn add_folders(tree: &Path, folder: &Path, known: &mut BTreeSet<PathBuf>) {
        known.extend(folder.strip_prefix(tree).map(Path::to_path_buf));
        let folders = std::fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path());
        folders
            .filter(|path| path.is_dir())
            .for_each(|path| Database::add_folders(tree, &path, known));
    }

    pub(super) fn build(&self) -> Result<Build> {
        let mut folders = BTreeMap::new();
        let options = self.entries.iter().rev().filter_map(|entry| {
            let path = self.in_tree(&entry.path(&entry.file))?.to_str()?.to_string();
            let words = entry.words();
            let options = Entry::choices(&words)
                .into_iter()
                .filter_map(|choice| self.option(entry, choice, &mut folders));
            Some((path, options.flatten().collect()))
        });
        let options: BTreeMap<String, Vec<String>> = options.collect();
        let mut digest = Sha256::new();
        digest.update(serde_json::to_vec(&options)?);
        folders.keys().try_for_each(|folder| Headers::add(folder, &mut digest))?;
        Ok(Build {
            options,
            folders: folders.into_iter().map(|(folder, shown)| Root { folder, shown, grows: false }).collect(),
            digest: format!("{:x}", digest.finalize()),
        })
    }

    /// The words of an option in the copy. A folder that is not there gives none.
    fn option(&self, entry: &Entry, choice: Choice<'_>, folders: &mut BTreeMap<PathBuf, String>) -> Option<Vec<String>> {
        let (name, folder) = match choice {
            Choice::Plain(text) => return Some(vec![text]),
            Choice::Folder(name, folder) => (name, entry.path(Path::new(folder))),
        };
        let inside = folder.strip_prefix(self.origin.author).ok();
        if let Some(path) = inside.filter(|path| self.known.contains(*path)) {
            let path = path.to_str()?;
            return Some(vec![name.to_string(), if path.is_empty() { "." } else { path }.to_string()]);
        }
        if !folder.is_dir() {
            return None;
        }
        let shown = match inside {
            Some(path) => format!("/generated/{}", path.to_str()?),
            None => Database::outside(&folder, std::env::home_dir().as_deref())?,
        };
        let words = vec![name.to_string(), folder.to_str()?.to_string()];
        if !Headers::has(&folder) {
            folders.insert(folder, shown);
        }
        Some(words)
    }

    /// The name of a folder that is not in the project. A page can go to a different person, so it does not
    /// show the home folder, which has the name of the author.
    fn outside(folder: &Path, home: Option<&Path>) -> Option<String> {
        let rest = home.and_then(|home| folder.strip_prefix(home).ok());
        Some(
            Path::new("/")
                .join(rest.map_or_else(|| folder.to_path_buf(), |rest| Path::new("~").join(rest)))
                .to_str()?
                .to_string(),
        )
    }

    fn in_tree<'f>(&self, file: &'f Path) -> Option<&'f Path> {
        file.strip_prefix(self.origin.author).ok()
    }
}

impl Entry {
    /// A path of the command as a full path, with no `..` in it.
    fn path(&self, path: &Path) -> PathBuf {
        let full = self.directory.join(path);
        full.components().fold(PathBuf::new(), |mut all, part| {
            match part {
                Component::CurDir => {}
                Component::ParentDir => {
                    all.pop();
                }
                part => all.push(part),
            }
            all
        })
    }

    fn words(&self) -> Vec<String> {
        let command = self.command.as_deref().unwrap_or_default();
        let words = || WORD.find_iter(command).map(|word| Entry::plain(word.as_str())).collect();
        self.arguments.clone().unwrap_or_else(words)
    }

    /// A word with no sign of the shell.
    fn plain(word: &str) -> String {
        let plain = |found: &Captures<'_>| {
            let part = |number: usize| found.get(number).map(|part| part.as_str());
            let double = part(2).map(|text| ESCAPED.replace_all(text, "$1").into_owned());
            double.or(part(1).or(part(3)).map(str::to_string)).unwrap_or_default()
        };
        QUOTED.replace_all(word, plain).into_owned()
    }

    /// The options of the allow list. The value of an option is in its word or in the next one.
    fn choices(words: &[String]) -> Vec<Choice<'_>> {
        let next = |at: usize| words.get(at + 1).map(String::as_str);
        let value = |at: usize, names: &[&'static str]| {
            let (name, value) = names.iter().find_map(|name| Some((*name, words[at].strip_prefix(name)?)))?;
            Some((name, Some(value).filter(|value| !value.is_empty()).or_else(|| next(at))?))
        };
        let choice = |at: usize| {
            let folder = value(at, &FOLDERS).map(|(name, folder)| Choice::Folder(name, folder));
            let text = || value(at, &MACROS).map(|(name, text)| Choice::Plain(format!("{name}{text}")));
            let standard = || words[at].starts_with("-std=").then(|| Choice::Plain(words[at].clone()));
            folder.or_else(text).or_else(standard)
        };
        (0..words.len()).filter_map(choice).collect()
    }
}

#[cfg(test)]
mod tests;
