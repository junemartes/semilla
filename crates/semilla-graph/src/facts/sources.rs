//! The files that the answers of a server name.

use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use semilla_syntax::rs::TextRange;
use semilla_tools::setup::Root;
use serde::de::{DeserializeOwned, IgnoredAny};
use serde::{Deserialize, Serialize};

use super::described::Checkout;
use super::hover::Hover;
use super::packages::Packages;
use super::server::{Character, Document, Position, Question, Server};
use super::text::{Point, Text, in_name, plain_name};
use super::tool::{Opens, Tool};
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

impl Link {
    /// True for a link to the start of a library file that only the server has.
    fn is_vague<T: Tool>(&self) -> bool {
        T::library_path(&self.target_uri.0).is_some() && Point::from(self.target_selection_range.start) == Point { line: 0, column: 0 }
    }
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
    /// The symbol, when the server gives it (see [`Tool::SYMBOLS`]). The place is then the definition,
    /// or the declaration when the server knows no definition.
    pub(super) shared: Option<Shared>,
}

/// An item that can have a declaration and a definition in different files.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Shared {
    /// The identity of the item for the compiler. Two programs of the project can each have an item with
    /// the same one.
    id: String,
    /// The file that has the item for itself, or `None` for an item of the full project.
    file: Option<String>,
    /// True when the server knows the definition, and not only a declaration.
    is_defined: bool,
    /// The end of its symbol text by the compiler, or `None` for a variable of a function.
    pub(super) end: Option<String>,
    pub(super) declaration: Place,
}

impl Shared {
    /// The text that identifies the item in the project.
    pub(super) fn key(&self) -> String {
        self.file.as_ref().map_or_else(|| self.id.clone(), |file| format!("{file} {}", self.id))
    }
}

impl Target {
    /// Joins a declaration in a source file with the definition in a different source file. When two
    /// files have a definition, each of them can be a program of its own, so the declaration stays alone.
    pub(super) fn join<'t>(all: impl Iterator<Item = &'t mut Target>) {
        let (defined, open): (Vec<_>, Vec<_>) = all
            .filter_map(|Target { place, shared, .. }| Some((place, shared.as_mut().filter(|shared| shared.file.is_some())?)))
            .partition(|(_, shared)| shared.is_defined);
        let mut bodies: HashMap<&str, BTreeSet<(&Option<String>, &Place)>> = HashMap::new();
        for (place, shared) in &defined {
            bodies.entry(&shared.id).or_default().insert((&shared.file, place));
        }
        for (place, shared) in open {
            let known = bodies.get(shared.id.as_str()).filter(|known| known.len() == 1);
            if let Some((file, body)) = known.and_then(BTreeSet::first) {
                shared.file.clone_from(file);
                place.clone_from(body);
            }
        }
    }
}

/// An answer to a question of [`Tool::SYMBOLS`]. A macro has no places, and a type with no name has
/// only places.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Details {
    name: Option<String>,
    /// The identity in the form of the compiler.
    usr: Option<String>,
    /// The digest of the identity.
    id: Option<String>,
    declaration_range: Option<Link>,
    definition_range: Option<Link>,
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

/// The libraries of a tree.
#[derive(Clone, Debug, Default)]
pub(super) struct Libraries {
    /// The libraries of the server itself.
    pub(super) own: Vec<Root>,
    /// The packages of the project. Their folders can be in the folder of the tree.
    pub(super) packages: Packages,
    /// The files whose text only the server gives, with their address (see [`Tool::CONTENTS`]). The
    /// collector writes each text to the first folder of `own`.
    pub(super) addresses: HashMap<String, Uri>,
}

impl Libraries {
    /// The place of a library file on the computer.
    fn file(&self, path: &str) -> Option<PathBuf> {
        let own = |root: &Root| Some(root.folder.join(Path::new(path).strip_prefix(&root.shown).ok()?));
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
    pub(super) fn new(tree: &Path, libraries: Libraries) -> Sources {
        Sources {
            tree: tree.to_path_buf(),
            libraries,
            texts: HashMap::new(),
        }
    }

    /// The place of a file on the computer.
    pub(super) fn file(&self, path: &str) -> PathBuf {
        self.libraries.file(path).unwrap_or_else(|| self.tree.join(path))
    }

    /// The count of the files in the library folders where the server writes.
    fn library_size(&self) -> usize {
        let roots = self.libraries.own.iter().filter(|root| root.grows);
        roots.map(|root| Sources::size(&root.folder)).sum()
    }

    /// The count of the files in a folder. A folder that is not there has none.
    fn size(folder: &Path) -> usize {
        let entries = std::fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path());
        entries.map(|path| if path.is_dir() { Sources::size(&path) } else { 1 }).sum()
    }

    /// The address of a file for the server.
    fn address(&self, path: &str) -> Uri {
        let known = self.libraries.addresses.get(path).cloned();
        known.unwrap_or_else(|| Uri::of(&self.file(path)))
    }

    /// The files that only the server has, with their address.
    pub(super) fn addresses(self) -> HashMap<String, Uri> {
        self.libraries.addresses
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
            file: Document {
                uri: self.address(&place.path),
            },
            position: Position::At(at.into()),
        })
    }

    /// The place that a link names.
    fn target<T: Tool>(&mut self, link: &Link) -> Result<Target> {
        let uri = &link.target_uri;
        let path = uri.path().map(|full| self.path(&full)).or_else(|| T::library_path(&uri.0));
        let path = path.with_context(|| format!("{} names a file with the unknown address {}", T::NAME, uri.0))?;
        let Range { start, end } = link.target_selection_range;
        let text = self.text(&path)?;
        let at = text.read_point(start.into(), T::COLUMNS);
        let is_all = text.after(at) == Some(&text.text) && text.after(text.read_point(end.into(), T::COLUMNS)) == Some("");
        let rest = text
            .after(at)
            .with_context(|| format!("{} names a place that {path} does not have", T::NAME))?;
        let (skipped, plain) = plain_name(rest);
        let mut place = at.of(&path);
        place.column += skipped;
        Ok(Target {
            place,
            name: plain.split(|letter| !in_name(letter)).next().unwrap_or_default().to_string(),
            is_file: is_all || start == end,
            shared: None,
        })
    }

    fn items<T: Tool>(&mut self, answer: &[Details]) -> Result<Vec<Target>> {
        answer.iter().filter_map(|details| self.item::<T>(details).transpose()).collect()
    }

    /// The item of an answer, or `None` for a macro.
    fn item<T: Tool>(&mut self, details: &Details) -> Result<Option<Target>> {
        let Some(link) = &details.declaration_range else {
            return Ok(None);
        };
        let declaration = self.target::<T>(link)?;
        let definition = details.definition_range.as_ref().map(|link| self.target::<T>(link)).transpose()?;
        let name = details.name.clone().unwrap_or_default();
        let shared = details.usr.as_ref().zip(details.id.as_ref()).map(|(usr, id)| {
            let path = &declaration.place.path;
            Shared {
                id: id.clone(),
                file: (!T::is_shared(usr, path)).then(|| path.clone()),
                is_defined: details.definition_range.is_some(),
                end: T::symbol_text(usr, &name),
                declaration: declaration.place.clone(),
            }
        });
        Ok(Some(Target {
            place: definition.unwrap_or(declaration).place,
            name,
            is_file: false,
            shared,
        }))
    }
}

/// The questions about the names at places of the new tree and of the libraries. The answers have
/// the order of the places.
pub(super) struct Questions<'a, T> {
    pub(super) server: &'a mut Server<T>,
    pub(super) sources: Sources,
    /// The files that are open because of a question.
    open: BTreeSet<String>,
    /// The names that had a question, for a server with library files of its own.
    names: BTreeSet<String>,
}

impl<'a, T: Tool> Questions<'a, T> {
    /// How often a question with a vague answer goes to the server again.
    const REPEATS: usize = 4;

    const DEFINITION: &'static str = "textDocument/definition";

    /// The questions about a tree that the server has.
    pub(super) fn new(server: &'a mut Server<T>, tree: &Path, libraries: Libraries) -> Questions<'a, T> {
        Questions {
            server,
            sources: Sources::new(tree, libraries),
            open: BTreeSet::new(),
            names: BTreeSet::new(),
        }
    }

    /// The definitions of the name at each place.
    pub(super) fn definitions<'p>(&mut self, places: impl Iterator<Item = &'p Place>) -> Result<Vec<Vec<Target>>> {
        match T::SYMBOLS {
            None => self.targets(Self::DEFINITION, places),
            Some(method) => self.items(method, &places.collect::<Vec<_>>()),
        }
    }

    /// The items at each place. The answer about a macro has no place, and there is none about the
    /// name of an included file. So these words get a question about the definition. For a word that
    /// it does not know, a server can then find a different word that looks the same. So that answer
    /// counts only when it is a file.
    fn items(&mut self, method: &str, places: &[&Place]) -> Result<Vec<Vec<Target>>> {
        let answers: Vec<Option<Vec<Details>>> = self.ask(method, places.iter().copied())?;
        let answers = answers.into_iter().map(Option::unwrap_or_default);
        let answers: Vec<Vec<Details>> = answers.collect();
        let items = answers.iter().map(|answer| self.sources.items::<T>(answer));
        let mut items = items.collect::<Result<Vec<Vec<Target>>>>()?;

        let has_place = |answer: &[Details]| !answer.is_empty() && answer.iter().all(|details| details.declaration_range.is_some());
        let open: Vec<usize> = (0..places.len()).filter(|at| !has_place(&answers[*at])).collect();
        let targets = self.targets(Self::DEFINITION, open.iter().map(|at| places[*at]))?;
        open.into_iter().zip(targets).for_each(|(at, mut targets)| {
            targets.retain(|target| target.is_file || !answers[at].is_empty());
            items[at] = targets;
        });
        Ok(items)
    }

    /// The definitions of the types of the variable at each place.
    pub(super) fn type_definitions<'p>(&mut self, places: impl Iterator<Item = &'p Place>) -> Result<Vec<Vec<Target>>> {
        self.targets("textDocument/typeDefinition", places)
    }

    /// The text about the name at each place.
    pub(super) fn hovers<'p>(&mut self, places: impl Iterator<Item = &'p Place>) -> Result<Vec<Option<Hover>>> {
        self.ask("textDocument/hover", places)
    }

    fn targets<'p>(&mut self, method: &str, places: impl Iterator<Item = &'p Place>) -> Result<Vec<Vec<Target>>> {
        let places: Vec<&Place> = places.collect();
        let answers = self.links(method, &places)?;
        self.get_texts(answers.iter().flatten().flatten())?;
        let targets = |links: &Option<Vec<Link>>| links.iter().flatten().map(|link| self.sources.target::<T>(link)).collect();
        answers.iter().map(targets).collect()
    }

    /// The links of each place. A server can write a library file when the first answer leads to it.
    /// Other answers of that moment can have no link to the file. So the answers count only when no
    /// file is new, and the collector asks again until then.
    fn links(&mut self, method: &str, places: &[&Place]) -> Result<Vec<Option<Vec<Link>>>> {
        let before = self.sources.library_size();
        let answers: Vec<Option<Vec<Link>>> = self.ask(method, places.iter().copied())?;
        if self.sources.library_size() != before {
            return self.links(method, places);
        }
        (0..Questions::<T>::REPEATS).try_fold(answers, |answers, _| self.repeat(method, places, answers))
    }

    /// The answers, with a new answer in the place of each vague one. A server can have the text of
    /// a library file and not yet the places in it. It has them when it gets the question again.
    fn repeat(&mut self, method: &str, places: &[&Place], mut answers: Vec<Option<Vec<Link>>>) -> Result<Vec<Option<Vec<Link>>>> {
        let vague = |at: &usize| answers[*at].iter().flatten().any(Link::is_vague::<T>);
        let vague: Vec<usize> = (0..answers.len()).filter(vague).collect();
        let new = self.ask(method, vague.iter().map(|at| places[*at]))?;
        vague.into_iter().zip(new).for_each(|(at, links)| answers[at] = links);
        Ok(answers)
    }

    /// Gets the text of each library file that is not a file of the computer.
    fn get_texts<'l>(&mut self, links: impl Iterator<Item = &'l Link>) -> Result<()> {
        let Some(method) = T::CONTENTS else {
            return Ok(());
        };
        let files = links.filter_map(|link| Some((T::library_path(&link.target_uri.0)?, link.target_uri.clone())));
        let known = &mut self.sources.libraries.addresses;
        let new: BTreeMap<String, Uri> = files.filter(|(path, _)| !known.contains_key(path)).collect();
        let questions: Vec<Document> = new.values().map(|uri| Document { uri: uri.clone() }).collect();
        let texts = self.server.ask::<_, String>(method, &questions)?;
        known.extend(new.clone());
        new.keys()
            .zip(texts)
            .try_for_each(|(path, text)| Checkout::write_file(&self.sources.file(path), &text.unwrap_or_default()))
    }

    /// Asks one question about each new name and about each new library file that only the server has,
    /// one after the other. Two first questions about such a file at the same time can leave it with
    /// wrong places until the server ends. A place does not say which file its name leads to, but two
    /// places with one name most often lead to one file.
    fn warm(&mut self, places: &[&Place]) -> Result<()> {
        if T::CONTENTS.is_none() {
            return Ok(());
        }
        places.iter().try_for_each(|place| {
            if self.is_new(place)? {
                let question = self.sources.question::<T>(place)?;
                self.server.ask::<_, IgnoredAny>(Self::DEFINITION, &[question])?;
            }
            Ok(())
        })
    }

    /// True for the first place with its name, and for the first place in a library file.
    fn is_new(&mut self, place: &Place) -> Result<bool> {
        let is_library = self.sources.libraries.addresses.contains_key(&place.path);
        let is_new_file = is_library && self.open.insert(place.path.clone());
        let rest = self.sources.text(&place.path)?.after(place.into()).unwrap_or_default();
        let name = rest.split(|letter| !in_name(letter)).next().unwrap_or_default();
        Ok(self.names.insert(name.to_string()) || is_new_file)
    }

    /// Opens the files of some places, for a server that needs it. The files that are open with no
    /// question close when the server has too many of them.
    fn open(&mut self, places: &[&Place]) -> Result<()> {
        let Some(language) = T::LIBRARY else {
            return Ok(());
        };
        let needs = |place: &&&Place| matches!(T::OPENS, Opens::Few(_)) || place.in_library();
        let wanted: BTreeSet<String> = places.iter().filter(needs).map(|place| place.path.clone()).collect();
        let new: Vec<&String> = wanted.iter().filter(|path| !self.open.contains(*path)).collect();
        let extra = (self.open.len() + new.len()).saturating_sub(T::OPENS.count());
        let old: Vec<String> = self.open.difference(&wanted).take(extra).cloned().collect();
        old.iter().try_for_each(|path| {
            self.open.remove(path);
            self.server.close(&Uri::of(&self.sources.file(path)))
        })?;
        new.into_iter().try_for_each(|path| {
            let file = Uri::of(&self.sources.file(path));
            self.server.open(&file, language, &self.sources.text(path)?.text)
        })?;
        self.open.extend(wanted);
        Ok(())
    }

    /// The answers about some places. No more files than [`Opens::count`] get a question at the same
    /// time.
    fn ask<'p, A: DeserializeOwned>(&mut self, method: &str, places: impl Iterator<Item = &'p Place>) -> Result<Vec<Option<A>>> {
        let places: Vec<&Place> = places.collect();
        let mut order: Vec<usize> = (0..places.len()).collect();
        order.sort_by_key(|at| &places[*at].path);
        let files: Vec<&[usize]> = order.chunk_by(|one, other| places[*one].path == places[*other].path).collect();
        let mut answers: Vec<Option<A>> = places.iter().map(|_| None).collect();
        files.chunks(T::OPENS.count()).try_for_each(|files| {
            let numbers = files.concat();
            let round: Vec<&Place> = numbers.iter().map(|at| places[*at]).collect();
            let new = self.ask_round(method, &round)?;
            numbers.into_iter().zip(new).for_each(|(at, answer)| answers[at] = answer);
            anyhow::Ok(())
        })?;
        Ok(answers)
    }

    fn ask_round<A: DeserializeOwned>(&mut self, method: &str, places: &[&Place]) -> Result<Vec<Option<A>>> {
        self.open(places)?;
        self.warm(places)?;
        let questions = places.iter().map(|place| self.sources.question::<T>(place));
        let questions = questions.collect::<Result<Vec<_>>>()?;
        self.server.ask(method, &questions)
    }
}
