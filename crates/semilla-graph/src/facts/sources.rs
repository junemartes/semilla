//! The files that the answers of rust-analyzer name.

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use super::Place;
use super::hover::Hover;
use super::server::{Character, Position, Question, Server};
use super::text::{Point, Text, in_name};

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

/// The texts of the project and of the libraries. A path in the tree is relative to it.
#[derive(Debug)]
pub(super) struct Sources {
    tree: PathBuf,
    texts: HashMap<String, Text>,
}

impl Sources {
    pub(super) fn new(tree: &Path) -> Sources {
        Sources {
            tree: tree.to_path_buf(),
            texts: HashMap::new(),
        }
    }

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

    /// The place that a link names. A raw name starts after its `r#`.
    fn target(&mut self, link: &Link) -> Result<Target> {
        let full = link.target_uri.path().context("rust-analyzer names a file with an unknown address")?;
        let path = Path::new(&full).strip_prefix(&self.tree).ok().and_then(Path::to_str).unwrap_or(&full);
        let at = Point::from(link.target_selection_range.start);
        let rest = self.text(path)?.after(at);
        let rest = rest.with_context(|| format!("rust-analyzer names a place that {full} does not have"))?;
        let plain = rest.strip_prefix("r#").unwrap_or(rest);
        let mut place = at.of(path);
        // The two bytes of `r#` are in the text, so the column has this next number.
        place.column += if plain.len() < rest.len() { 2 } else { 0 };
        let name = plain.split(|letter| !in_name(letter)).next().unwrap_or_default().to_string();
        Ok(Target { place, name })
    }
}

/// The questions about the names at places of the new tree and of the libraries. The answers have
/// the order of the places.
pub(super) struct Questions<'a> {
    pub(super) server: &'a mut Server,
    pub(super) sources: Sources,
}

impl Questions<'_> {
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
