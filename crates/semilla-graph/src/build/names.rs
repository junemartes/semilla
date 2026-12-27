//! The definition of each name.

use std::collections::{HashMap, HashSet};

use super::Flows;
use super::library::LibraryMembers;
use super::members::MemberLines;
use super::packages::SourcePath;
use super::project::Project;
use super::row::{Link, Range, Side, Target};
use super::text::SourceText;
use super::trees::Trees;
use crate::facts::{Facts, FileNames, Home, Local, Meaning, Name, Place, Symbol};
use crate::flow::Capture;

/// The names of each line. The lines are in the order in which they came.
#[derive(Default)]
pub(super) struct NameLines<'a> {
    numbers: HashMap<(&'a str, u32), usize>,
    lines: Vec<NameLine<'a>>,
}

pub(super) struct NameLine<'a> {
    pub(super) path: &'a str,
    pub(super) line: u32,
    pub(super) names: Vec<Name>,
}

/// A name with its definition in a member: a field, a variant, or a name with no card. A name
/// that no source text defines is a part too.
pub(super) struct Part<'a> {
    pub(super) name: &'a str,
    pub(super) symbol: u32,
    /// The member with the definition.
    pub(super) home: Option<usize>,
    /// The file and the line of the definition.
    pub(super) place: Option<(&'a str, u32)>,
}

/// The names of the project and their definitions.
pub(super) struct Names<'a> {
    pub(super) facts: &'a Facts,
    pub(super) lines: MemberLines<'a>,
    /// The variables, and the names that a line defines.
    own: NameLines<'a>,
    /// The uses of the items.
    pub(super) uses: NameLines<'a>,
    /// The member of each symbol with a card.
    members: HashMap<u32, usize>,
    /// The symbols with a card, in the order in which they got it.
    pub(super) defined: Vec<u32>,
    pub(super) parts: Vec<Part<'a>>,
    /// The number of the first part whose definition is not in the index of the project.
    pub(super) first_unlisted: usize,
    part_of: HashMap<u32, usize>,
    /// The symbol of the project for a symbol of a crate that a test compiles again.
    twins: HashMap<u32, u32>,
    /// The members of the library. A link to one says so.
    library: Vec<bool>,
}

impl<'a> NameLines<'a> {
    fn add(&mut self, path: &'a str, name: Name) {
        let number = *self.numbers.entry((path, name.line)).or_insert_with(|| {
            self.lines.push(NameLine {
                path,
                line: name.line,
                names: Vec::new(),
            });
            self.lines.len() - 1
        });
        self.lines[number].names.push(name);
    }

    pub(super) fn at(&self, path: &str, line: u32) -> &[Name] {
        self.numbers.get(&(path, line)).map_or(&[], |&number| &self.lines[number].names)
    }

    pub(super) fn iter(&self) -> std::slice::Iter<'_, NameLine<'a>> {
        self.lines.iter()
    }
}

impl FileNames {
    /// The names of some files, one after the other.
    fn all<'a>(files: impl Iterator<Item = (&'a String, &'a FileNames)>) -> impl Iterator<Item = (&'a str, &'a Name)> {
        files.flat_map(|(path, file)| file.names.iter().map(move |name| (path.as_str(), name)))
    }
}

impl<'a> Names<'a> {
    pub(super) fn of(facts: &'a Facts, flows: &'a Flows, project: &Project<'a>, library: &LibraryMembers<'a>) -> Self {
        let mut names = Names {
            facts,
            lines: MemberLines::of(project),
            own: NameLines::default(),
            uses: NameLines::default(),
            members: HashMap::new(),
            defined: Vec::new(),
            parts: Vec::new(),
            first_unlisted: 0,
            part_of: HashMap::new(),
            twins: HashMap::new(),
            library: (0..project.members.len()).map(|member| project.in_library(member)).collect(),
        };
        FileNames::all(facts.files.iter()).for_each(|(path, name)| names.add_definition(path, name));
        let unlisted = names.add_homes(library);
        let library = facts.library.files.iter().map(|(path, file)| (path, &file.names));
        FileNames::all(facts.files.iter())
            .filter(|(_, name)| !name.definition)
            .chain(FileNames::all(library))
            .for_each(|(path, name)| names.add_use(path, name));
        names.add_captures(flows);
        names.add_parts(unlisted);
        names
    }

    pub(super) fn symbol(&self, symbol: u32) -> &'a Symbol {
        &self.facts.symbols[symbol as usize]
    }

    /// The member of a symbol.
    pub(super) fn member(&self, symbol: u32) -> Option<usize> {
        self.members.get(&symbol).copied()
    }

    /// The part of a symbol.
    pub(super) fn part(&self, symbol: u32) -> Option<usize> {
        self.part_of.get(&symbol).copied()
    }

    fn define(&mut self, symbol: u32, member: usize) {
        if self.members.insert(symbol, member).is_none() {
            self.defined.push(symbol);
        }
    }

    /// Adds a variable, or a name in its definition.
    fn add_definition(&mut self, path: &'a str, name: &Name) {
        match name.meaning {
            Meaning::Local(_) => self.own.add(path, name.clone()),
            Meaning::Item(symbol) if name.definition => {
                self.own.add(path, name.clone());
                let member = self.defined_member(path, name.line, &self.symbol(symbol).id);
                if let Some(member) = member.filter(|_| !self.members.contains_key(&symbol)) {
                    self.define(symbol, member);
                }
            }
            Meaning::Item(_) => {}
        }
    }

    /// The member that a name defines. The definition can be on a line above the name, at the
    /// first attribute of the item. A field and a type parameter have no member.
    fn defined_member(&self, path: &str, line: u32, id: &str) -> Option<usize> {
        let name = id.last_word();
        let is_field = || {
            let owner = id.strip_suffix('.').and_then(|id| id.strip_suffix(name));
            owner.is_some_and(|owner| owner.ends_with('#'))
        };
        let named = || if is_field() { None } else { self.lines.named(path, name, line) };
        let descriptor = id.rsplit(['/', ']']).next().unwrap_or_default();
        let has_card = id.ends_with(['#', '.', '!']) && !descriptor.contains('[');
        has_card.then(|| self.lines.with_name_at(path, line).or_else(named)).flatten()
    }

    /// Reads the definitions that the index of the project does not have. Returns the names
    /// with no card.
    fn add_homes(&mut self, library: &LibraryMembers<'a>) -> Vec<Part<'a>> {
        (0..)
            .zip(&self.facts.symbols)
            .filter_map(|(symbol, facts)| self.add_home(library, symbol, &facts.home))
            .collect()
    }

    fn add_home(&mut self, library: &LibraryMembers<'a>, symbol: u32, home: &'a Home) -> Option<Part<'a>> {
        match home {
            Home::Index => None,
            Home::Nowhere { name } => Some(Part {
                name,
                symbol,
                home: None,
                place: None,
            }),
            Home::At { place, name } if place.path.in_library() => {
                self.add_library_home(library, symbol, place, name);
                None
            }
            Home::At { place, name } => self.add_project_home(symbol, place, name),
        }
    }

    fn add_library_home(&mut self, library: &LibraryMembers<'a>, symbol: u32, place: &'a Place, name: &'a str) {
        if let Some(&member) = library.members.get(&(&place.path, place.line, name)) {
            self.define(symbol, member);
        }
        // A name is a part of one line of a file, so its size is small.
        let size = u32::try_from(name.len()).unwrap_or(u32::MAX);
        let definition = Name {
            line: place.line,
            first: place.column,
            last: place.column.saturating_add(size),
            meaning: Meaning::Item(symbol),
            definition: true,
        };
        self.own.add(&place.path, definition);
    }

    /// A place of the project can have a different symbol in the index: then a test compiles the
    /// crate again, and the two symbols are twins.
    fn add_project_home(&mut self, symbol: u32, place: &'a Place, name: &'a str) -> Option<Part<'a>> {
        let twin = self.own.at(&place.path, place.line).iter().find_map(|own| match own.meaning {
            Meaning::Item(twin) if own.definition && own.first == place.column => Some(twin),
            _ => None,
        });
        if let Some(twin) = twin {
            self.twins.insert(symbol, twin);
            return None;
        }
        Some(Part {
            name,
            symbol,
            home: self.lines.around(&place.path, place.line),
            place: Some((&place.path, place.line)),
        })
    }

    /// Adds a use of an item, or a variable of the library.
    fn add_use(&mut self, path: &'a str, name: &Name) {
        match name.meaning {
            Meaning::Item(symbol) => {
                let meaning = Meaning::Item(self.twins.get(&symbol).copied().unwrap_or(symbol));
                self.uses.add(path, Name { meaning, ..name.clone() });
            }
            Meaning::Local(_) if path.in_library() => self.own.add(path, name.clone()),
            Meaning::Local(_) => {}
        }
    }

    /// Adds the variables in the format strings. The index does not have them.
    fn add_captures(&mut self, flows: &'a Flows) {
        let captures = flows
            .new
            .iter()
            .flat_map(|(path, flow)| flow.captures.iter().map(move |one| (path.as_str(), one)));
        for (path, capture) in captures {
            self.add_capture(path, capture);
        }
    }

    fn add_capture(&mut self, path: &'a str, capture: &Capture) {
        let (line, column) = capture.home;
        if let Some(variable) = self.variable(path, line, column) {
            let name = Name {
                line: capture.line,
                first: capture.first,
                last: capture.last,
                meaning: Meaning::Local(variable),
                definition: false,
            };
            self.own.add(path, name);
        }
    }

    /// The variable with its definition at a place.
    fn variable(&self, path: &str, line: u32, column: u32) -> Option<u32> {
        self.own.at(path, line).iter().find_map(|name| match name.meaning {
            Meaning::Local(variable) if name.definition && name.first == column => Some(variable),
            _ => None,
        })
    }

    /// The facts of the variable with its definition at a place.
    pub(super) fn variable_at(&self, path: &str, line: u32, column: u32) -> Option<&'a Local> {
        self.local(path, self.variable(path, line, column)?)
    }

    /// The facts of a variable or of a type parameter of a file.
    pub(super) fn local(&self, path: &str, number: u32) -> Option<&'a Local> {
        let library = || self.facts.library.files.get(path).map(|file| &file.names);
        self.facts.files.get(path).or_else(library)?.locals.get(&number)
    }

    /// A field, a variant, or a different name with its definition inside a member is a part.
    fn add_parts(&mut self, unlisted: Vec<Part<'a>>) {
        let definitions = self.own.iter().flat_map(|line| line.names.iter().map(move |name| (line.path, name)));
        let definitions = definitions
            .filter(|(_, name)| name.definition)
            .filter_map(|(path, name)| match name.meaning {
                Meaning::Item(symbol) => Some((path, name.line, symbol)),
                Meaning::Local(_) => None,
            });
        let parts: Vec<Part<'a>> = definitions
            .filter(|(_, _, symbol)| !self.members.contains_key(symbol) && self.symbol(*symbol).id.ends_with(['.', '#', '!']))
            .filter_map(|(path, line, symbol)| {
                Some(Part {
                    name: self.symbol(symbol).id.last_word(),
                    symbol,
                    home: Some(self.lines.around(path, line)?),
                    place: Some((path, line)),
                })
            })
            .collect();
        let mut seen = HashSet::new();
        self.parts = parts.into_iter().filter(|part| seen.insert(part.symbol)).collect();
        self.first_unlisted = self.parts.len();
        self.parts.extend(unlisted);
        self.part_of = self.parts.iter().enumerate().map(|(number, part)| (part.symbol, number)).collect();
    }

    /// The names of one line of the new tree. A position counts from the first character that
    /// is not white space.
    pub(super) fn links(&self, path: &str, line: u32, text: &str) -> Vec<(Range, Link)> {
        let cut = text.indent();
        let uses = self.uses.at(path, line).iter().map(|name| (name, false));
        let own = self.own.at(path, line).iter().map(|name| (name, name.definition));
        let found = uses.chain(own).filter_map(|(name, definition)| {
            let [first, last] = [name.first, name.last].map(|byte| byte as usize);
            let word = text.as_bytes().get(first..last.min(text.len()))?;
            let target = self.target(name.meaning).filter(|_| !word.trim_ascii().is_empty())?;
            let range = [first, last].map(|byte| text.position(byte).saturating_sub(cut));
            Some((range, Link { target, definition }))
        });
        found.fold(Vec::new(), Self::with_link)
    }

    /// Adds a link. `Point { x }` names a field and a variable at one place: the variable wins.
    fn with_link(mut links: Vec<(Range, Link)>, (range, link): (Range, Link)) -> Vec<(Range, Link)> {
        match links.iter_mut().find(|(other, _)| *other == range) {
            None => links.push((range, link)),
            Some((_, other)) if matches!(link.target, Target::Variable(_)) => *other = link,
            Some(_) => {}
        }
        links
    }

    fn target(&self, meaning: Meaning) -> Option<Target> {
        let symbol = match meaning {
            Meaning::Local(variable) => return Some(Target::Variable(variable)),
            Meaning::Item(symbol) => symbol,
        };
        let in_library = |member: usize| self.library[member];
        if let Some(member) = self.member(symbol) {
            return Some(Target::Item {
                member,
                library: in_library(member),
            });
        }
        let part = self.part(symbol)?;
        let home = self.parts[part].home;
        Some(Target::Part {
            part,
            home,
            library: home.is_none_or(in_library),
        })
    }

    /// The links of a line of a member. The text of a function starts at its first token, so
    /// the line of the file gives the positions.
    pub(super) fn links_of_text(&self, trees: &Trees<'a>, path: &str, line: u32, text: &str) -> Vec<(Range, Link)> {
        let in_file = trees.line(Side::New, path, line).filter(|in_file| in_file.trim() == text.trim());
        in_file.map_or_default(|in_file| self.links(path, line, in_file))
    }
}
