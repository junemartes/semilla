//! The part of the facts of a project that the boxes and the signs use.

use std::collections::HashMap;
use std::sync::LazyLock;

use regex::Regex;
use semilla_core::names;
use semilla_syntax::lang::{Lang, Method};

use super::types::{Callee, ItemFlow, TypeTable, UNKNOWN};
use crate::facts::{Facts, FileNames, Home, Meaning, Name, Place, Symbol, ValueType};

/// A method that returns a type of its caller's choice: `fn collect<B>(self) -> B`.
static OWN_RESULT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"fn \w+<([^(]*)>\(\s*(?:mut )?self,?\s*\) -> (\w+)(?:[^\w<]|$)").expect("a correct pattern"));

/// The body of a macro that is only `match a { b => true, _ => false }`.
static QUESTION: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\{\s*(?:#\[[^\]]*\]\s*)*match \$\w+ \{\s*\$\w+[^=]*=> true,\s*_ => false,?\s*\}").expect("a correct pattern"));

/// The count of lines in which the body of a short macro ends.
const MACRO_LINES: usize = 31;

/// The type of the result at the end of a signature: `-> !` or `: never`.
static RESULT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\)(?: ->|:) (\S+)\s*(?:where\b|$)").expect("a correct pattern"));

/// The methods of a type of the standard library that give its items one after the other.
const GIVES_ITEMS: [&str; 2] = ["iter", "iter_mut"];

/// A line and a byte column.
type At = (u32, u32);

/// The first byte of an expression in its file, and the byte after it.
type Bytes = (u32, u32);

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
    by_range: HashMap<Bytes, &'a ValueType>,
}

/// What a name means for the flow.
#[derive(Clone, Copy, Default)]
struct NameUse {
    kind: NameKind,
    /// A method of an iterator trait: it runs its closure one time for each item.
    each: bool,
    items: ItemFlow,
    result: ResultKind,
    /// A macro that is a `match` with the results true and false.
    question: bool,
}

/// The type that a function returns.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum ResultKind {
    /// A type of the caller's choice, for a method.
    OfChoice,
    /// The type `!`: the function does not return.
    Never,
    #[default]
    Other,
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
        let library = self.facts.library.files.get(path).into_iter().flat_map(|file| &file.names.names);
        FlowFacts {
            names: self.names(Self::uses(self.facts.files.get(path)).chain(library)),
            values: self.values(self.facts.new_values.get(path)),
        }
    }

    /// The facts of a file of the old tree.
    #[must_use]
    pub fn old_file(&'a self, path: &str) -> FlowFacts<'a> {
        FlowFacts {
            names: self.names(Self::uses(self.facts.old_files.get(path))),
            values: self.values(self.facts.old_values.get(path)),
        }
    }

    /// The names of a file of the project that are not definitions.
    fn uses(file: Option<&FileNames>) -> impl Iterator<Item = &Name> {
        file.into_iter().flat_map(|file| &file.names).filter(|name| !name.definition)
    }

    fn names<'n>(&self, uses: impl Iterator<Item = &'n Name>) -> HashMap<At, NameUse> {
        let mut names: HashMap<At, NameUse> = HashMap::new();
        uses.filter_map(|name| Some((name, self.symbols.get(IndexItem::index(name)?)?)))
            .for_each(|(name, found)| names.entry((name.line, name.first)).or_default().add(*found));
        names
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
            items: if other.items == ItemFlow::Other { self.items } else { other.items },
            result: if other.result == ResultKind::Other { self.result } else { other.result },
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
            items: self.item_flow(),
            result: same.result(),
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

    fn is_word(ch: char) -> bool {
        ch.is_alphanumeric() || ch == '_'
    }

    /// The owner and the name of a method. The owner has no last sign: `lib/Iterator` and `map`
    /// for `lib/Iterator#map().`, and `lib/impl#[Iter][Iterator` for the own version of a type. In a
    /// language with overloads, the types of the parameters are in the brackets.
    fn method(self) -> Option<(&'a str, &'a str)> {
        let (method, _) = self.symbol.id.strip_suffix(").")?.rsplit_once('(')?;
        let owner = method.trim_end_matches(Self::is_word);
        Some((owner.strip_suffix(['#', ']'])?, &method[owner.len()..]))
    }

    /// What the index proves about the items of a method with no argument. A method with a
    /// different owner can change their order, whatever its name is.
    fn item_flow(self) -> ItemFlow {
        let package = self.symbol.id.split(' ').nth(2).unwrap_or_default();
        let is_core = package == "core";
        match self.method() {
            // Only the method of the trait: the own version of a type can sort.
            Some((owner, _)) if is_core && owner.ends_with("/Iterator") && self.result() == ResultKind::OfChoice => ItemFlow::Collects,
            // The symbol of an implementation has the name of the trait, but not its crate.
            Some((owner, "into_iter")) if owner.ends_with("[IntoIterator") || is_core && owner.ends_with("/IntoIterator") => ItemFlow::Gives,
            Some((_, name)) if names::is_std_crate(package) && GIVES_ITEMS.contains(&name) => ItemFlow::Gives,
            _ => ItemFlow::Other,
        }
    }

    /// True for a method that runs its function for each item: `Iterator#map().`,
    /// `impl#[Iter][Iterator]any().`, and `Array#map().`.
    fn runs_for_each_item(self) -> bool {
        self.method().is_some_and(|(owner, name)| {
            let start = owner.trim_end_matches(Self::is_word);
            self.lang().runs_for_each_item(Method {
                owner: &owner[start.len()..],
                name,
                in_library: self.place().is_some_and(Place::in_library),
            })
        })
    }

    /// The language of the item. An item with no place is an item of the index of Rust.
    fn lang(self) -> Lang {
        self.place().and_then(|place| Lang::of_path(&place.path)).unwrap_or_default()
    }

    fn result(self) -> ResultKind {
        let signature = self.symbol.signature.split_whitespace().collect::<Vec<_>>().join(" ");
        let is_parameter = |found: &regex::Captures| {
            let mut parameters = found[1].split(|ch: char| !(ch.is_alphanumeric() || ch == '_'));
            parameters.any(|parameter| parameter == &found[2])
        };
        let is_never = |found: regex::Captures| self.lang().flow().never.contains(&&found[1]);
        if RESULT.captures(&signature).is_some_and(is_never) {
            ResultKind::Never
        } else if OWN_RESULT.captures(&signature).is_some_and(|found| is_parameter(&found)) {
            ResultKind::OfChoice
        } else {
            ResultKind::Other
        }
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
            let body: Vec<&str> = text.lines().skip(before).take(MACRO_LINES).take_while(|line| *line != "}").collect();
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
        self.names.get(&at).is_some_and(|name| name.result == ResultKind::OfChoice)
    }

    /// True for a function with the result type `!`.
    pub(super) fn never_returns(&self, at: At) -> bool {
        self.names.get(&at).is_some_and(|name| name.result == ResultKind::Never)
    }

    pub(super) fn is_question(&self, at: At) -> bool {
        self.names.get(&at).is_some_and(|name| name.question)
    }

    fn value(&self, bytes: Bytes) -> Option<(&TypeTable, &ValueType)> {
        let values = self.values.as_ref()?;
        let value = values.by_range.get(&bytes)?;
        Some((values.types, value))
    }

    /// The name of the type of an expression.
    pub(super) fn type_name(&self, bytes: Bytes) -> Option<String> {
        self.value(bytes).and_then(|(_, value)| TypeTable::name(&value.text))
    }

    /// True for an expression that is a text.
    pub(super) fn is_text(&self, bytes: Bytes) -> bool {
        self.value(bytes).is_some_and(|(types, value)| types.data(&value.text) == "str")
    }

    /// True for an expression with the type `!`. It is `None` when its type is not known.
    pub(super) fn is_never(&self, bytes: Bytes) -> Option<bool> {
        let known = self.value(bytes).filter(|(_, value)| !value.text.contains(UNKNOWN));
        known.map(|(_, value)| value.text.trim() == "!")
    }

    /// True when a call with no argument gives the value that it has: it borrows, copies, or
    /// converts the value. The name of the call is at the place.
    pub(super) fn keeps_value(&self, name: &str, at: At, before: Bytes, after: Bytes) -> bool {
        let callee = Callee {
            name,
            items: self.names.get(&at).map_or(ItemFlow::Other, |name| name.items),
        };
        let values = self.value(before).zip(self.value(after));
        values.is_some_and(|((types, before), (_, after))| types.same(callee, before, after))
    }
}
