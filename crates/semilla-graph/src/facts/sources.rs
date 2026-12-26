//! The files that the answers of rust-analyzer name.

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use semilla_syntax::rs::TextRange;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use super::hover::Hover;
use super::server::{Character, Position, Question, Server};
use super::text::{Point, Text, in_name, plain_name};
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

/// One definition in an answer.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Link {
    target_uri: Uri,
    target_selection_range: Range,
}

#[derive(Clone, Copy, Debug, Deserialize)]
struct Range {
    start: Character,
}

/// The place of a definition, and the name in the text there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Target {
    pub(super) place: Place,
    pub(super) name: String,
}

/// One identifier in a text. The order is the order of the text.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Word {
    /// The place of the name, after its `r#`.
    pub(super) place: Place,
    name: String,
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

/// The texts of the project and of the libraries. A path in the tree is relative to it.
#[derive(Debug)]
pub(super) struct Sources {
    tree: PathBuf,
    texts: HashMap<String, Text>,
}

impl Sources {
    /// The text of a file. The first call reads the file.
    pub(super) fn text(&mut self, path: &str) -> Result<&Text> {
        match self.texts.entry(path.to_string()) {
            Entry::Occupied(known) => Ok(known.into_mut()),
            Entry::Vacant(new) => Ok(new.insert(Text::read(&self.tree.join(path))?)),
        }
    }

    /// A question about the name at a place.
    fn question(&self, place: &Place) -> Question {
        Question {
            file: Uri::of(&self.tree.join(&place.path)),
            position: Position::At(Point::from(place).into()),
        }
    }

    /// The place that a link names.
    fn target(&mut self, link: &Link) -> Result<Target> {
        let full = link.target_uri.path().context("rust-analyzer names a file with an unknown address")?;
        let path = Path::new(&full).strip_prefix(&self.tree).ok().and_then(Path::to_str).unwrap_or(&full);
        let at = Point::from(link.target_selection_range.start);
        let rest = self.text(path)?.after(at);
        let rest = rest.with_context(|| format!("rust-analyzer names a place that {full} does not have"))?;
        let (skipped, plain) = plain_name(rest);
        let mut place = at.of(path);
        place.column += skipped;
        let name = plain.split(|letter| !in_name(letter)).next().unwrap_or_default().to_string();
        Ok(Target { place, name })
    }
}

/// The questions about the names at places of the new tree and of the libraries. The answers have
/// the order of the places.
pub(super) struct Questions<'a> {
    server: &'a mut Server,
    pub(super) sources: Sources,
}

impl<'a> Questions<'a> {
    /// The questions about a tree that the server has.
    pub(super) fn new(server: &'a mut Server, tree: &Path) -> Questions<'a> {
        let sources = Sources {
            tree: tree.to_path_buf(),
            texts: HashMap::new(),
        };
        Questions { server, sources }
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
        let answers: Vec<Option<Vec<Link>>> = self.ask(method, places)?;
        let targets = |links: &Option<Vec<Link>>| links.iter().flatten().map(|link| self.sources.target(link)).collect();
        answers.iter().map(targets).collect()
    }

    fn ask<'p, A: DeserializeOwned>(&mut self, method: &str, places: impl Iterator<Item = &'p Place>) -> Result<Vec<Option<A>>> {
        let questions: Vec<Question> = places.map(|place| self.sources.question(place)).collect();
        self.server.ask(method, &questions)
    }
}
