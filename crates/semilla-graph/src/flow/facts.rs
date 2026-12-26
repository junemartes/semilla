//! The part of the facts of a project that the boxes and the signs use.

use std::collections::HashMap;
use std::sync::LazyLock;

use regex::Regex;
use semilla_syntax::rs::TextRange;

use super::types::TypeTable;
use crate::facts::{Facts, Home, Meaning, Name, Place, Symbol, ValueType};

/// A method that returns a type of its caller's choice: `fn collect<B>(self) -> B`.
static OWN_RESULT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"fn \w+<([^(]*)>\(\s*(?:mut )?self,?\s*\) -> (\w+)(?:[^\w<]|$)").expect("a correct pattern"));

/// The body of a macro that is only `match a { b => true, _ => false }`.
static QUESTION: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\{\s*(?:#\[[^\]]*\]\s*)*match \$\w+ \{\s*\$\w+[^=]*=> true,\s*_ => false,?\s*\}").expect("a correct pattern"));

/// The count of lines in which the body of a short macro ends.
const MACRO_LINES: usize = 31;

/// A line and a byte column.
type At = (u32, u32);

/// What the flow of each file needs to know about the project. Make it one time, and use it for
/// each file.
pub struct ProjectFacts<'a> {
    facts: &'a Facts,
    /// The uses of [`Facts::symbols`], by the same index.
    symbols: Vec<NameUse>,
    types: TypeTable,
}

/// The facts of one file. The default value has no fact, and the flow works with it.
#[derive(Default)]
pub struct FlowFacts<'a> {
    names: HashMap<At, NameUse>,
    values: Option<Values<'a>>,
}

struct Values<'a> {
    types: &'a TypeTable,
    by_range: HashMap<(u32, u32), &'a ValueType>,
}

/// What a name means for the flow.
#[derive(Clone, Copy, Default)]
struct NameUse {
    kind: NameKind,
    /// A method of an iterator trait: it runs its closure one time for each item.
    each: bool,
    /// A method that returns a type of its caller's choice.
    chooses: bool,
    /// A macro that is a `match` with the results true and false.
    question: bool,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum NameKind {
    Module,
    #[default]
    Other,
}

impl<'a> ProjectFacts<'a> {
    #[must_use]
    pub fn new(facts: &'a Facts) -> ProjectFacts<'a> {
        ProjectFacts {
            facts,
            symbols: facts.symbols.iter().map(|symbol| IndexItem { facts, symbol }.name_use()).collect(),
            types: TypeTable::new(facts.new_values.values().flatten()),
        }
    }

    /// The facts of a file of the new tree, or of a library file.
    #[must_use]
    pub fn new_file(&'a self, path: &str) -> FlowFacts<'a> {
        let project = self
            .facts
            .files
            .get(path)
            .into_iter()
            .flat_map(|file| &file.names)
            .filter(|name| !name.definition);
        let library = self.facts.library.files.get(path).into_iter().flat_map(|file| &file.names.names);
        let mut names: HashMap<At, NameUse> = HashMap::new();
        project
            .chain(library)
            .filter_map(|name| Some((name, self.symbols.get(IndexItem::index(name)?)?)))
            .for_each(|(name, found)| names.entry((name.line, name.first)).or_default().add(*found));
        FlowFacts {
            names,
            values: self.values(self.facts.new_values.get(path)),
        }
    }

    /// The facts of a file of the old tree: the types of its values.
    #[must_use]
    pub fn old_file(&'a self, path: &str) -> FlowFacts<'a> {
        FlowFacts {
            names: HashMap::new(),
            values: self.values(self.facts.old_values.get(path)),
        }
    }

    fn values(&'a self, found: Option<&'a Vec<ValueType>>) -> Option<Values<'a>> {
        found.map(|values| Values {
            types: &self.types,
            by_range: values.iter().map(|value| ((value.start, value.end), value)).collect(),
        })
    }
}

impl NameUse {
    /// Two names can be at one place. The last name of the index says if the place is a module.
    fn add(&mut self, other: NameUse) {
        *self = NameUse {
            kind: other.kind,
            each: self.each || other.each,
            chooses: self.chooses || other.chooses,
            question: self.question || other.question,
        };
    }
}

/// An item of the index with the facts that explain it.
#[derive(Clone, Copy)]
struct IndexItem<'a> {
    facts: &'a Facts,
    symbol: &'a Symbol,
}

impl<'a> IndexItem<'a> {
    fn of(facts: &'a Facts, name: &Name) -> Option<IndexItem<'a>> {
        let symbol = facts.symbols.get(Self::index(name)?)?;
        Some(IndexItem { facts, symbol })
    }

    /// The index of the item in [`Facts::symbols`]. A variable has none.
    fn index(name: &Name) -> Option<usize> {
        match name.meaning {
            Meaning::Item(item) => usize::try_from(item).ok(),
            Meaning::Local(_) => None,
        }
    }

    fn name_use(self) -> NameUse {
        let same = self.project_twin().unwrap_or(self);
        NameUse {
            kind: if same.symbol.id.ends_with('/') {
                NameKind::Module
            } else {
                NameKind::Other
            },
            each: self.runs_for_each_item(),
            chooses: same.has_result_of_choice(),
            question: same.is_question(),
        }
    }

    fn place(self) -> Option<&'a Place> {
        match &self.symbol.home {
            Home::At { place, .. } => Some(place),
            Home::Index | Home::Nowhere { .. } => None,
        }
    }

    /// The item of the project for an item of a crate that a test compiles again.
    fn project_twin(self) -> Option<IndexItem<'a>> {
        let place = self.place()?;
        let names = &self.facts.files.get(&place.path)?.names;
        let here = |name: &&Name| name.definition && (name.line, name.first) == (place.line, place.column);
        names.iter().filter(here).find_map(|name| Self::of(self.facts, name))
    }

    /// True for a method of an iterator trait, or for the own version of a type:
    /// `Iterator#map().` and `impl#[Iter][Iterator]any().`.
    fn runs_for_each_item(self) -> bool {
        let word = |ch: char| ch.is_alphanumeric() || ch == '_';
        let method = self.symbol.id.strip_suffix("().").map(|id| (id, id.trim_end_matches(word)));
        let owner = method
            .filter(|(id, owner)| id.len() > owner.len())
            .and_then(|(_, owner)| owner.strip_suffix(['#', ']']));
        owner.is_some_and(|owner| {
            let start = owner.trim_end_matches(word);
            let name = &owner[start.len()..];
            start.ends_with(['/', '[']) && name.ends_with("Iterator") && !name.starts_with("Into") && !name.starts_with("From")
        })
    }

    fn has_result_of_choice(self) -> bool {
        let signature = self.symbol.signature.split_whitespace().collect::<Vec<_>>().join(" ");
        OWN_RESULT.captures(&signature).is_some_and(|found| {
            let mut parameters = found[1].split(|ch: char| !(ch.is_alphanumeric() || ch == '_'));
            parameters.any(|parameter| parameter == &found[2])
        })
    }

    /// True for a library macro such as `matches!`: its text is only a `match` with the results
    /// true and false.
    fn is_question(self) -> bool {
        let place = self.place().filter(|_| self.symbol.id.ends_with('!'));
        let text = place.and_then(|place| {
            let before = usize::try_from(place.line).ok()?.checked_sub(1)?;
            Some((&self.facts.library.files.get(&place.path)?.text, before))
        });
        text.is_some_and(|(text, before)| {
            let body: Vec<&str> = text.split('\n').skip(before).take(MACRO_LINES).take_while(|line| *line != "}").collect();
            QUESTION.is_match(&body.join("\n"))
        })
    }
}

impl FlowFacts<'_> {
    /// True for a module and false for a different item. It is `None` when the index has no name
    /// at the place.
    pub(super) fn is_module(&self, at: At) -> Option<bool> {
        self.names.get(&at).map(|name| name.kind == NameKind::Module)
    }

    pub(super) fn runs_for_each_item(&self, at: At) -> bool {
        self.names.get(&at).is_some_and(|name| name.each)
    }

    pub(super) fn has_result_of_choice(&self, at: At) -> bool {
        self.names.get(&at).is_some_and(|name| name.chooses)
    }

    pub(super) fn is_question(&self, at: At) -> bool {
        self.names.get(&at).is_some_and(|name| name.question)
    }

    fn value(&self, range: TextRange) -> Option<(&TypeTable, &ValueType)> {
        let values = self.values.as_ref()?;
        let value = values.by_range.get(&(range.start().into(), range.end().into()))?;
        Some((values.types, value))
    }

    /// The name of the type of an expression.
    pub(super) fn type_name(&self, range: TextRange) -> Option<String> {
        self.value(range).and_then(|(_, value)| TypeTable::name(&value.text))
    }

    /// True for an expression that is a text.
    pub(super) fn is_text(&self, range: TextRange) -> bool {
        self.value(range).is_some_and(|(types, value)| types.data(&value.text) == "str")
    }

    /// True when a call with no argument gives the value that it has: it borrows, copies, or
    /// converts the value.
    pub(super) fn keeps_value(&self, name: &str, before: TextRange, after: TextRange) -> bool {
        let values = self.value(before).zip(self.value(after));
        values.is_some_and(|((types, before), (_, after))| types.same(name, before, after))
    }
}
