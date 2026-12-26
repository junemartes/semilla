//! Which calls only borrow, copy, or convert a value: the types of the values decide it.
//!
//! A type and the type that the compiler changes it to are two forms of the same data: `String`
//! and `str`, `Vec<T>` and `[T]`.

use std::collections::HashMap;
use std::iter;
use std::sync::LazyLock;

use regex::Regex;

use crate::facts::ValueType;

/// The part of a type that rust-analyzer does not know.
pub(super) const UNKNOWN: &str = "{unknown}";

/// The words of the standard library for who owns a value. The types must agree too, but they are
/// not sufficient: `trim` and `take` give the type that they get, and they change the value.
const OWNERSHIP: [&str; 9] = ["clone", "cloned", "copied", "owned", "ref", "deref", "borrow", "into", "mut"];

/// The count of the changes from one form to the next form. The forms of a project can make a
/// circle, so the count has a limit.
const CHANGES: u8 = 16;

/// A reference, a lifetime, and the parameters that a type has in almost each use.
static NO_DATA: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"'\w+(?: \+ )?\s?|\bGlobal\b|\bRandomState\b").expect("a correct pattern"));

/// A comma with no type at one side, and brackets with no type.
static NO_TYPE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r",\s*([>,)\]])|([<(])\s*,\s*|<\s*>").expect("a correct pattern"));

/// The length of an array.
static LENGTH: LazyLock<Regex> = LazyLock::new(|| Regex::new(r";\s*[\w:{}]+$").expect("a correct pattern"));

static ARGUMENT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\$(\d)").expect("a correct pattern"));

/// The text of a type.
#[derive(Clone, Copy)]
struct TypeText<'a>(&'a str);

impl<'a> TypeText<'a> {
    /// The type with no reference, lifetime, and allocator.
    fn clean(self) -> String {
        let words = self.0.split_whitespace().collect::<Vec<_>>().join(" ");
        let data = NO_DATA.replace_all(&words, "").replace("&mut ", "").replace('&', "");
        let forms = iter::successors(Some(data), |form| TypeText(form).without_empty());
        forms.last().unwrap_or_default().trim().to_string()
    }

    fn without_empty(self) -> Option<String> {
        NO_TYPE.is_match(self.0).then(|| NO_TYPE.replace_all(self.0, "$1$2").into_owned())
    }

    /// The parts of `a, b<c, d>` at its commas.
    fn parts(self) -> Vec<&'a str> {
        let (mut depth, mut before) = (0i32, ' ');
        self.0
            .split(|ch| {
                depth += match ch {
                    '<' | '(' | '[' | '{' => 1,
                    ')' | ']' | '}' => -1,
                    '>' if before != '-' => -1,
                    _ => 0,
                };
                before = ch;
                ch == ',' && depth == 0
            })
            .map(str::trim)
            .filter(|part| !part.is_empty())
            .collect()
    }

    /// The name and the arguments of `Name<A, B>`. A tuple, a slice, and a `dyn` type have no name.
    fn named(self) -> Option<(&'a str, Vec<&'a str>)> {
        let end = self.0.find(|ch: char| !(ch.is_alphanumeric() || ch == '_' || ch == ':'));
        let (name, rest) = self.0.split_at(end.unwrap_or(self.0.len()));
        let start = name.starts_with(|ch: char| ch.is_ascii_alphabetic() || ch == '_');
        let arguments = rest.strip_prefix('<').and_then(|rest| rest.strip_suffix('>'));
        (start && (rest.is_empty() || arguments.is_some())).then(|| (name, arguments.map_or_else(Vec::new, |inside| TypeText(inside).parts())))
    }

    /// Each use of the word gets the new text. A `$` before the word is a number of an argument.
    fn replace_word(self, word: &str, new: &str) -> String {
        let part_of_word = |ch: char| ch.is_alphanumeric() || ch == '_';
        let alone = |at: usize| !self.0[..at].ends_with(|ch| part_of_word(ch) || ch == '$') && !self.0[at + word.len()..].starts_with(part_of_word);
        let (last, text) = self
            .0
            .match_indices(word)
            .filter(|(at, _)| alone(*at))
            .fold((0, String::new()), |(from, text), (at, _)| {
                (at + word.len(), text + &self.0[from..at] + new)
            });
        text + &self.0[last..]
    }

    /// The form of the target of a change with a number in place of each argument: `[$0]` for
    /// the change of `Vec<T>` to `[T]`.
    fn form(self, target: TypeText) -> Option<((String, usize), String)> {
        let (from, to) = (self.clean(), target.clean());
        let (name, arguments) = TypeText(&from).named().filter(|_| from != to)?;
        let form = arguments.iter().enumerate().fold(to.clone(), |form, (at, argument)| {
            TypeText(&form).replace_word(argument, &format!("${at}"))
        });
        let kept = !["dyn", "impl", "fn"].iter().any(|word| name.starts_with(word)) && (form.contains('$') || arguments.is_empty());
        kept.then(|| ((name.to_string(), arguments.len()), form))
    }
}

/// The method of a call with no argument.
#[derive(Clone, Copy)]
pub(super) struct Callee<'a> {
    pub(super) name: &'a str,
    pub(super) items: ItemFlow,
}

/// What the index proves about the items of a call. The types do not show their order, and the
/// name of a method is no proof: `into_sorted_vec`, `sorted_iter`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum ItemFlow {
    /// The method only puts the items of an iterator into a value: `collect`.
    Collects,
    /// The method only gives the items of a value one after the other: `iter`.
    Gives,
    #[default]
    Other,
}

/// The types that are different forms of the same data. Make it one time for a project.
#[derive(Default)]
pub(super) struct TypeTable {
    /// The form that the compiler changes a type to, by the name and the count of the arguments.
    forms: HashMap<(String, usize), String>,
}

impl TypeTable {
    pub(super) fn new<'a>(values: impl Iterator<Item = &'a ValueType>) -> TypeTable {
        let mut changes: HashMap<(&str, &str), usize> = HashMap::new();
        values
            .filter_map(|value| Some((value.text.as_str(), value.coerced.as_deref()?)))
            .for_each(|change| *changes.entry(change).or_default() += 1);
        let mut found: HashMap<(String, usize), HashMap<String, usize>> = HashMap::new();
        changes
            .into_iter()
            .filter_map(|((from, to), count)| Some((TypeText(from).form(TypeText(to))?, count)))
            .for_each(|((key, form), count)| *found.entry(key).or_default().entry(form).or_default() += count);
        TypeTable {
            forms: found
                .into_iter()
                .filter_map(|(key, forms)| Self::usual(key.1, forms).map(|form| (key, form)))
                .collect(),
        }
    }

    /// The form of more than half of the changes. One change can be a different conversion.
    fn usual(arguments: usize, forms: HashMap<String, usize>) -> Option<String> {
        let all: usize = forms.values().sum();
        let (form, _) = forms.into_iter().find(|(_, count)| *count > 1 && count * 2 > all)?;
        let word = form.chars().all(|ch| ch.is_alphanumeric() || ch == '_');
        (!form.contains("dyn") && (arguments > 0 || word)).then_some(form)
    }

    /// One text for all types with the same data.
    pub(super) fn data(&self, text: &str) -> String {
        self.reduce(&TypeText(text).clean(), CHANGES)
    }

    fn reduce(&self, text: &str, changes: u8) -> String {
        let text = text.trim();
        let inside = |open, close| text.strip_prefix(open).and_then(|rest| rest.strip_suffix(close));
        if let Some(items) = inside(['[', '('], [']', ')']) {
            return self.reduce_list(text, items, changes);
        }
        let Some((name, arguments)) = TypeText(text).named() else {
            return text.to_string();
        };
        let arguments: Vec<String> = arguments.into_iter().map(|argument| self.reduce(argument, changes)).collect();
        let form = self.forms.get(&(name.to_string(), arguments.len())).filter(|form| *form != text);
        match (form, changes.checked_sub(1)) {
            (Some(form), Some(changes)) => self.reduce(&Self::filled(form, &arguments), changes),
            _ if arguments.is_empty() => name.to_string(),
            _ => format!("{name}<{}>", arguments.join(", ")),
        }
    }

    fn reduce_list(&self, text: &str, items: &str, changes: u8) -> String {
        if text.starts_with('[') {
            let item = LENGTH.splitn(items, 2).next().unwrap_or_default();
            return format!("[{}]", self.reduce(item, changes));
        }
        let items: Vec<String> = TypeText(items).parts().into_iter().map(|item| self.reduce(item, changes)).collect();
        format!("({})", items.join(", "))
    }

    /// The form with its arguments in place of their numbers.
    fn filled(form: &str, arguments: &[String]) -> String {
        let argument = |number: &str| number.parse::<usize>().ok().and_then(|at| arguments.get(at));
        ARGUMENT
            .replace_all(form, |found: &regex::Captures| argument(&found[1]).cloned().unwrap_or_default())
            .into_owned()
    }

    /// The name of a type: `BTreeSet` for `BTreeSet<String>`, and `Result of Vec` for a result.
    pub(super) fn name(text: &str) -> Option<String> {
        let text = TypeText(text).clean();
        let (name, arguments) = TypeText(&text).named()?;
        let inside = arguments.first().filter(|_| matches!(name, "Result" | "Option"));
        Some(inside.map_or_else(
            || name.to_string(),
            |inside| format!("{name} of {}", TypeText(inside).named().map_or("list", |(name, _)| name)),
        ))
    }

    /// True when the call gives the same value: the type before the call and after it.
    pub(super) fn same(&self, callee: Callee, before: &ValueType, after: &ValueType) -> bool {
        let Callee { name, items } = callee;
        let texts = [before, after].map(|value| [Some(&value.text), value.coerced.as_ref(), value.item.as_ref()]);
        if texts.iter().flatten().flatten().any(|text| text.contains(UNKNOWN)) {
            return false;
        }
        let item = |value: &ValueType| value.item.as_deref().map(|item| self.data(item)).filter(|item| !item.is_empty());
        let (from, to) = (self.data(&before.text), self.data(&after.text));
        match (item(before), item(after)) {
            // `list.iter()`: all the items of the list.
            (None, Some(item)) if items == ItemFlow::Gives => Self::items(&from).is_some_and(|items| items == item),
            // `.collect()` into a list: the same items.
            (Some(item), None) => items == ItemFlow::Collects && to == format!("[{item}]"),
            // An adapter such as `rev` keeps the type of the items, but not their order.
            (Some(one), Some(two)) => one == two && OWNERSHIP.contains(&Self::subject(name).as_str()),
            (None, _) => from == to && Self::converts(&Self::subject(name), &after.text),
        }
    }

    /// The type of the items of a list: `T` for `[T]`, and `(K, V)` for `Map<K, V>`.
    fn items(list: &str) -> Option<String> {
        if let Some(item) = list.strip_prefix('[') {
            return item.strip_suffix(']').map(str::to_string);
        }
        let (_, arguments) = TypeText(list).named()?;
        match arguments.as_slice() {
            [] => None,
            [item] => Some((*item).to_string()),
            items => Some(format!("({})", items.join(", "))),
        }
    }

    /// The name of a call without `as`, `to`, and `into`: `string` for `to_string`.
    fn subject(name: &str) -> String {
        let words: Vec<&str> = name.split('_').filter(|word| !matches!(*word, "as" | "to")).collect();
        match words.as_slice() {
            [] => name.to_string(),
            [word] => (*word).to_string(),
            words => words.iter().filter(|word| **word != "into").copied().collect(),
        }
    }

    /// True when a call has the name of its result, such as `to_string`, or a word for who owns it.
    fn converts(subject: &str, result: &str) -> bool {
        let result = TypeText(result).clean();
        let owner = TypeText(&result)
            .named()
            .map_or_else(|| "slice".to_string(), |(name, _)| name.to_lowercase());
        OWNERSHIP.contains(&subject) || subject == owner
    }
}
