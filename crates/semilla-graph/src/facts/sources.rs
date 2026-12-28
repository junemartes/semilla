//! The files that the answers of a server name.

use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use semilla_syntax::rs::TextRange;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use super::hover::Hover;
use super::packages::Packages;
use super::server::{Character, Position, Question, Server};
use super::text::{Text, in_name, plain_name};
use super::tool::Tool;
use super::{Meaning, Name, Place};

/// The address of a file in the form of the protocol.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Uri(String);

impl Uri {
    const START: &str = "file://";

    /// Each byte that is not a letter, a number, or one of `/-._~` has the form `%2F`.
    pub(super) fn of(path: &Path) -> Uri {
        let plain = |byte: u8| byte.is_ascii_alphanumeric() || b"/-._~".contains(&byte);
        let part = |byte: &u8| {
            if plain(*byte) {
                char::from(*byte).to_string()
            } else {
                format!("%{byte:02X}")
            }
        };
        let path: String = path.as_os_str().as_encoded_bytes().iter().map(part).collect();
        Uri(format!("{}{path}", Uri::START))
    }

    /// The path of the file, or `None` for an address of an other form.
    pub(super) fn path(&self) -> Option<String> {
        let mut parts = self.0.strip_prefix(Uri::START)?.split('%');
        let first = parts.next()?.as_bytes().to_vec();
        let bytes = parts.try_fold(first, |mut path, part| {
            let (code, rest) = part.split_at_checked(2)?;
            path.push(u8::from_str_radix(code, 16).ok()?);
            path.extend(rest.as_bytes());
            Some(path)
        })?;
        String::from_utf8(bytes).ok()
    }
}

/// One definition in an answer. A server gives the names of a link or the names of a location.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Link {
    #[serde(alias = "uri")]
    target_uri: Uri,
    #[serde(alias = "range")]
    target_selection_range: Range,
}

#[derive(Clone, Copy, Debug, Deserialize)]
struct Range {
    start: Character,
    end: Character,
}

/// The place of a definition, and the name in the text there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Target {
    pub(super) place: Place,
    pub(super) name: String,
    /// True for a module: its definition is a whole file. A server gives the start of the file, or
    /// all its text.
    pub(super) is_file: bool,
}

/// One identifier in a text. The order is the order of the text.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Word {
    /// The place of the name, after its `r#`.
    pub(super) place: Place,
    pub(super) name: String,
    /// The columns of the full identifier.
    first: u32,
    last: u32,
}

impl Word {
    /// The identifier at a range of the file `path`.
    pub(super) fn of(path: &str, text: &Text, range: TextRange) -> Word {
        let at = text.point(range.start().into());
        let (skipped, name) = plain_name(&text.text[range]);
        let mut place = at.of(path);
        place.column += skipped;
        Word {
            place,
            name: name.to_string(),
            first: at.column,
            last: at.column + u32::from(range.len()),
        }
    }

    /// The first definition with the name of the identifier.
    pub(super) fn definition<'a>(&self, targets: &'a [Target]) -> Option<&'a Target> {
        targets.iter().find(|target| target.name == self.name)
    }

    pub(super) fn to_name(&self, meaning: Meaning, definition: bool) -> Name {
        Name {
            line: self.place.line,
            first: self.first,
            last: self.last,
            meaning,
            definition,
        }
    }
}

/// A folder with the files of a library. The facts name it `shown`, so that they do not depend on
/// the place of the folder on the computer.
#[derive(Clone, Debug)]
pub(super) struct Root {
    pub(super) folder: PathBuf,
    /// An absolute path, as each path of a library.
    pub(super) shown: &'static str,
}

/// The libraries of a tree.
#[derive(Clone, Debug, Default)]
pub(super) struct Libraries {
    /// The libraries of the server itself. It can write a file there when an answer leads to it.
    pub(super) own: Vec<Root>,
    /// The packages of the project. Their folders can be in the folder of the tree.
    pub(super) packages: Packages,
}

impl Libraries {
    /// The place of a library file on the computer.
    fn file(&self, path: &str) -> Option<PathBuf> {
        let own = |root: &Root| Some(root.folder.join(Path::new(path).strip_prefix(root.shown).ok()?));
        self.own.iter().find_map(own).or_else(|| self.packages.file(path))
    }

    /// The path in the facts of a file of the computer.
    fn path(&self, full: &Path) -> Option<String> {
        let own = |root: &Root| Some(format!("{}/{}", root.shown, full.strip_prefix(&root.folder).ok()?.to_str()?));
        self.own.iter().find_map(own).or_else(|| self.packages.path(full))
    }
}

/// The texts of the project and of the libraries. A path in the tree is relative to it.
#[derive(Debug)]
pub(super) struct Sources {
    tree: PathBuf,
    libraries: Libraries,
    texts: HashMap<String, Text>,
}

impl Sources {
    /// The place of a file on the computer.
    pub(super) fn file(&self, path: &str) -> PathBuf {
        self.libraries.file(path).unwrap_or_else(|| self.tree.join(path))
    }

    /// The count of the files in the libraries of the server.
    fn library_size(&self) -> usize {
        self.libraries.own.iter().map(|root| Sources::size(&root.folder)).sum()
    }

    /// The count of the files in a folder. A folder that is not there has none.
    fn size(folder: &Path) -> usize {
        let entries = std::fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path());
        entries.map(|path| if path.is_dir() { Sources::size(&path) } else { 1 }).sum()
    }

    /// The path in the facts of a file of the computer.
    fn path(&self, full: &str) -> String {
        let in_tree = || Some(Path::new(full).strip_prefix(&self.tree).ok()?.to_str()?.to_string());
        let found = self.libraries.path(Path::new(full)).or_else(in_tree);
        found.unwrap_or_else(|| full.to_string())
    }

    /// The text of a file. The first call reads the file.
    pub(super) fn text(&mut self, path: &str) -> Result<&Text> {
        let file = self.file(path);
        match self.texts.entry(path.to_string()) {
            Entry::Occupied(known) => Ok(known.into_mut()),
            Entry::Vacant(new) => Ok(new.insert(Text::read(&file)?)),
        }
    }

    /// A question about the name at a place.
    fn question<T: Tool>(&mut self, place: &Place) -> Result<Question> {
        let at = self.text(&place.path)?.written_point(place.into(), T::COLUMNS);
        Ok(Question {
            file: Uri::of(&self.file(&place.path)),
            position: Position::At(at.into()),
        })
    }

    /// The place that a link names.
    fn target<T: Tool>(&mut self, link: &Link) -> Result<Target> {
        let full = link.target_uri.path();
        let full = full.with_context(|| format!("{} names a file with an unknown address", T::NAME))?;
        let path = self.path(&full);
        let Range { start, end } = link.target_selection_range;
        let text = self.text(&path)?;
        let at = text.read_point(start.into(), T::COLUMNS);
        let is_all = text.after(at) == Some(&text.text) && text.after(text.read_point(end.into(), T::COLUMNS)) == Some("");
        let rest = text
            .after(at)
            .with_context(|| format!("{} names a place that {full} does not have", T::NAME))?;
        let (skipped, plain) = plain_name(rest);
        let mut place = at.of(&path);
        place.column += skipped;
        Ok(Target {
            place,
            name: plain.split(|letter| !in_name(letter)).next().unwrap_or_default().to_string(),
            is_file: is_all || start == end,
        })
    }
}

/// The questions about the names at places of the new tree and of the libraries. The answers have
/// the order of the places.
pub(super) struct Questions<'a, T> {
    pub(super) server: &'a mut Server<T>,
    pub(super) sources: Sources,
    /// The library files that are open.
    open: HashSet<String>,
}

impl<'a, T: Tool> Questions<'a, T> {
    /// The questions about a tree that the server has.
    pub(super) fn new(server: &'a mut Server<T>, tree: &Path, libraries: Libraries) -> Questions<'a, T> {
        let sources = Sources {
            tree: tree.to_path_buf(),
            libraries,
            texts: HashMap::new(),
        };
        Questions {
            server,
            sources,
            open: HashSet::new(),
        }
    }

    /// The definitions of the name at each place.
    pub(super) fn definitions<'p>(&mut self, places: impl Iterator<Item = &'p Place>) -> Result<Vec<Vec<Target>>> {
        self.targets("definition", places)
    }

    /// The definitions of the types of the variable at each place.
    pub(super) fn type_definitions<'p>(&mut self, places: impl Iterator<Item = &'p Place>) -> Result<Vec<Vec<Target>>> {
        self.targets("typeDefinition", places)
    }

    /// The text about the name at each place.
    pub(super) fn hovers<'p>(&mut self, places: impl Iterator<Item = &'p Place>) -> Result<Vec<Option<Hover>>> {
        self.ask("hover", places)
    }

    fn targets<'p>(&mut self, method: &str, places: impl Iterator<Item = &'p Place>) -> Result<Vec<Vec<Target>>> {
        let places: Vec<&Place> = places.collect();
        let answers = self.links(method, &places)?;
        let targets = |links: &Option<Vec<Link>>| links.iter().flatten().map(|link| self.sources.target::<T>(link)).collect();
        answers.iter().map(targets).collect()
    }

    /// The links of each place. A server can write a library file when the first answer leads to it.
    /// Other answers of that moment can have no link to the file. So the answers count only when no
    /// file is new, and the collector asks again until then.
    fn links(&mut self, method: &str, places: &[&Place]) -> Result<Vec<Option<Vec<Link>>>> {
        let before = self.sources.library_size();
        let answers = self.ask(method, places.iter().copied())?;
        if self.sources.library_size() == before {
            Ok(answers)
        } else {
            self.links(method, places)
        }
    }

    /// Opens the library files of some places, for a server that needs it.
    fn open(&mut self, places: &[&Place]) -> Result<()> {
        let Some(language) = T::LIBRARY else {
            return Ok(());
        };
        let library = places.iter().filter(|place| place.in_library());
        let new = library.filter(|place| self.open.insert(place.path.clone()));
        new.into_iter().try_for_each(|place| {
            let file = Uri::of(&self.sources.file(&place.path));
            self.server.open(&file, language, &self.sources.text(&place.path)?.text)
        })
    }

    fn ask<'p, A: DeserializeOwned>(&mut self, method: &str, places: impl Iterator<Item = &'p Place>) -> Result<Vec<Option<A>>> {
        let places: Vec<&Place> = places.collect();
        self.open(&places)?;
        let places = places.into_iter();
        let questions = places.map(|place| self.sources.question::<T>(place)).collect::<Result<Vec<_>>>()?;
        self.server.ask(method, &questions)
    }
}
