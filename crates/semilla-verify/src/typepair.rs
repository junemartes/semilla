//! The pair of types (design 103): `#[relation]` as a conversion function, its field table, the
//! elements that follow the pair, and the pairs that Semilla finds alone.
//!
//! - [R103.1-1] `#[relation] fn NAME<HOLES>(old: OLD) -> after::NEW { EXPR }` is a conversion
//!   function: rustc compiles it in the intent crate, and a generic parameter is a hole for a
//!   type.
//! - [R103.2-1] The field table comes from the compiled code of the conversion: one line for each
//!   field of the two types ("maps", "new", "computed", "dropped").
//! - [R103.3-1] An element of a changed body follows the pair when the old element and the new
//!   element are equal under the type map and the field map (the new code is read back in the
//!   old names: no search, no solver).
//! - [R103.3-2] An element that uses a field with no "maps" line, or that follows and does one
//!   more thing, is a real edit of its own; the entry of the pair names it.
//! - [R103.3-3] A signature that changes only by the map follows, and so does a body with no
//!   edit whose code is equal under the map (a caller that passes the value).
//! - [R103.4-1] One entry for the pair: the field table, the count of the nodes and the bodies
//!   that follow, the bodies with equal code under the map, and the uses that do more.
//! - [R103.5-1] [R103.5-2] Semilla derives a pair alone when exactly one field map fits; two
//!   maps that fit are a tie, with a template for each candidate.
//! - [R103.6-1] Each item of a tree in a text of the intent crate has the path of its
//!   definition (the driver gives the printed path and the definition path).
//!
//! The check reads the data that the step already has: no solver.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use semilla_core::report::EntryKind;
use semilla_syntax::{ItemKind, Workspace};

use crate::diffmap::NodeKind;
use crate::rewrites::{Mir, locals_in, parse_mir, strip_facade};
use crate::{BodyStatus, MirTable, StepInput, StepOutcome};

mod derive;
mod folding;
mod labels;
mod pair;

use derive::derive;
use folding::fold;
pub(crate) use labels::apply as label_uses;
use pair::check_pair;

/// The name of the phase of design 103 in the timing lines (`SEMILLA_TIMING=1`).
pub const PHASE: &str = "the pairs of types (design 103)";

pub const RULE_FORM: &str = "R103.1-1";
pub const RULE_TABLE: &str = "R103.2-1";
pub const RULE_FOLLOWS: &str = "R103.3-1";
/// [R110.1-3] The result of a pair of types comes from its site of pass A.
pub const RULE_SYNTAX: &str = "R110.1-3";
/// [R110.1-6] The label of pass B for a use that only the compiled conversion relates.
pub const RULE_LABEL: &str = "R110.1-6";
pub const RULE_MORE: &str = "R103.3-2";
pub const RULE_SIGNATURE: &str = "R103.3-3";
pub const RULE_ENTRY: &str = "R103.4-1";
pub const RULE_ALONE: &str = "R103.5-1";
pub const RULE_TIE: &str = "R103.5-2";
pub const RULE_IDENTITY: &str = "R103.6-1";
pub const RULE_BORROW: &str = "R106.3-2";
pub const RULE_DIRECTION: &str = "R106.3-3";
pub const RULE_SAME_ITEM: &str = "R106.3-4";
/// The start of the error of a statement with no compiled conversion.
const NO_CONVERSION: &str = "the intent crate gives no compiled conversion";

/// The start of the error of a statement that the item tree cannot place (R110.2-2).
pub(crate) const NOT_PLACED: &str = "not placed: ";

/// The most fields of a pair that Semilla derives alone, and the most templates of a tie.
const MOST_DERIVED_FIELDS: usize = 16;
const MOST_TIE_TEMPLATES: usize = 2;

// ---------------------------------------------------------------------------------------------
// The identity of an item (R103.6-1).

fn ident(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

/// True if a path can start at `at`: no part of an identifier or of a path is just before it.
fn path_start(text: &str, at: usize) -> bool {
    let bytes = text.as_bytes();
    at == 0 || !(ident(bytes[at - 1]) || bytes[at - 1] == b':')
}

/// [R103.6-1] A text of the intent crate with each printed path of an item of a tree replaced by
/// the path of its definition (the pairs of the driver, member `dp`). The longer path goes
/// first; a path replaces only a whole path or the start of a longer path.
#[must_use]
pub fn defined_text(text: &str, pairs: &[(String, String)]) -> String {
    if pairs.is_empty() {
        return text.to_string();
    }
    let mut pairs: Vec<&(String, String)> = pairs.iter().collect();
    pairs.sort_by(|a, b| b.0.len().cmp(&a.0.len()).then(a.0.cmp(&b.0)));
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len() + 16);
    let mut at = 0;
    while at < text.len() {
        if path_start(text, at)
            && let Some((printed, defined)) = pairs
                .iter()
                .map(|pair| (&pair.0, &pair.1))
                .find(|(printed, _)| text[at..].starts_with(printed.as_str()) && text.as_bytes().get(at + printed.len()).is_none_or(|c| !ident(*c)))
        {
            out.push_str(defined);
            at += printed.len();
            continue;
        }
        let c = text[at..].chars().next().unwrap_or(' ');
        out.push(c);
        at += c.len_utf8();
        let _ = bytes;
    }
    out
}

// ---------------------------------------------------------------------------------------------
// The text helpers.

/// The index of the bracket that closes the bracket at `open` (`(`, `[`, `{`, `<`); an arrow
/// `->` is no bracket.
fn closing(text: &str, open: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut depth = 0i32;
    let mut at = open;
    while at < bytes.len() {
        match bytes[at] {
            b'(' | b'[' | b'{' | b'<' => depth += 1,
            b'>' if at > 0 && bytes[at - 1] == b'-' => {}
            b')' | b']' | b'}' | b'>' => {
                depth -= 1;
                if depth == 0 {
                    return Some(at);
                }
            }
            _ => {}
        }
        at += 1;
    }
    None
}

/// The parts of a list at each `, ` outside the brackets.
fn split_top(text: &str) -> Vec<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut start = 0;
    let mut at = 0;
    while at < bytes.len() {
        match bytes[at] {
            b'(' | b'[' | b'{' | b'<' => depth += 1,
            b'>' if at > 0 && bytes[at - 1] == b'-' => {}
            b')' | b']' | b'}' | b'>' => depth -= 1,
            b',' if depth == 0 && bytes.get(at + 1) == Some(&b' ') => {
                out.push(text[start..at].to_string());
                start = at + 2;
                at += 2;
                continue;
            }
            _ => {}
        }
        at += 1;
    }
    if start < text.len() {
        out.push(text[start..].to_string());
    }
    out
}

/// The first `pattern` in `text` outside the brackets.
fn find_top(text: &str, pattern: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut depth = 0i32;
    for at in 0..bytes.len() {
        match bytes[at] {
            b'(' | b'[' | b'{' | b'<' => depth += 1,
            b'>' if at > 0 && bytes[at - 1] == b'-' => {}
            b')' | b']' | b'}' | b'>' => depth -= 1,
            _ if depth == 0 && text[at..].starts_with(pattern) => return Some(at),
            _ => {}
        }
    }
    None
}

/// A type text split into its path and its generic arguments (`shop::G<T, u8>`: `shop::G`,
/// `[T, u8]`). `None` for a type that is not a path (a tuple, a reference, a slice).
fn type_path(ty: &str) -> Option<(String, Vec<String>)> {
    let ty = ty.trim();
    if !ty.as_bytes().first().is_some_and(|c| c.is_ascii_alphabetic() || *c == b'_') {
        return None;
    }
    match ty.find('<') {
        Some(open) => {
            let close = closing(ty, open)?;
            (close + 1 == ty.len()).then(|| (ty[..open].to_string(), split_top(&ty[open + 1..close])))
        }
        None => ty
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == ':')
            .then(|| (ty.to_string(), Vec::new())),
    }
}

/// The parts of a tuple type (`(A, B)`), or `None`.
fn tuple_parts(ty: &str) -> Option<Vec<String>> {
    let ty = ty.trim();
    if !ty.starts_with('(') || closing(ty, 0)? + 1 != ty.len() {
        return None;
    }
    let inner = &ty[1..ty.len() - 1];
    let parts = split_top(inner.trim_end_matches(','));
    (parts.len() >= 2 || inner.ends_with(',')).then_some(parts)
}

/// A text with each word of a map replaced (a hole name by its type); a word inside a path
/// stays.
fn replace_words(text: &str, map: &BTreeMap<String, String>) -> String {
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    while at < text.len() {
        if ident(bytes[at]) && path_start(text, at) {
            let end = text[at..]
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                .map_or(text.len(), |len| at + len);
            let word = &text[at..end];
            let in_path = text[end..].starts_with("::");
            match map.get(word) {
                Some(value) if !in_path => out.push_str(value),
                _ => out.push_str(word),
            }
            at = end;
            continue;
        }
        let c = text[at..].chars().next().unwrap_or(' ');
        out.push(c);
        at += c.len_utf8();
    }
    out
}

/// The generic parameters of a canonical text (`generics <T#0, E#1>`): the names of the holes.
fn generic_names(text: &str) -> Vec<String> {
    let first = text.lines().next().unwrap_or("");
    let Some(start) = first.find(" generics <") else { return Vec::new() };
    let rest = &first[start + " generics <".len()..];
    let end = rest.rfind('>').unwrap_or(rest.len());
    rest[..end]
        .split(", ")
        .filter_map(|part| part.split_once('#').map(|(name, _)| name.to_string()))
        .filter(|name| !name.starts_with('\'') && !name.is_empty())
        .collect()
}

// ---------------------------------------------------------------------------------------------
// The places of the canonical text.

/// One projection of a place.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Proj {
    Deref,
    /// A field: its name as the printer gives it (`0`, `shop::Pos.line`, `shop::Ev::Close.0`)
    /// and the type of the field.
    Field(String, String),
    /// A downcast to a variant (`as shop::Ev::Close`).
    Down(String),
}

/// A place: a local and its projections.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Place {
    root: usize,
    projs: Vec<Proj>,
}

/// The place at the start of a text, and its length: `_3`, `(*P)`, `(P.FIELD: TYPE)`, or
/// `(P as VARIANT)`.
fn parse_place(text: &str) -> Option<(Place, usize)> {
    if let Some(rest) = text.strip_prefix('_') {
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        if digits == 0 || rest.as_bytes().get(digits).is_some_and(|c| ident(*c)) {
            return None;
        }
        return Some((
            Place {
                root: rest[..digits].parse().ok()?,
                projs: Vec::new(),
            },
            1 + digits,
        ));
    }
    if let Some(rest) = text.strip_prefix("(*") {
        let (mut inner, len) = parse_place(rest)?;
        if rest[len..].starts_with(')') {
            inner.projs.push(Proj::Deref);
            return Some((inner, 2 + len + 1));
        }
        return None;
    }
    let rest = text.strip_prefix('(')?;
    let (mut inner, len) = parse_place(rest)?;
    let close = closing(text, 0)?;
    let tail = text.get(1 + len..close)?;
    if let Some(variant) = tail.strip_prefix(" as ") {
        inner.projs.push(Proj::Down(variant.to_string()));
    } else {
        let field = tail.strip_prefix('.')?;
        let colon = field.find(": ")?;
        inner.projs.push(Proj::Field(field[..colon].to_string(), field[colon + 2..].to_string()));
    }
    Some((inner, close + 1))
}

fn print_place(place: &Place) -> String {
    let mut text = format!("_{}", place.root);
    for proj in &place.projs {
        text = match proj {
            Proj::Deref => format!("(*{text})"),
            Proj::Field(name, ty) => format!("({text}.{name}: {ty})"),
            Proj::Down(variant) => format!("({text} as {variant})"),
        };
    }
    text
}

/// The text of a chain of projections for the reader: `shop::Pos.at.line`, `.0`.
fn chain_text(projs: &[Proj]) -> String {
    let mut out = String::new();
    for proj in projs {
        if let Proj::Field(name, _) = proj {
            if out.is_empty() && name.contains('.') {
                out.push_str(name);
            } else {
                out.push('.');
                out.push_str(name.rsplit_once('.').map_or(name.as_str(), |(_, field)| field));
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------
// The aggregates of the canonical text.

/// An aggregate: `adt PATH[::<ARGS>] [variant VARIANT] fields {FIELD: OPERAND, …}` or
/// `tuple(OPERAND, …)`.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Agg {
    /// The path of the type (empty for a tuple).
    path: String,
    args: Vec<String>,
    variant: Option<String>,
    /// The fields: the name as the printer gives it (`shop::Pos.line`; `0` for a tuple) and
    /// the operand.
    fields: Vec<(String, String)>,
}

/// The aggregate at the start of a text, and its length.
fn parse_agg(text: &str) -> Option<(Agg, usize)> {
    if let Some(rest) = text.strip_prefix("tuple(") {
        let close = closing(text, "tuple".len())?;
        let inner = &rest[..close - "tuple(".len()];
        let fields = split_top(inner)
            .into_iter()
            .enumerate()
            .map(|(index, operand)| (index.to_string(), operand))
            .collect();
        return Some((
            Agg {
                path: String::new(),
                args: Vec::new(),
                variant: None,
                fields,
            },
            close + 1,
        ));
    }
    let rest = text.strip_prefix("adt ")?;
    let fields_at = find_top(rest, " fields {")?;
    let head = &rest[..fields_at];
    let (head, variant) = match head.split_once(" variant ") {
        Some((head, variant)) => (head, Some(variant.to_string())),
        None => (head, None),
    };
    let (path, args) = match head.find("::<") {
        Some(open) => {
            let close = closing(head, open + 2)?;
            (head[..open].to_string(), split_top(&head[open + 3..close]))
        }
        None => (head.to_string(), Vec::new()),
    };
    let open = "adt ".len() + fields_at + " fields ".len();
    let close = closing(text, open)?;
    let inner = &text[open + 1..close];
    let mut fields = Vec::new();
    for part in split_top(inner) {
        let (name, operand) = part.split_once(": ")?;
        fields.push((name.to_string(), operand.to_string()));
    }
    Some((Agg { path, args, variant, fields }, close + 1))
}

fn print_agg(agg: &Agg) -> String {
    if agg.path.is_empty() {
        return format!(
            "tuple({})",
            agg.fields.iter().map(|(_, operand)| operand.as_str()).collect::<Vec<_>>().join(", ")
        );
    }
    let args = if agg.args.is_empty() {
        String::new()
    } else {
        format!("::<{}>", agg.args.join(", "))
    };
    let variant = agg.variant.as_ref().map_or_default(|variant| format!(" variant {variant}"));
    let fields: Vec<String> = agg.fields.iter().map(|(name, operand)| format!("{name}: {operand}")).collect();
    format!("adt {}{args}{variant} fields {{{}}}", agg.path, fields.join(", "))
}

/// An operand with no `move` and no `copy`.
fn bare(operand: &str) -> &str {
    operand.trim().trim_start_matches("move ").trim_start_matches("copy ")
}

// ---------------------------------------------------------------------------------------------
// The field table (R103.2-1).

/// One line of the field table.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Line {
    /// The field of the new type (`bits::Bits.0`); empty for a dropped field.
    pub new: String,
    /// The field of the old type (`.0` of a tuple, `shop::Pos.line`); empty for a new field.
    pub old: String,
    /// "maps", "new", "computed", or "dropped".
    pub kind: String,
    /// What the line says more: the constant, the call, the old fields that a computed field
    /// reads.
    pub detail: String,
}

impl Line {
    /// The text of the line in the entry: ``field 1 (`bits::Bits.0`): maps `.0` ``.
    #[must_use]
    pub fn text(&self, number: usize) -> String {
        match self.kind.as_str() {
            "maps" if self.detail.is_empty() => format!("field {number} (`{}`): maps `{}`", self.new, self.old),
            "maps" => format!("field {number} (`{}`): maps `{}`, {}", self.new, self.old, self.detail),
            "dropped" => format!("field {number} (`{}` of the old type): dropped ({})", self.old, self.detail),
            kind => format!("field {number} (`{}`): {kind} ({})", self.new, self.detail),
        }
    }
}

/// One chain of the field map: the projections of a new field, and the projections of the old
/// field that it maps (an empty old chain: the whole old value).
#[derive(Clone, Debug, PartialEq, Eq)]
struct Chain {
    new: Vec<Proj>,
    old: Vec<Proj>,
    /// [R106.3-2] The new field is a reference to the old field: a place of the new code must
    /// read it through the reference (a dereference after it).
    borrow: bool,
}

/// The type map and the field map of a pair (the inverse direction: the new code in the old
/// names).
#[derive(Clone, Debug, Default)]
pub(crate) struct TypeMap {
    /// The path of the new type and its argument pattern (`bits::Bits`, `[I]`).
    new_path: String,
    new_args: Vec<String>,
    /// The old type, with the holes (`(I, usize)`).
    old: String,
    holes: Vec<String>,
    /// The chains of the "maps" lines.
    chains: Vec<Chain>,
    /// The first projection of each field of the new type with no "maps" line, and the number
    /// of its line.
    blocked: Vec<(Vec<Proj>, usize)>,
    /// The variants: the new variant and its old variant (each field maps).
    variants: Vec<(String, String)>,
    /// The fields of the old type: by its variant (empty for a struct or a tuple), in the order
    /// of the printer.
    old_fields: BTreeMap<String, Vec<String>>,
    /// The new variant of each old variant, for the aggregates.
    pub lines: Vec<Line>,
    /// [R106.3-3] The statement gives the conversion from the new value to the old value: the
    /// check reads the old code in the new names.
    pub(crate) reversed: bool,
}

impl TypeMap {
    /// The type texts of the pair for the reader.
    pub(crate) fn types(&self) -> (String, String) {
        let new = if self.new_args.is_empty() {
            self.new_path.clone()
        } else {
            format!("{}<{}>", self.new_path, self.new_args.join(", "))
        };
        (self.old.clone(), new)
    }
}

/// The definitions of the locals of a text: the element and the value of each `_k = …` (a
/// statement or a call).
fn definitions(mir: &Mir) -> BTreeMap<usize, (usize, String)> {
    let mut out = BTreeMap::new();
    for (index, (text, _)) in mir.elements.iter().enumerate() {
        let Some((place, len)) = parse_place(text) else { continue };
        if !place.projs.is_empty() || place.root == 0 {
            continue;
        }
        if let Some(value) = text[len..].strip_prefix(" = ") {
            let value = value.split(" -> [").next().unwrap_or(value);
            out.entry(place.root).or_insert((index, value.to_string()));
        }
    }
    out
}

/// The old places that a value reads (the projections of each place of `_1`), through the
/// definitions of the locals. `whole`: the value reads `_1` as a whole.
fn reads(value: &str, defs: &BTreeMap<usize, (usize, String)>, depth: usize, out: &mut BTreeSet<Vec<Proj>>, whole: &mut bool) {
    if depth > 16 {
        *whole = true;
        return;
    }
    let mut at = 0;
    while at < value.len() {
        let rest = &value[at..];
        if (rest.starts_with('(') || rest.starts_with('_'))
            && path_start(value, at)
            && let Some((place, len)) = parse_place(rest)
        {
            if place.root == 1 {
                if place.projs.iter().all(|proj| matches!(proj, Proj::Deref)) {
                    *whole = true;
                } else {
                    out.insert(place.projs.clone());
                }
            } else if let Some((_, def)) = defs.get(&place.root) {
                reads(def, defs, depth + 1, out, whole);
            }
            at += len;
            continue;
        }
        at += rest.chars().next().map_or(1, char::len_utf8);
    }
}

/// The class of the operand of a new field.
enum Class {
    Maps(Vec<Proj>),
    /// [R106.3-2] A borrow of a part of the old value (`&mut old.f`): the field maps through
    /// the borrow.
    Borrow(Vec<Proj>),
    Nested(Agg),
    New(String),
    Computed(String),
}

/// [R106.3-2] The old place that an operand borrows: `&mut P` or `&shared P` of a place of `_1`, also
/// through locals and reborrows (`_3 = &mut (*_2)`, `_2 = &mut (_1.f: T)`).
fn borrow_of(operand: &str, defs: &BTreeMap<usize, (usize, String)>, depth: usize) -> Option<Vec<Proj>> {
    if depth > 16 {
        return None;
    }
    let operand = bare(operand);
    if let Some(inner) = operand.strip_prefix("&mut ").or_else(|| operand.strip_prefix("&shared ")) {
        let (place, len) = parse_place(inner)?;
        if len != inner.len() {
            return None;
        }
        if place.root == 1 {
            return (!place.projs.is_empty()).then_some(place.projs);
        }
        if place.projs == [Proj::Deref] {
            let (_, def) = defs.get(&place.root)?;
            return borrow_of(def, defs, depth + 1);
        }
        return None;
    }
    // [R106.3-4] `same_item(V)` of the prelude: the same type in the other version.
    if let Some(at) = operand.find("same_item::<")
        && operand.starts_with("const ")
        && let Some(close) = closing(operand, at + "same_item::".len())
    {
        let args = split_top(&operand[at + "same_item::<".len()..close]);
        let call = operand[close..].find("}(").map(|open| close + open + 1)?;
        let end = closing(operand, call)?;
        let [from, to] = args.as_slice() else { return None };
        if strip_facade(from) != strip_facade(to) {
            return None;
        }
        SAME_ITEMS.with(|list| list.borrow_mut().push(strip_facade(to)));
        return borrow_of(&operand[call + 1..end], defs, depth + 1);
    }
    let (place, len) = parse_place(operand)?;
    if len != operand.len() || !place.projs.is_empty() || place.root == 1 {
        return None;
    }
    let (_, def) = defs.get(&place.root)?;
    borrow_of(def, defs, depth + 1)
}

thread_local! {
    /// [R106.3-4] The type texts that `same_item` gives in the table that the thread reads.
    static SAME_ITEMS: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// [R106.3-4] True if the step does not change the declaration of a type text in the two trees:
/// each item whose name is a word of the text, or a word of the text of such an item (to a depth
/// of 8), has the same token text in the two trees. A name of no item (a type of another crate,
/// a type parameter) adds nothing.
fn same_declarations(text: &str, trees: [&Workspace; 2]) -> Result<(), String> {
    let words = |text: &str| -> Vec<String> {
        text.split(|c: char| !(c.is_alphanumeric() || c == '_'))
            .filter(|word| word.chars().next().is_some_and(char::is_uppercase))
            .map(str::to_string)
            .collect()
    };
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut todo: Vec<(String, usize)> = words(text).into_iter().map(|word| (word, 0)).collect();
    while let Some((word, depth)) = todo.pop() {
        if depth > 8 || !seen.insert(word.clone()) {
            continue;
        }
        for (path, item) in trees[0].items.iter().filter(|(path, item)| {
            path.rsplit("::").next() == Some(word.as_str()) && matches!(item.kind, ItemKind::Struct | ItemKind::Enum | ItemKind::Type)
        }) {
            match trees[1].items.get(path) {
                Some(other) if other.text == item.text => todo.extend(words(&item.text).into_iter().map(|word| (word, depth + 1))),
                _ => {
                    return Err(format!(
                        "`same_item` of `{text}`: the step changes the declaration of `{path}` ({RULE_SAME_ITEM})"
                    ));
                }
            }
        }
    }
    Ok(())
}

fn classify(operand: &str, defs: &BTreeMap<usize, (usize, String)>, depth: usize) -> Class {
    if let Some(projs) = borrow_of(operand, defs, 0) {
        return Class::Borrow(projs);
    }
    let operand = bare(operand);
    if let Some(constant) = operand.strip_prefix("const ") {
        let constant = strip_facade(constant);
        // A long constant (the bytes of a string) shows its type.
        let shown = match constant.split_once(" = ") {
            Some((ty, _)) if constant.chars().count() > 40 => format!("a constant of the type `{ty}`"),
            _ => format!("the constant `{constant}`"),
        };
        return Class::New(shown);
    }
    if let Some((place, len)) = parse_place(operand)
        && len == operand.len()
    {
        if place.root == 1 {
            return Class::Maps(place.projs);
        }
        if place.projs.is_empty()
            && depth < 16
            && let Some((_, def)) = defs.get(&place.root)
        {
            if let Some((agg, len)) = parse_agg(def)
                && len == def.len()
                && !agg.path.is_empty()
            {
                return Class::Nested(agg);
            }
            if parse_place(bare(def)).is_some_and(|(_, len)| len == bare(def).len()) {
                return classify(def, defs, depth + 1);
            }
        }
    }
    let mut read = BTreeSet::new();
    let mut whole = false;
    reads(operand, defs, 0, &mut read, &mut whole);
    if read.is_empty() && !whole {
        // A value that reads no part of the old value: a call with no input (a default) or an
        // operation of constants.
        let callee = defs
            .get(&parse_place(operand).map_or(usize::MAX, |(place, _)| place.root))
            .and_then(|(_, def)| {
                def.find('{')
                    .and_then(|open| closing(def, open).map(|close| strip_facade(&def[open + 1..close])))
            });
        return Class::New(match callee {
            Some(callee) => format!("a call with no input: `{callee}`"),
            None => "a value that reads no part of the old value".to_string(),
        });
    }
    let fields: Vec<String> = read.iter().map(|projs| format!("`{}`", chain_text(&strip_projs(projs)))).collect();
    Class::Computed(if whole {
        "from the whole old value".to_string()
    } else {
        format!("from {}", fields.join(", "))
    })
}

fn strip_projs(projs: &[Proj]) -> Vec<Proj> {
    projs
        .iter()
        .map(|proj| match proj {
            Proj::Field(name, ty) => Proj::Field(strip_facade(name), strip_facade(ty)),
            Proj::Down(variant) => Proj::Down(strip_facade(variant)),
            Proj::Deref => Proj::Deref,
        })
        .collect()
}

/// The old variant of each block of a conversion that a `match` on the old value reaches: the
/// arms of a `switchInt` on `discriminant(_1)`, through the blocks that one arm only reaches.
fn arm_variants(mir: &Mir, defs: &BTreeMap<usize, (usize, String)>) -> BTreeMap<usize, String> {
    let mut out: BTreeMap<usize, Option<String>> = BTreeMap::new();
    for (text, _) in &mir.elements {
        let Some(rest) = text.strip_prefix("switchInt(") else { continue };
        let Some((place, _)) = parse_place(rest) else { continue };
        if defs.get(&place.root).is_none_or(|(_, def)| def != "discriminant(_1)") {
            continue;
        }
        let Some(open) = text.find(" -> [") else { continue };
        for arm in split_top(text[open + 5..].trim_end_matches(']')) {
            let Some((variant, target)) = arm.rsplit_once(": bb") else { continue };
            if variant == "otherwise" {
                continue;
            }
            let Ok(start) = target.parse::<usize>() else { continue };
            let mut todo = vec![start];
            let mut seen = BTreeSet::new();
            while let Some(block) = todo.pop() {
                if !seen.insert(block) {
                    continue;
                }
                let slot = out.entry(block).or_insert_with(|| Some(variant.to_string()));
                if slot.as_deref() != Some(variant) {
                    *slot = None;
                }
                let Some(last) = mir.blocks.get(&block).and_then(|list| list.last()) else {
                    continue;
                };
                let last = &mir.elements[*last].0;
                if let Some(next) = last.strip_prefix("goto -> bb").and_then(|rest| rest.parse::<usize>().ok()) {
                    todo.push(next);
                }
            }
        }
    }
    out.into_iter()
        .filter_map(|(block, variant)| Some((block, strip_facade(&variant?))))
        .collect()
}

/// The fields of a type of a tree, in the order of the printer (by name), by variant (empty: a
/// struct); `None` if the tree has no such type.
fn tree_fields(tree: &Workspace, path: &str) -> Option<BTreeMap<String, Vec<String>>> {
    let item = tree.items.get(path)?;
    let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
    match item.kind {
        ItemKind::Struct => {
            let prefix = format!("{path}.");
            out.insert(
                String::new(),
                tree.items
                    .range(prefix.clone()..)
                    .take_while(|(key, _)| key.starts_with(&prefix))
                    .filter(|(_, item)| item.kind == ItemKind::Field)
                    .map(|(key, _)| key.clone())
                    .collect(),
            );
        }
        ItemKind::Enum => {
            for variant in &item.members {
                let at = format!("{path}::{variant}");
                let prefix = format!("{at}.");
                out.insert(
                    at.clone(),
                    tree.items
                        .range(prefix.clone()..)
                        .take_while(|(key, _)| key.starts_with(&prefix))
                        .filter(|(_, item)| item.kind == ItemKind::Field)
                        .map(|(key, _)| key.clone())
                        .collect(),
                );
            }
        }
        _ => return None,
    }
    for list in out.values_mut() {
        list.sort();
    }
    Some(out)
}

/// [R103.2-1] The field table and the map of a conversion function (its canonical MIR text,
/// with each item by the path of its definition).
pub(crate) fn read_table(text: &str, trees: [&Workspace; 2]) -> Result<TypeMap, String> {
    // [R106.3-3] A conversion in the direction that the code allows: from a reference to a value
    // of the new tree to a value of the old tree (the old value holds references to the parts of
    // the new value). The parameter is the place that the old value views: the table reads it as
    // a value (`(*_1)` is `_1`), with the two trees in the other order.
    let mir = parse_mir(text);
    let param = mir.locals.get(&1).cloned().unwrap_or_default();
    if mir.args == 1 && param.starts_with('&') && param.contains("after::") && !mir.ret.trim_start().starts_with('&') && mir.ret.contains("before::")
    {
        let plain = param.trim_start_matches('&').trim_start().trim_start_matches("mut ").to_string();
        let viewed = text.replacen(&format!("_1: {param}"), &format!("_1: {plain}"), 1).replace("(*_1)", "_1");
        let mut map = read_forward(&viewed, [trees[1], trees[0]])?;
        map.reversed = true;
        return Ok(map);
    }
    read_forward(text, trees)
}

/// [R103.2-1] The field table of a conversion from the old value to the new value.
fn read_forward(text: &str, trees: [&Workspace; 2]) -> Result<TypeMap, String> {
    SAME_ITEMS.with(|list| list.borrow_mut().clear());
    let map = read_fields(text, trees)?;
    let same: Vec<String> = SAME_ITEMS.with(|list| std::mem::take(&mut *list.borrow_mut()));
    for ty in same {
        same_declarations(&ty, trees)?;
    }
    Ok(map)
}

/// The field table of a conversion (`read_forward`).
fn read_fields(text: &str, trees: [&Workspace; 2]) -> Result<TypeMap, String> {
    let mir = parse_mir(text);
    if mir.args != 1 {
        return Err(format!(
            "the conversion has {} parameter(s): it has one, the old value ({RULE_FORM})",
            mir.args
        ));
    }
    let old = strip_facade(mir.locals.get(&1).map_or("", String::as_str));
    let new = strip_facade(&mir.ret);
    let Some((new_path, new_args)) = type_path(&new) else {
        return Err(format!("the new type `{new}` is not a struct or an enum of the new tree ({RULE_FORM})"));
    };
    if old.starts_with('&') || new.starts_with('&') {
        return Err(format!(
            "the old value `{old}` is a reference: the conversion takes the old value ({RULE_FORM})"
        ));
    }
    let holes = generic_names(text);
    let defs = definitions(&mir);
    let arms = arm_variants(&mir, &defs);
    let mut map = TypeMap {
        new_path: new_path.clone(),
        new_args,
        old: old.clone(),
        holes,
        ..TypeMap::default()
    };
    // The fields of the old type.
    if let Some(parts) = tuple_parts(&old) {
        map.old_fields
            .insert(String::new(), (0..parts.len()).map(|index| index.to_string()).collect());
    } else if let Some((old_path, _)) = type_path(&old) {
        match tree_fields(trees[0], &old_path) {
            Some(fields) => map.old_fields = fields,
            None => {
                return Err(format!(
                    "the old type `{old}` is not a tuple, a struct, or an enum of the old tree ({RULE_FORM})"
                ));
            }
        }
    } else {
        return Err(format!("the old type `{old}` is not a tuple, a struct, or an enum ({RULE_FORM})"));
    }
    let Some(new_fields) = tree_fields(trees[1], &new_path) else {
        return Err(format!("the new type `{new}` is not a struct or an enum of the new tree ({RULE_FORM})"));
    };
    // The results: each `_0 = …`.
    let mut produced: BTreeSet<String> = BTreeSet::new();
    let mut mapped_old: BTreeSet<Vec<Proj>> = BTreeSet::new();
    let mut lines: Vec<(Vec<Proj>, Line)> = Vec::new();
    let mut variant_ok: BTreeMap<String, (Option<String>, bool)> = BTreeMap::new();
    for (index, (element, block)) in mir.elements.iter().enumerate() {
        let Some(value) = element.strip_prefix("_0 = ") else { continue };
        let value = value.split(" -> [").next().unwrap_or(value);
        let agg = match parse_agg(value) {
            Some((agg, len)) if len == value.len() => Some(agg),
            _ => match classify(value, &defs, 0) {
                Class::Nested(agg) => Some(agg),
                _ => None,
            },
        };
        let Some(agg) = agg.filter(|agg| strip_facade(&agg.path) == new_path) else {
            return Err(format!(
                "the result of the conversion is not a value of `{new}` made at its place (`_0 = {}`): Semilla reads the fields of a struct or a variant expression ({RULE_TABLE})",
                strip_facade(value)
            ));
        };
        let variant = agg.variant.as_ref().map(|variant| strip_facade(variant));
        let key = variant.clone().unwrap_or_default();
        if !produced.insert(key.clone()) {
            return Err(format!(
                "the conversion makes the variant `{key}` at two places: Semilla reads one place for each variant ({RULE_TABLE})"
            ));
        }
        let old_variant = arms.get(block).cloned();
        let mut all = true;
        // The leaves of the aggregate (a nested struct expression gives a chain).
        let mut todo: Vec<(Vec<Proj>, Agg)> = vec![(variant.iter().map(|variant| Proj::Down(variant.clone())).collect(), agg)];
        while let Some((prefix, agg)) = todo.pop() {
            for (name, operand) in &agg.fields {
                let mut chain = prefix.clone();
                chain.push(Proj::Field(strip_facade(name), String::new()));
                let shown = chain_text(&chain);
                match classify(operand, &defs, 0) {
                    Class::Nested(inner) => todo.push((chain, inner)),
                    Class::Maps(old_projs) => {
                        let old_projs = strip_projs(&old_projs);
                        // A second new field of one old field, or of a part of it, is no map.
                        let overlap = mapped_old
                            .iter()
                            .any(|known| known.starts_with(&old_projs) || old_projs.starts_with(known));
                        let down_ok = match (&old_variant, old_projs.first()) {
                            (Some(arm), Some(Proj::Down(down))) => down == arm,
                            (Some(_), _) => old_projs.is_empty(),
                            (None, Some(Proj::Down(_))) => false,
                            (None, _) => true,
                        };
                        if overlap || !down_ok {
                            all = false;
                            let detail = if overlap {
                                format!("a second copy of `{}`", old_text(&old, &old_projs))
                            } else {
                                format!("from `{}` in another arm", old_text(&old, &old_projs))
                            };
                            lines.push((
                                chain,
                                Line {
                                    new: shown,
                                    old: String::new(),
                                    kind: "computed".into(),
                                    detail,
                                },
                            ));
                        } else {
                            mapped_old.insert(old_projs.clone());
                            lines.push((
                                chain.clone(),
                                Line {
                                    new: shown,
                                    old: old_text(&old, &old_projs),
                                    kind: "maps".into(),
                                    detail: String::new(),
                                },
                            ));
                            map.chains.push(Chain {
                                new: chain,
                                old: old_projs,
                                borrow: false,
                            });
                        }
                    }
                    Class::Borrow(old_projs) => {
                        // [R106.3-2] A field that is a reference to an old field maps through the
                        // borrow; a second reference to the same old field is an alias: no map.
                        let old_projs = strip_projs(&old_projs);
                        let overlap = mapped_old
                            .iter()
                            .any(|known| known.starts_with(&old_projs) || old_projs.starts_with(known));
                        if overlap || old_projs.is_empty() || matches!(old_projs.first(), Some(Proj::Down(_))) {
                            all = false;
                            let detail = if overlap {
                                format!("a second reference to `{}`: an alias", old_text(&old, &old_projs))
                            } else {
                                "a reference to the whole old value".to_string()
                            };
                            lines.push((
                                chain,
                                Line {
                                    new: shown,
                                    old: String::new(),
                                    kind: "computed".into(),
                                    detail,
                                },
                            ));
                        } else {
                            mapped_old.insert(old_projs.clone());
                            lines.push((
                                chain.clone(),
                                Line {
                                    new: shown,
                                    old: old_text(&old, &old_projs),
                                    kind: "maps".into(),
                                    detail: format!("through a borrow ({RULE_BORROW})"),
                                },
                            ));
                            map.chains.push(Chain {
                                new: chain,
                                old: old_projs,
                                borrow: true,
                            });
                        }
                    }
                    Class::New(detail) => {
                        all = false;
                        lines.push((
                            chain,
                            Line {
                                new: shown,
                                old: String::new(),
                                kind: "new".into(),
                                detail,
                            },
                        ));
                    }
                    Class::Computed(detail) => {
                        all = false;
                        lines.push((
                            chain,
                            Line {
                                new: shown,
                                old: String::new(),
                                kind: "computed".into(),
                                detail,
                            },
                        ));
                    }
                }
            }
        }
        variant_ok.insert(key, (old_variant, all));
        let _ = index;
    }
    if produced.is_empty() {
        return Err(format!(
            "the conversion makes no value of `{new}`: each path of its code ends before a result ({RULE_TABLE})"
        ));
    }
    // A variant of the new type that no old value converts to.
    for variant in new_fields.keys().filter(|variant| !variant.is_empty() && !produced.contains(*variant)) {
        lines.push((
            vec![Proj::Down(variant.clone())],
            Line {
                new: variant.clone(),
                old: String::new(),
                kind: "new".into(),
                detail: "no old value converts to this variant".into(),
            },
        ));
    }
    // [R103.2-1] Each field of the old type that the conversion does not read is dropped.
    let mut read = BTreeSet::new();
    let mut whole = false;
    for (element, _) in &mir.elements {
        reads(element, &BTreeMap::new(), 0, &mut read, &mut whole);
    }
    let read: Vec<Vec<Proj>> = read.iter().map(|projs| strip_projs(projs)).collect();
    if !whole {
        for (variant, fields) in &map.old_fields {
            for field in fields {
                let field_proj = Proj::Field(field.clone(), String::new());
                let is_read = read.iter().any(|projs| {
                    let skip = usize::from(matches!(projs.first(), Some(Proj::Down(down)) if down == variant));
                    (variant.is_empty() || skip == 1)
                        && projs
                            .get(skip)
                            .is_some_and(|proj| matches!((proj, &field_proj), (Proj::Field(a, _), Proj::Field(b, _)) if a == b))
                });
                if !is_read {
                    let shown = if variant.is_empty() {
                        old_text(&old, &[Proj::Field(field.clone(), String::new())])
                    } else {
                        field.clone()
                    };
                    lines.push((
                        Vec::new(),
                        Line {
                            new: String::new(),
                            old: shown,
                            kind: "dropped".into(),
                            detail: "the conversion does not read it".into(),
                        },
                    ));
                }
            }
        }
    }
    // The variants that map: each field of the old variant and of the new variant maps.
    for (new_variant, (old_variant, all)) in &variant_ok {
        if new_variant.is_empty() || !*all {
            continue;
        }
        let Some(old_variant) = old_variant else { continue };
        let old_count = map.old_fields.get(old_variant).map_or(0, Vec::len);
        let mapped = map
            .chains
            .iter()
            .filter(|chain| chain.new.first() == Some(&Proj::Down(new_variant.clone())))
            .count();
        if old_count == mapped {
            map.variants.push((new_variant.clone(), old_variant.clone()));
        }
    }
    for (number, (chain, line)) in lines.iter().enumerate() {
        if line.kind != "maps" && !chain.is_empty() {
            map.blocked.push((chain.clone(), number));
        }
    }
    map.lines = lines.into_iter().map(|(_, line)| line).collect();
    if map.lines.is_empty() {
        return Err(format!("the conversion gives no field of `{new}` ({RULE_TABLE})"));
    }
    Ok(map)
}

/// The text of an old field for the reader: `.0` of a tuple, `shop::Pos.line`.
fn old_text(old: &str, projs: &[Proj]) -> String {
    if projs.is_empty() {
        return "the whole old value".to_string();
    }
    let text = chain_text(projs);
    if tuple_parts(old).is_some() { format!("{old}{text}") } else { text }
}

// ---------------------------------------------------------------------------------------------
// The new code in the old names (R103.3-1).

/// Why an element does not follow: the line of the table that it uses, or no line.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Miss {
    Line(usize),
    Other,
}

impl TypeMap {
    /// [R103.3-1] The old type of a new type text, with the holes bound (`bits::Bits<u8>` →
    /// `(u8, usize)`); `None` if the text is not the new type with arguments that fit.
    fn old_of(&self, args: &[String]) -> Option<String> {
        if args.len() != self.new_args.len() {
            return None;
        }
        let mut binding: BTreeMap<String, String> = BTreeMap::new();
        for (pattern, value) in self.new_args.iter().zip(args) {
            let value = self.types_back(value);
            if self.holes.contains(pattern) {
                if binding.get(pattern).is_some_and(|known| *known != value) {
                    return None;
                }
                binding.insert(pattern.clone(), value);
            } else if *pattern != value {
                return None;
            }
        }
        Some(replace_words(&self.old, &binding))
    }

    /// [R103.3-1] Each new type text of a text in the old names (not a field name, not a path
    /// of a method, not an aggregate).
    fn types_back(&self, text: &str) -> String {
        let mut out = String::with_capacity(text.len());
        let mut at = 0;
        while at < text.len() {
            if path_start(text, at) && text[at..].starts_with(&self.new_path) {
                let end = at + self.new_path.len();
                let next = text.as_bytes().get(end).copied();
                let path_goes_on = next.is_some_and(|c| ident(c) || c == b'.') || text[end..].starts_with("::");
                let before = text[..at].trim_end();
                let aggregate = before.ends_with("adt") || before.ends_with("variant");
                if !path_goes_on && !aggregate {
                    let (args, len) = if next == Some(b'<') {
                        match closing(text, end) {
                            Some(close) => (split_top(&text[end + 1..close]), close + 1 - at),
                            None => (Vec::new(), usize::MAX),
                        }
                    } else {
                        (Vec::new(), self.new_path.len())
                    };
                    if len != usize::MAX
                        && let Some(old) = self.old_of(&args)
                    {
                        out.push_str(&old);
                        at += len;
                        continue;
                    }
                }
            }
            let c = text[at..].chars().next().unwrap_or(' ');
            out.push(c);
            at += c.len_utf8();
        }
        out
    }

    /// [R103.3-3] True if the source text of a part of a signature (a parameter type, the result,
    /// a bound, a `where` clause) is equal to the old text under the map of the names: each
    /// path that ends with the name of the new type, with its arguments, is the old type. A
    /// part with no compiled code (a bound) follows only by this rule and the compiled
    /// signature.
    fn text_follows(&self, old: &str, new: &str) -> bool {
        // The tokens with a space only between two words.
        let plain = |text: &str| -> String {
            let chars: Vec<char> = text.chars().collect();
            let mut out = String::new();
            for (at, c) in chars.iter().enumerate() {
                if c.is_whitespace() {
                    let next = chars[at..].iter().find(|c| !c.is_whitespace());
                    let word = |c: &char| c.is_alphanumeric() || *c == '_';
                    if out.chars().last().is_some_and(|last| word(&last)) && next.is_some_and(word) && !out.ends_with(' ') {
                        out.push(' ');
                    }
                    continue;
                }
                out.push(*c);
            }
            out
        };
        let (old, new) = (plain(old), plain(new));
        let name = self.new_path.rsplit("::").next().unwrap_or(&self.new_path).to_string();
        let mut out = String::new();
        let mut at = 0;
        let bytes = new.as_bytes();
        let mut changed = false;
        while at < new.len() {
            if path_start(&new, at) && ident(bytes[at]) {
                let end = new[at..]
                    .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == ':'))
                    .map_or(new.len(), |len| at + len);
                let path = &new[at..end];
                let last = path.rsplit("::").next().unwrap_or(path);
                // A path of the new type: its last part is the name of the new type, and the
                // path is a part of the definition path (`Bits`, `bits::Bits`).
                if last == name && self.new_path.ends_with(path) {
                    let (args, len) = if new[end..].starts_with('<') {
                        match closing(&new, end) {
                            Some(close) => (split_top(&new[end + 1..close].replace(',', ", ")), close + 1 - end),
                            None => return false,
                        }
                    } else {
                        (Vec::new(), 0)
                    };
                    let args: Vec<String> = args.iter().map(|arg| arg.replace(", ", ",")).collect();
                    let Some(old_type) = self.old_of(&args) else { return false };
                    out.push_str(&plain(&strip_paths(&old_type)));
                    at = end + len;
                    changed = true;
                    continue;
                }
                out.push_str(path);
                at = end;
                continue;
            }
            out.push(bytes[at] as char);
            at += 1;
        }
        changed && plain(&out) == old
    }

    /// The new variant of a variant text, in the old names.
    fn variant_back(&self, variant: &str) -> Option<String> {
        self.variants.iter().find(|(new, _)| new == variant).map(|(_, old)| old.clone())
    }

    /// True if a variant or a field name is a part of the new type.
    fn of_new(&self, name: &str) -> bool {
        name.starts_with(&format!("{}.", self.new_path)) || name.starts_with(&format!("{}::", self.new_path))
    }

    /// [R103.3-1] A place of the new code in the old names.
    fn place_back(&self, place: &Place) -> Result<Place, Miss> {
        let mut out = Place {
            root: place.root,
            projs: Vec::new(),
        };
        let mut at = 0;
        while at < place.projs.len() {
            let proj = &place.projs[at];
            let new_part = match proj {
                Proj::Field(name, _) => self.of_new(name),
                Proj::Down(variant) => self.of_new(variant),
                Proj::Deref => false,
            };
            if !new_part {
                out.projs.push(match proj {
                    Proj::Field(name, ty) => Proj::Field(name.clone(), self.types_back(ty)),
                    other => other.clone(),
                });
                at += 1;
                continue;
            }
            // The longest chain that the projections start with.
            let fits = |chain: &[Proj]| chain.len() <= place.projs.len() - at && chain.iter().zip(&place.projs[at..]).all(|(a, b)| same_step(a, b));
            if let Some(chain) = self.chains.iter().filter(|chain| fits(&chain.new)).max_by_key(|chain| chain.new.len()) {
                // [R106.3-2] A reference field maps only through the reference: the step after it
                // is a dereference. A read of the reference itself is a second path to the old
                // field (an alias): no map.
                if chain.borrow {
                    if place.projs.get(at + chain.new.len()) != Some(&Proj::Deref) {
                        return Err(Miss::Other);
                    }
                    // The type of the old field is the type behind the reference, as the printer of
                    // the body gives it.
                    let behind = match place.projs.get(at + chain.new.len() - 1) {
                        Some(Proj::Field(_, ty)) => ty.strip_prefix("&mut ").or_else(|| ty.strip_prefix('&')).map(|ty| self.types_back(ty)),
                        _ => None,
                    };
                    let count = chain.old.len();
                    for (index, step) in chain.old.iter().enumerate() {
                        out.projs.push(match (step, &behind) {
                            (Proj::Field(name, _), Some(ty)) if index + 1 == count => Proj::Field(name.clone(), ty.clone()),
                            (other, _) => other.clone(),
                        });
                    }
                    at += chain.new.len() + 1;
                    continue;
                }
                let last_ty = match place.projs.get(at + chain.new.len() - 1) {
                    Some(Proj::Field(_, ty)) => self.types_back(ty),
                    _ => String::new(),
                };
                let count = chain.old.len();
                for (index, step) in chain.old.iter().enumerate() {
                    out.projs.push(match step {
                        Proj::Field(name, ty) if index + 1 == count => {
                            Proj::Field(name.clone(), if last_ty.is_empty() { ty.clone() } else { last_ty.clone() })
                        }
                        // An inner step of an old chain with a hole in its type: the bound type
                        // is not known here, so the element does not follow.
                        Proj::Field(_, ty)
                            if self
                                .holes
                                .iter()
                                .any(|hole| replace_words(ty, &BTreeMap::from([(hole.clone(), String::new())])) != *ty) =>
                        {
                            return Err(Miss::Other);
                        }
                        other => other.clone(),
                    });
                }
                at += chain.new.len();
                continue;
            }
            if let Some((_, line)) = self.blocked.iter().filter(|(chain, _)| fits(chain)).max_by_key(|(chain, _)| chain.len()) {
                return Err(Miss::Line(*line));
            }
            // A downcast alone: the variant maps when each of its fields maps.
            if let Proj::Down(variant) = proj
                && let Some(old) = self.variant_back(variant)
            {
                out.projs.push(Proj::Down(old));
                at += 1;
                continue;
            }
            // A part of a nested new field (a read of the whole nested value): no map.
            return Err(self
                .blocked
                .iter()
                .find(|(chain, _)| chain.first().is_some_and(|first| same_step(first, proj)))
                .map_or(Miss::Other, |(_, line)| Miss::Line(*line)));
        }
        Ok(out)
    }

    /// [R103.3-1] An aggregate of the new type in the old names (its operands are already in the
    /// old names).
    fn agg_back(&self, agg: &Agg) -> Result<String, Miss> {
        // The leaves of the aggregate: a nested aggregate of a chain gives its fields.
        let mut leaves: Vec<(Vec<Proj>, String)> = Vec::new();
        let start: Vec<Proj> = agg.variant.iter().map(|variant| Proj::Down(variant.clone())).collect();
        let mut todo: Vec<(Vec<Proj>, Agg)> = vec![(start, agg.clone())];
        while let Some((prefix, current)) = todo.pop() {
            for (name, operand) in &current.fields {
                let mut chain = prefix.clone();
                chain.push(Proj::Field(name.clone(), String::new()));
                let deeper = self
                    .chains
                    .iter()
                    .any(|known| known.new.len() > chain.len() && known.new.iter().zip(&chain).all(|(a, b)| same_step(a, b)));
                if deeper
                    && let Some((inner, len)) = parse_agg(operand)
                    && len == operand.len()
                {
                    todo.push((chain, inner));
                    continue;
                }
                leaves.push((chain, operand.clone()));
            }
        }
        let mut old_variant: Option<String> = None;
        let mut fields: BTreeMap<String, String> = BTreeMap::new();
        let mut whole: Option<String> = None;
        for (chain, operand) in &leaves {
            let Some(found) = self
                .chains
                .iter()
                .find(|known| known.new.len() == chain.len() && known.new.iter().zip(chain).all(|(a, b)| same_step(a, b)))
            else {
                return Err(self
                    .blocked
                    .iter()
                    .find(|(blocked, _)| blocked.len() == chain.len() && blocked.iter().zip(chain).all(|(a, b)| same_step(a, b)))
                    .map_or(Miss::Other, |(_, line)| Miss::Line(*line)));
            };
            match found.old.as_slice() {
                [] => whole = Some(operand.clone()),
                [Proj::Field(name, _)] => {
                    fields.insert(name.clone(), operand.clone());
                }
                [Proj::Down(variant), Proj::Field(name, _)] => {
                    if old_variant.as_ref().is_some_and(|known| known != variant) {
                        return Err(Miss::Other);
                    }
                    old_variant = Some(variant.clone());
                    fields.insert(name.clone(), operand.clone());
                }
                _ => return Err(Miss::Other),
            }
        }
        if let Some(whole) = whole {
            return if leaves.len() == 1 { Ok(whole) } else { Err(Miss::Other) };
        }
        // A unit variant: the variant map gives the old variant.
        if leaves.is_empty()
            && let Some(variant) = &agg.variant
        {
            old_variant = Some(self.variant_back(variant).ok_or(Miss::Other)?);
        }
        let key = old_variant.clone().unwrap_or_default();
        let want = self.old_fields.get(&key).ok_or(Miss::Other)?;
        if want.len() != fields.len() || want.iter().any(|field| !fields.contains_key(field)) {
            // An old field that the new value does not give: a dropped line.
            let dropped = self.lines.iter().position(|line| line.kind == "dropped");
            return Err(dropped.map_or(Miss::Other, Miss::Line));
        }
        let args: Vec<String> = agg.args.iter().map(|arg| self.types_back(arg)).collect();
        let old_type = self.old_of(&args).ok_or(Miss::Other)?;
        if tuple_parts(&old_type).is_some() {
            let operands: Vec<String> = (0..fields.len())
                .map(|index| fields.get(&index.to_string()).cloned().unwrap_or_default())
                .collect();
            return Ok(format!("tuple({})", operands.join(", ")));
        }
        let (path, old_args) = type_path(&old_type).ok_or(Miss::Other)?;
        let mut names: Vec<&String> = fields.keys().collect();
        names.sort();
        Ok(print_agg(&Agg {
            path,
            args: old_args,
            variant: old_variant,
            fields: names.into_iter().map(|name| (name.clone(), fields[name].clone())).collect(),
        }))
    }

    /// [R103.3-1] An element (or any text of the canonical form) of the new code in the old
    /// names: the aggregates, then the places, then the type texts and the variants of the
    /// switches.
    fn back(&self, text: &str) -> Result<String, Miss> {
        let mut out = String::with_capacity(text.len());
        let mut at = 0;
        while at < text.len() {
            let rest = &text[at..];
            if path_start(text, at) {
                if (rest.starts_with("adt ") || rest.starts_with("tuple("))
                    && let Some((agg, len)) = parse_agg(rest)
                {
                    let mut inner = agg.clone();
                    for field in &mut inner.fields {
                        field.1 = self.back(&field.1)?;
                    }
                    if self.of_new(&format!("{}.", agg.path)) && agg.path == self.new_path {
                        out.push_str(&self.agg_back(&inner)?);
                    } else {
                        inner.args = inner.args.iter().map(|arg| self.types_back(arg)).collect();
                        out.push_str(&print_agg(&inner));
                    }
                    at += len;
                    continue;
                }
                if (rest.starts_with('(') || rest.starts_with('_'))
                    && let Some((place, len)) = parse_place(rest)
                    && !place.projs.is_empty()
                {
                    out.push_str(&print_place(&self.place_back(&place)?));
                    at += len;
                    continue;
                }
            }
            // A variant of a switch arm (`[shop::Ev::Close: bb3`).
            if (text[..at].ends_with('[') || text[..at].ends_with(", "))
                && text.starts_with("switchInt(")
                && let Some(colon) = rest.find(": bb")
                && self.of_new(&rest[..colon])
            {
                out.push_str(&self.variant_back(&rest[..colon]).ok_or(Miss::Other)?);
                at += colon;
                continue;
            }
            let c = rest.chars().next().unwrap_or(' ');
            out.push(c);
            at += c.len_utf8();
        }
        Ok(self.types_back(&out))
    }
}

/// A type text with each path cut to its last part (`std::string::String` → `String`), for a
/// compare with a text of the source.
fn strip_paths(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    while at < text.len() {
        if path_start(text, at) && ident(text.as_bytes()[at]) {
            let end = text[at..]
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == ':'))
                .map_or(text.len(), |len| at + len);
            out.push_str(text[at..end].rsplit("::").next().unwrap_or(""));
            at = end;
            continue;
        }
        let c = text[at..].chars().next().unwrap_or(' ');
        out.push(c);
        at += c.len_utf8();
    }
    out
}

/// True if two projections are one step (the type of a field is not compared).
fn same_step(a: &Proj, b: &Proj) -> bool {
    match (a, b) {
        (Proj::Field(x, _), Proj::Field(y, _)) | (Proj::Down(x), Proj::Down(y)) => x == y,
        (Proj::Deref, Proj::Deref) => true,
        _ => false,
    }
}

// ---------------------------------------------------------------------------------------------
// The check of a body (R103.3-1, R103.3-3).

/// The most cells of the table of the common subsequence of one body pair (design 40.3 has the
/// same limit).
const MOST_CELLS: usize = 4_000_000;

/// The pairs of the longest common subsequence of two lists, in order.
fn lcs(a: &[String], b: &[String]) -> Vec<(usize, usize)> {
    let (len_a, len_b) = (a.len(), b.len());
    let mut table = vec![0u32; (len_a + 1) * (len_b + 1)];
    for i in (0..len_a).rev() {
        for j in (0..len_b).rev() {
            table[i * (len_b + 1) + j] = if a[i] == b[j] {
                table[(i + 1) * (len_b + 1) + j + 1] + 1
            } else {
                table[(i + 1) * (len_b + 1) + j].max(table[i * (len_b + 1) + j + 1])
            };
        }
    }
    let mut out = Vec::new();
    let (mut i, mut j) = (0, 0);
    while i < len_a && j < len_b {
        if a[i] == b[j] {
            out.push((i, j));
            i += 1;
            j += 1;
        } else if table[(i + 1) * (len_b + 1) + j] >= table[i * (len_b + 1) + j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    out
}

/// The text with each local number removed.
fn masked(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for (start, end, _) in locals_in(text) {
        out.push_str(&text[at..start]);
        out.push('_');
        at = end;
    }
    out.push_str(&text[at..]);
    out
}

/// The result of the check of one body pair.
#[derive(Clone, Debug, Default)]
pub(crate) struct BodyCheck {
    /// True if the new code names the new type.
    pub mentions: bool,
    /// The element indices of each side that are equal under the map (also the equal pairs of
    /// the table).
    pub equal: [BTreeSet<usize>; 2],
    /// The element indices of each side that differ under the map.
    pub differ: [BTreeSet<usize>; 2],
    /// True if the signature is equal under the map.
    pub signature: bool,
    /// True if the signature changes.
    pub signature_changes: bool,
    /// The lines of the table that each new element that differs uses.
    pub lines: BTreeMap<usize, usize>,
}

impl BodyCheck {
    /// True if the whole body is equal under the map.
    pub(crate) fn all(&self) -> bool {
        self.signature && self.differ[0].is_empty() && self.differ[1].is_empty()
    }
}

/// [R103.3-1] [R103.3-3] The check of a body pair: each element of the new body in the old
/// names, the fold of each aggregate into its one use, and the compare with the old element of
/// the alignment under a map of the locals.
pub(crate) fn check_body(map: &TypeMap, table: &MirTable) -> BodyCheck {
    // [R106.3-3] A conversion from the new value to the old value: the old code in the new names,
    // so the check reads the table with the two sides in the other order.
    if map.reversed {
        let swapped = MirTable {
            texts: [table.texts[1].clone(), table.texts[0].clone()],
            ranges: [table.ranges[1].clone(), table.ranges[0].clone()],
            pairs: table.pairs.iter().map(|(a, b, same)| (*b, *a, *same)).collect(),
            locals: table.locals.iter().map(|(a, b)| (*b, *a)).collect(),
            decls: [table.decls[1].clone(), table.decls[0].clone()],
            same: [table.same[1].clone(), table.same[0].clone()],
            moved: table.moved.iter().map(|(a, b)| (*b, *a)).collect(),
        };
        let forward = TypeMap {
            reversed: false,
            ..map.clone()
        };
        let mut found = check_body(&forward, &swapped);
        found.equal.swap(0, 1);
        found.differ.swap(0, 1);
        // A line of the table names an element of the old side here: no use of a new element.
        found.lines.clear();
        return found;
    }
    let mirs = [parse_mir(&table.texts[0]), parse_mir(&table.texts[1])];
    let mut result = BodyCheck {
        mentions: table.texts[1].contains(&map.new_path),
        ..BodyCheck::default()
    };
    if !result.mentions {
        return result;
    }
    let refs = map.chains.iter().any(|chain| chain.borrow);
    let sides = [fold(&mirs[0], refs), fold(&mirs[1], refs)];
    let back: Vec<Result<String, Miss>> = sides[1].0.iter().map(|text| map.back(text)).collect();
    let at = |side: usize| -> BTreeMap<usize, usize> {
        sides[side]
            .1
            .iter()
            .enumerate()
            .flat_map(|(folded, from)| from.iter().map(move |index| (*index, folded)))
            .collect()
    };
    let at = [at(0), at(1)];
    // The candidate pairs: the longest common subsequence of the texts with no local numbers
    // (the new text in the old names), in the order of the text; for a large body, the pairs of
    // the alignment after the fold.
    let keys: [Vec<String>; 2] = [
        sides[0].0.iter().map(|text| masked(text)).collect(),
        back.iter()
            .enumerate()
            .map(|(index, found)| found.as_ref().map_or_else(|_| format!("\u{0}{index}"), |text| masked(text)))
            .collect(),
    ];
    let candidates: Vec<(usize, usize)> = if keys[0].len().saturating_mul(keys[1].len()) <= MOST_CELLS {
        lcs(&keys[0], &keys[1])
    } else {
        let mut list: Vec<(usize, usize)> = Vec::new();
        for (old, new, _) in &table.pairs {
            if let (Some(a), Some(b)) = (at[0].get(old), at[1].get(new))
                && !list.contains(&(*a, *b))
            {
                list.push((*a, *b));
            }
        }
        list
    };
    // The map of the locals: the arguments and the result, the map of the table, then each pair
    // whose texts are equal with no local numbers.
    let mut forward: BTreeMap<usize, usize> = (0..=mirs[0].args.min(mirs[1].args)).map(|local| (local, local)).collect();
    let mut reverse: BTreeMap<usize, usize> = forward.iter().map(|(a, b)| (*b, *a)).collect();
    for (a, b) in &table.locals {
        if !forward.contains_key(a) && !reverse.contains_key(b) {
            forward.insert(*a, *b);
            reverse.insert(*b, *a);
        }
    }
    for (a, b) in &candidates {
        let Ok(new) = &back[*b] else { continue };
        let old = &sides[0].0[*a];
        if masked(old) != masked(new) {
            continue;
        }
        let (xs, ys) = (locals_in(old), locals_in(new));
        let mut trial = Vec::new();
        let fits = xs.iter().zip(&ys).all(|((_, _, x), (_, _, y))| match (forward.get(x), reverse.get(y)) {
            (Some(known), _) => known == y,
            (None, Some(_)) => false,
            (None, None) => {
                if !trial.iter().any(|(p, q): &(usize, usize)| p == x || q == y) {
                    trial.push((*x, *y));
                }
                trial.iter().all(|(p, q)| (p == x) == (q == y))
            }
        });
        if fits {
            for (x, y) in trial {
                forward.insert(x, y);
                reverse.insert(y, x);
            }
        }
    }
    // The types of the mapped locals: equal under the map.
    let bad: BTreeSet<usize> = forward
        .iter()
        .filter(|(a, b)| match (mirs[0].locals.get(a), mirs[1].locals.get(b)) {
            (Some(old), Some(new)) => *old != map.types_back(new),
            _ => false,
        })
        .map(|(a, _)| *a)
        .collect();
    let mut equal_folded: [BTreeSet<usize>; 2] = Default::default();
    for (a, b) in &candidates {
        let old = &sides[0].0[*a];
        match &back[*b] {
            Ok(new) => {
                let renamed: Option<String> = {
                    let mut out = String::new();
                    let mut last = 0;
                    let mut ok = true;
                    for (start, end, local) in locals_in(old) {
                        out.push_str(&old[last..start]);
                        match forward.get(&local) {
                            Some(partner) if !bad.contains(&local) => {
                                let _ = write!(out, "_{partner}");
                            }
                            _ => ok = false,
                        }
                        last = end;
                    }
                    out.push_str(&old[last..]);
                    ok.then_some(out)
                };
                if renamed.as_deref() == Some(new.as_str()) {
                    equal_folded[0].insert(*a);
                    equal_folded[1].insert(*b);
                }
            }
            Err(Miss::Line(line)) => {
                for index in &sides[1].1[*b] {
                    result.lines.insert(*index, *line);
                }
            }
            Err(Miss::Other) => {}
        }
    }
    for side in 0..2 {
        for (folded, from) in sides[side].1.iter().enumerate() {
            let target = if equal_folded[side].contains(&folded) {
                &mut result.equal[side]
            } else {
                &mut result.differ[side]
            };
            target.extend(from.iter().copied());
        }
    }
    // A new element that uses a line of the table and has no partner.
    for (folded, found) in back.iter().enumerate() {
        if let Err(Miss::Line(line)) = found
            && !equal_folded[1].contains(&folded)
        {
            for index in &sides[1].1[folded] {
                result.lines.entry(*index).or_insert(*line);
            }
        }
    }
    // [R103.3-3] The signature: the arguments and the result.
    let sig = |mir: &Mir| -> Vec<String> { (0..=mir.args).map(|local| mir.locals.get(&local).cloned().unwrap_or_default()).collect() };
    let (old_sig, new_sig) = (sig(&mirs[0]), sig(&mirs[1]));
    result.signature_changes = old_sig != new_sig;
    result.signature = old_sig.len() == new_sig.len() && old_sig.iter().zip(&new_sig).all(|(old, new)| *old == map.types_back(new));
    result
}

// ---------------------------------------------------------------------------------------------
// The plan of the step (R103.4-1).

/// [R106.3-3] The direction of the conversion that a statement of a pair of types gives. A
/// record holds it as the bool `reversed`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Direction {
    /// The conversion from the old value to the new value.
    #[default]
    Forward,
    /// The conversion from the new value to the old value.
    Reversed,
}

impl Direction {
    /// The direction of a table that is reversed or not.
    fn of(reversed: bool) -> Self {
        if reversed { Self::Reversed } else { Self::Forward }
    }

    fn is_forward(&self) -> bool {
        self == &Self::Forward
    }
}

impl serde::Serialize for Direction {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_bool(self == &Self::Reversed)
    }
}

impl<'de> serde::Deserialize<'de> for Direction {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        <bool as serde::Deserialize>::deserialize(deserializer).map(Self::of)
    }
}

/// The result of the check of one pair of types.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Checked {
    /// The intent file and the function of the statement; empty for a pair that Semilla derives
    /// alone (R103.5-1).
    pub file: String,
    pub function: String,
    /// The old type and the new type, in the names of the trees.
    pub old: String,
    pub new: String,
    pub lines: Vec<Line>,
    /// The error of the statement: the form, the table, or no changed code.
    pub error: Option<String>,
    /// The edits of the nodes of the entry: the declaration nodes, then the nodes that follow.
    pub edits: Vec<usize>,
    /// The nodes that follow (a subset of `edits`).
    pub follows: Vec<usize>,
    /// The bodies with a node that follows or with equal code under the map.
    pub bodies: Vec<String>,
    /// The bodies whose code is equal under the map.
    pub equal: Vec<String>,
    /// The nodes that use a field with no "maps" line, or that do more: the edit and the line of
    /// the table (0: no line).
    pub more: Vec<(usize, usize)>,
    /// True for a pair that Semilla derives alone.
    pub derived: bool,
    /// [R106.3-3] The direction of the conversion that the statement gives.
    #[serde(rename = "reversed", skip_serializing_if = "Direction::is_forward")]
    pub direction: Direction,
    /// [R106.2-5] True if the error is a place of two statements of two kinds: the check of the
    /// statement itself holds, so the step does not run again with no statement in the matcher.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub two_owners: bool,
    /// [R110.1-2] The cause of no compiled form of a statement that holds by the syntax (the
    /// intent crate gives no conversion, or the compiled check of the uses fails): the judgment
    /// of pass B is "not decided".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub untranslated: Option<String>,
    /// [R110.1-3] True when the result comes from the site of pass A; false for a conversion of a
    /// form that pass A does not read (a view, a reference), whose result is still compiled.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub by_syntax: bool,
    /// [R110.1-6] The nodes that the compiled conversion relates and that the site of pass A
    /// does not have: no node of the statement; pass B gives each one a label.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub related: Vec<usize>,
}

impl Checked {
    /// [R110.1-3] The result of a statement comes from its site of pass A (R106.20-1): the
    /// statement holds when the item tree resolves its two types and the syntax relates at
    /// least one changed node to them, and the nodes of the site are its nodes. An error of the
    /// compiled check gives only the judgment. An error of the head of the statement stays.
    fn settle(&mut self, site: Option<&crate::astmap::TypeSite>) {
        let compiled = self.error.take();
        if self.new.is_empty() {
            self.new = site.map_or_default(|site| site.new.clone());
        }
        let site = site.map(|site| &site.nodes);
        self.error = match (compiled.as_ref().and_then(|error| error.split_once("; error[S0115]: ")), site) {
            (Some((_, head)), _) => Some(format!("error[S0115]: {head}")),
            // A conversion of a form that pass A does not read (a view, a reference): the
            // compiled check gives the result (left for a later step).
            (None, None) => {
                self.error = compiled;
                return;
            }
            (None, Some(Err(cause))) if cause == NOT_PLACED => Some(format!(
                "{NOT_PLACED}the item tree resolves no old type and new type of `fn {}` ({RULE_SYNTAX})",
                self.function
            )),
            (None, Some(Err(cause))) => Some(cause.clone()),
            (None, Some(Ok(site))) if site.is_empty() => Some(format!(
                "the syntax relates no changed node to the two types of `fn {}`: no declaration of them changes, and no changed code follows the map ({RULE_SYNTAX})",
                self.function
            )),
            (None, Some(Ok(_))) => None,
        };
        let Some(Ok(site)) = site.filter(|_| self.error.is_none()) else {
            self.edits.clear();
            self.follows.clear();
            self.more.clear();
            return;
        };
        self.untranslated = compiled;
        self.by_syntax = true;
        self.edits = site.iter().copied().collect();
        self.related = self.follows.iter().copied().filter(|edit| !site.contains(edit)).collect();
        self.follows.retain(|edit| site.contains(edit));
    }

    /// The text of the fact of the agent.
    #[must_use]
    pub fn text(&self) -> String {
        format!("relation `fn {}` (the pair of types, {})", self.function, self.file)
    }

    /// [R106.3-1] The pair holds and each line of its table is "maps": its "equal code under the
    /// map" is a guarantee.
    pub(crate) fn guarantee(&self) -> bool {
        self.error.is_none() && self.untranslated.is_none() && self.all_maps()
    }

    /// The name of the pair for the reader of another entry.
    pub(crate) fn label(&self) -> String {
        self.name()
    }

    fn all_maps(&self) -> bool {
        self.lines.iter().all(|line| line.kind == "maps")
    }

    fn new_path(&self) -> String {
        type_path(&self.new).map_or_default(|(path, _)| path)
    }

    fn old_path(&self) -> String {
        type_path(&self.old).map_or_default(|(path, _)| path)
    }

    /// The two types for the reader: `OLD` → `NEW`, or `TYPE` (a new shape) for one path.
    fn shown(&self) -> String {
        if self.direction == Direction::Reversed {
            return format!(
                "`{}` → `{}` (the statement gives the conversion from the new value to the old value, {RULE_DIRECTION})",
                self.old, self.new
            );
        }
        if self.old == self.new {
            format!("`{}` (a new shape of one type)", self.new)
        } else {
            format!("`{}` → `{}`", self.old, self.new)
        }
    }

    /// The name of the pair in the head of its entry.
    fn name(&self) -> String {
        if self.derived {
            format!("the pair of types that Semilla derives ({})", self.shown())
        } else {
            format!("the pair of types `fn {}`", self.function)
        }
    }
}

/// The statements `#[relation]` of the conversion form of a step: the file and the function.
fn statements(input: &StepInput) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for file in &input.step.agent.intent {
        let (heads, _) = semilla_intent::heads::check(&file.path, &file.text);
        for head in heads.iter().filter(|head| head.conversion) {
            out.push((file.path.clone(), head.function.clone()));
        }
    }
    out
}

/// [R106.2-2] The two type paths of each statement `#[relation]` of the conversion form, from
/// the syntax of the intent file (design 106, pass A reads the intent file from its syntax): the
/// path of the parameter type and the path of the result type, with no facade and no generic
/// arguments. A tuple or a reference has no path: it gives an empty text on its side.
pub(crate) fn stated_type_paths(input: &StepInput) -> Vec<(String, String)> {
    let path_of = |text: &str| -> String {
        let text = crate::rewrites::strip_facade(text.trim());
        type_path(&text).map_or_default(|(path, _)| path)
    };
    let mut out = Vec::new();
    for file in &input.step.agent.intent {
        let (heads, _) = semilla_intent::heads::check(&file.path, &file.text);
        for head in heads.iter().filter(|head| head.conversion) {
            let param = head.signature.first().map_or_default(|(_, ty)| ty.clone());
            let old = path_of(param.trim_start_matches('&').trim_start().trim_start_matches("mut "));
            // The result type: the text after `->` of the function, up to its body or a `where`.
            let start = file
                .text
                .lines()
                .take(head.line.saturating_sub(1))
                .map(|line| line.len() + 1)
                .sum::<usize>()
                .min(file.text.len());
            let rest = &file.text[start..];
            let result = rest
                .find(&format!("fn {}", head.function))
                .and_then(|at| rest[at..].find("->").map(|arrow| at + arrow + 2))
                .map_or_default(|from| {
                    let tail = &rest[from..];
                    let end = [tail.find('{'), tail.find(" where")].into_iter().flatten().min().unwrap_or(tail.len());
                    tail[..end].to_string()
                });
            let new = path_of(&result);
            // [R106.3-3] A conversion from the new value to the old value: the result is the old
            // type.
            let reversed = param.contains("after::") && result.contains("before::");
            let (old, new) = if reversed { (new, old) } else { (old, new) };
            if !old.is_empty() || !new.is_empty() {
                out.push((old, new));
            }
        }
    }
    out
}

/// [R106.2-2] True if an item is a member of a type (a field, a variant, a field of a variant).
pub(crate) fn member_of_type(path: &str, ty: &str) -> bool {
    path != ty && (part_of_type(path, ty) || owner_variant(path).is_some_and(|variant| part_of_type(variant, ty)))
}

/// The variant of a field of a variant (`k::Kind::Small.0`: `k::Kind::Small`).
fn owner_variant(path: &str) -> Option<&str> {
    path.rsplit_once('.').map(|(variant, _)| variant)
}

/// The body pairs of a step with element data: each distinct table of the body pair (two
/// targets or two configurations with different texts give two tables, R98.1-2).
fn tables(outcome: &StepOutcome) -> Vec<(String, Vec<std::sync::Arc<MirTable>>)> {
    outcome
        .bodies
        .iter()
        .filter(|body| matches!(body.status, BodyStatus::Different { .. }))
        .filter_map(|body| {
            let elements = body.elements.as_ref()?;
            let list: Vec<std::sync::Arc<MirTable>> = if elements.graph_tables.is_empty() {
                elements.table.iter().cloned().collect()
            } else {
                elements.graph_tables.clone()
            };
            (!list.is_empty()).then(|| (body.name.clone(), list))
        })
        .collect()
}

/// True if an item path is the type of a pair or a part of it (a field, a variant, a method of
/// its inherent impl is not).
fn part_of_type(path: &str, ty: &str) -> bool {
    !ty.is_empty()
        && (path == ty
            || path.starts_with(&format!("{ty}."))
            || (path.starts_with(&format!("{ty}::"))
                && !path[ty.len() + 2..].contains("::")
                && path[ty.len() + 2..].chars().next().is_some_and(char::is_uppercase)))
}

/// [R103.1-1] [R103.4-1] The check of each pair of types of a step (the statements, then the
/// pairs that Semilla derives alone), and the kinds of the nodes of their entries.
pub(crate) fn plan(
    input: &StepInput,
    outcome: &mut StepOutcome,
    conversions: &BTreeMap<(String, String), String>,
    named: &[crate::astmap::TypeSite],
) {
    let trees = [input.before, input.after];
    let mut checked: Vec<Checked> = Vec::new();
    let mut taken: BTreeSet<usize> = BTreeSet::new();
    for (file, function) in statements(input) {
        let site = named.iter().find(|site| site.name.0 == file && site.name.1 == function);
        let mut result = Checked {
            file: file.clone(),
            function: function.clone(),
            ..Checked::default()
        };
        let Some(text) = conversions.get(&(file.clone(), function.clone())) else {
            let source = input
                .step
                .agent
                .intent
                .iter()
                .find(|known| known.path == file)
                .map_or("", |known| known.text.as_str());
            let (_, findings) = semilla_intent::heads::check(&file, source);
            let head = findings
                .iter()
                .find(|finding| finding.code == "S0115" && finding.message.contains(&format!("`fn {function}`")))
                .map_or_default(|finding| format!("; error[S0115]: {}", finding.message));
            result.error = Some(format!("{NO_CONVERSION} for `fn {function}` ({RULE_FORM}){head}"));
            result.settle(site);
            one_owner_of_kinds(outcome, &mut result);
            taken.extend(result.edits.iter().copied());
            checked.push(result);
            continue;
        };
        match read_table(text, trees) {
            Ok(map) => {
                result.direction = Direction::of(map.reversed);
                check_pair(input, outcome, &map, &mut result, &taken);
                // A pair whose declaration has an edit holds also when another rule explains each
                // use (a field rename of the rename map, R90.8-1).
                let of_pair = |item: &str| part_of_type(item, &result.new_path()) || part_of_type(item, &result.old_path());
                let declared = outcome
                    .edits
                    .iter()
                    .any(|edit| [&edit.before, &edit.after].into_iter().flatten().any(|anchor| of_pair(&anchor.item)))
                    || outcome
                        .report
                        .facts
                        .iter()
                        .any(|fact| fact.at.as_ref().is_some_and(|anchor| of_pair(&anchor.item)));
                if result.edits.is_empty() && result.equal.is_empty() && result.more.is_empty() && !declared {
                    result.error = Some(format!(
                        "no changed code of the step names the new type `{}` ({RULE_FOLLOWS})",
                        result.new
                    ));
                }
            }
            Err(cause) => result.error = Some(cause),
        }
        result.settle(site);
        one_owner_of_kinds(outcome, &mut result);
        taken.extend(result.edits.iter().copied());
        checked.push(result);
    }
    // [R106.1-1] The statements of phase 1 take their nodes now; the pairs that Semilla derives
    // alone come in phase 3 (`plan_derived`), after each other statement (design 106).
    kinds(outcome, &checked, 0);
    outcome.transforms.types = checked;
}

/// [R106.1-1] [R103.5-1] [R103.5-2] The pairs of types that Semilla derives alone: phase 3 of a
/// step (design 106). A type that a statement states, and a node that a statement or another
/// part took, is no part of such a pair.
pub(crate) fn plan_derived(input: &StepInput, outcome: &mut StepOutcome) {
    let mut checked: Vec<Checked> = Vec::new();
    let mut taken: BTreeSet<usize> = outcome.transforms.types.iter().flat_map(|result| result.edits.iter().copied()).collect();
    // [R106.2-2] A pair of types that a statement states, also by its old type, gets no field
    // map from Semilla.
    let stated: BTreeSet<String> = outcome
        .transforms
        .types
        .iter()
        .filter(|pair| pair.error.is_none())
        .flat_map(|pair| [pair.new.clone(), pair.old.clone()])
        .collect();
    for (map, mut result) in derive(input, outcome, &stated) {
        check_pair(input, outcome, &map, &mut result, &taken);
        if result.follows.is_empty() && result.equal.is_empty() {
            continue;
        }
        taken.extend(result.edits.iter().copied());
        checked.push(result);
    }
    let offset = outcome.transforms.types.len();
    kinds(outcome, &checked, offset);
    for result in &checked {
        if let Some(cause) = &result.error
            && result.derived
        {
            outcome.report.notes.push(cause.clone());
        }
    }
    outcome.transforms.types.extend(checked);
}

/// [R103.4-1] The kinds of the nodes of each entry of a pair of types; `offset` is the number of
/// the first pair of the list.
fn kinds(outcome: &mut StepOutcome, checked: &[Checked], offset: usize) {
    for (number, result) in checked.iter().enumerate().map(|(at, result)| (at + offset, result)) {
        if result.error.is_some() || result.edits.is_empty() {
            continue;
        }
        let counts = counts(&result.lines);
        let guarantee = if result.all_maps() {
            "a guarantee for each body: the table has only \"maps\" lines"
        } else {
            "form: the table has lines that are not \"maps\""
        };
        let source = if result.derived {
            RULE_ALONE.to_string()
        } else {
            format!("statement {}", number + 1)
        };
        // [R110.1-2] A pair with no compiled form is never a guarantee.
        let check = match &result.untranslated {
            Some(cause) => format!(
                "{} holds by the syntax ({RULE_SYNTAX}): {}; no compiled form of the fact: {cause} ({source})",
                result.name(),
                result.shown()
            ),
            None => format!(
                "{} holds: {}; {} field line(s): {counts}; {} node(s) follow in {} body(ies); equal code under the map: {} body(ies) ({guarantee}); {} use(s) that do more ({source})",
                result.name(),
                result.shown(),
                result.lines.len(),
                result.follows.len(),
                result.bodies.len(),
                result.equal.len(),
                result.more.len()
            ),
        };
        for edit in &result.edits {
            let kind = NodeKind {
                kind: EntryKind::TypeChange,
                syntax_only: false,
                rule: RULE_ENTRY,
                check: check.clone(),
                order: None,
            };
            if result.derived {
                outcome.transforms.nodes.insert(*edit, kind);
            } else {
                outcome.transforms.take(*edit, kind);
            }
        }
        // The facts of the syntax diff whose each node is a node of the pair join into one fact
        // (a join takes a whole fact); the entries of pass A come from the syntax (R106.20-1).
        let set: BTreeSet<usize> = result.edits.iter().copied().collect();
        let pure: Vec<usize> = result
            .edits
            .iter()
            .copied()
            .filter(|edit| {
                let fact = outcome.fact_of.get(*edit).copied().flatten();
                fact.is_some()
                    && (0..outcome.edits.len())
                        .filter(|other| crate::astmap::is_node(&outcome.edits[*other]) && outcome.fact_of.get(*other).copied().flatten() == fact)
                        .all(|other| set.contains(&other))
            })
            .collect();
        if let Some(first) = pure.first() {
            for edit in pure.iter().skip(1) {
                outcome.transforms.joins.push((*edit, *first));
            }
        }
    }
}

/// [R106.2-5] One place has one statement, also for two kinds of statements: a node of a pair of
/// types that a map of code or a pair of code took. A map of code names its functions, and a
/// pair of code with a scope names its body: each is a narrower scope than a pair of types (the
/// step), so it keeps the node, and the node leaves the pair of types. A pair of code with no
/// scope and a pair of types have the same scope and the same region at the node: an error of
/// the two statements, which then cover no place.
fn one_owner_of_kinds(outcome: &mut StepOutcome, result: &mut Checked) {
    let held: Vec<usize> = result
        .edits
        .iter()
        .copied()
        .filter(|edit| outcome.transforms.stated.contains(edit))
        .collect();
    if held.is_empty() {
        return;
    }
    let place = |edit: usize| {
        outcome.edits[edit]
            .after
            .as_ref()
            .or(outcome.edits[edit].before.as_ref())
            .map_or_default(|anchor| format!("in `{}`", anchor.item))
    };
    for edit in held {
        result.edits.retain(|known| *known != edit);
        result.follows.retain(|known| *known != edit);
        result.more.retain(|(known, _)| *known != edit);
        let tie = outcome
            .transforms
            .rewrites
            .statements
            .iter()
            .position(|statement| statement.scope.is_none() && statement.error.is_none() && statement.edits.contains(&edit));
        let Some(at) = tie else { continue };
        let text = format!(
            "the place {} is a place of `fn {}` and of `fn {}`, with the same scope and the same region: one place has one statement (R106.2-5)",
            place(edit),
            outcome.transforms.rewrites.statements[at].function,
            result.function
        );
        result.error.get_or_insert(text.clone());
        result.two_owners = true;
        let statement = &mut outcome.transforms.rewrites.statements[at];
        statement.error.get_or_insert(text);
        statement.sites.clear();
        let released = std::mem::take(&mut statement.edits);
        for node in released {
            outcome.transforms.nodes.remove(&node);
            outcome.transforms.stated.remove(&node);
            outcome.transforms.joins.retain(|(a, b)| *a != node && *b != node);
        }
    }
    if result.error.is_some() {
        result.edits.clear();
        result.follows.clear();
        result.more.clear();
    }
}

/// The count of each kind of line: `2 maps, 1 new`.
fn counts(lines: &[Line]) -> String {
    let mut by: BTreeMap<&str, usize> = BTreeMap::new();
    for line in lines {
        *by.entry(line.kind.as_str()).or_default() += 1;
    }
    ["maps", "new", "computed", "dropped"]
        .iter()
        .filter_map(|kind| by.get(kind).map(|count| format!("{count} {kind}")))
        .collect::<Vec<_>>()
        .join(", ")
}

/// [R103.4-1] Writes the field table, the counts, and the uses that do more on the fact of the
/// entry of each pair.
pub(crate) fn attach(outcome: &mut StepOutcome) {
    // [R110.1-2] A pair with no compiled form has no table and no compare.
    for pair in outcome.transforms.types.clone().into_iter().filter(|pair| pair.untranslated.is_none()) {
        let Some(first) = pair.edits.first() else { continue };
        let Some(fact) = outcome.fact_of.get(*first).copied().flatten() else {
            continue;
        };
        let more: Vec<String> = pair
            .more
            .iter()
            .filter_map(|(edit, line)| {
                let id = outcome
                    .fact_of
                    .get(*edit)
                    .copied()
                    .flatten()
                    .and_then(|fact| outcome.report.facts.get(fact))
                    .map(|fact| fact.id.clone())?;
                Some(if *line > 0 {
                    format!("{id} (uses field {line})")
                } else {
                    format!("{id} (one more change)")
                })
            })
            .collect::<BTreeSet<String>>()
            .into_iter()
            .collect();
        let Some(fact) = outcome.report.facts.get_mut(fact) else { continue };
        let mut lines: Vec<String> = pair.lines.iter().enumerate().map(|(at, line)| line.text(at + 1)).collect();
        let shown: Vec<String> = pair.bodies.iter().take(8).map(|body| format!("`{body}`")).collect();
        let rest = if pair.bodies.len() > shown.len() {
            format!(", and {} more", pair.bodies.len() - shown.len())
        } else {
            String::new()
        };
        let shown = if shown.is_empty() { "none".to_string() } else { shown.join(", ") };
        lines.push(format!(
            "follows ({RULE_FOLLOWS}): {} node(s) in {} body(ies): {shown}{rest}",
            pair.follows.len(),
            pair.bodies.len()
        ));
        let equal: Vec<String> = pair.equal.iter().take(8).map(|body| format!("`{body}`")).collect();
        let rest = if pair.equal.len() > equal.len() {
            format!(", and {} more", pair.equal.len() - equal.len())
        } else {
            String::new()
        };
        let word = if pair.all_maps() {
            "a guarantee for each body: the table has only \"maps\" lines"
        } else {
            "form: the table has lines that are not \"maps\""
        };
        if !pair.equal.is_empty() {
            lines.push(format!("equal code under the map ({word}): {}{rest}", equal.join(", ")));
        }
        if !more.is_empty() {
            lines.push(format!("uses that do more ({RULE_MORE}): {}", more.join(", ")));
        }
        fact.cases = lines;
    }
}

// ---------------------------------------------------------------------------------------------
// The pairs that Semilla derives alone (R103.5-1, R103.5-2).

/// The type texts of a field of a tree with no space and no lifetime, for a compare with a type
/// of the canonical text.
fn plain_type(text: &str) -> String {
    let mut out = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\'' {
            while chars.peek().is_some_and(|c| c.is_alphanumeric() || *c == '_') {
                chars.next();
            }
            while chars.peek() == Some(&' ') {
                chars.next();
            }
            continue;
        }
        if !c.is_whitespace() {
            out.push(c);
        }
    }
    out.replace("&mut", "&mut ").replace("dyn", "dyn ")
}

/// The named fields and the tuple fields of a struct.
type StructFields = Option<(Vec<(String, String)>, Vec<String>)>;

/// The type of each field of a struct of a tree (in the order of the source), with the
/// generic parameters of the struct.
fn struct_fields(tree: &Workspace, path: &str) -> StructFields {
    let item = tree.items.get(path).filter(|item| item.kind == ItemKind::Struct)?;
    let generics = item
        .signature
        .split_once('<')
        .and_then(|(_, rest)| rest.rsplit_once('>'))
        .map_or_default(|(inner, _)| {
            inner
                .split(',')
                .map(|part| part.split(':').next().unwrap_or("").trim().to_string())
                .filter(|name| !name.is_empty() && !name.starts_with('\''))
                .collect()
        });
    let fields = item
        .members
        .iter()
        .map(|name| {
            let ty = tree.items.get(&format!("{path}.{name}")).map_or_default(|field| field.signature.clone());
            (name.clone(), ty)
        })
        .collect();
    Some((fields, generics))
}

/// The pairs of types of the changed signatures of a step: the old type and the new type of a
/// parameter or of the result whose texts differ (after the same references on the two sides).
fn signature_pairs(outcome: &StepOutcome) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for table in tables(outcome).into_iter().flat_map(|(_, list)| list) {
        let mirs = [parse_mir(&table.texts[0]), parse_mir(&table.texts[1])];
        if mirs[0].args != mirs[1].args {
            continue;
        }
        for local in 0..=mirs[0].args {
            let (Some(mut old), Some(mut new)) = (
                mirs[0].locals.get(&local).map(String::as_str),
                mirs[1].locals.get(&local).map(String::as_str),
            ) else {
                continue;
            };
            while let Some(prefix) = ["&mut ", "&"]
                .iter()
                .find(|prefix| old.starts_with(**prefix) && new.starts_with(**prefix))
            {
                old = &old[prefix.len()..];
                new = &new[prefix.len()..];
            }
            if old != new && !out.contains(&(old.to_string(), new.to_string())) {
                out.push((old.to_string(), new.to_string()));
            }
        }
    }
    out
}

/// The field maps that fit a pair: each map is a list of (new field, old field). More than one
/// map is a tie.
fn fitting_maps(old: &[(String, String)], new: &[(String, String)]) -> Vec<Vec<(String, String)>> {
    if old.len() != new.len() || old.is_empty() || old.len() > MOST_DERIVED_FIELDS {
        return Vec::new();
    }
    // The fields of each type: a map pairs the fields of one type; two fields of one type give
    // two maps (R103.5-2).
    let mut by_type: BTreeMap<String, (Vec<String>, Vec<String>)> = BTreeMap::new();
    for (name, ty) in old {
        by_type.entry(plain_type(ty)).or_default().0.push(name.clone());
    }
    for (name, ty) in new {
        by_type.entry(plain_type(ty)).or_default().1.push(name.clone());
    }
    let mut maps: Vec<Vec<(String, String)>> = vec![Vec::new()];
    for (olds, news) in by_type.values() {
        if olds.len() != news.len() {
            return Vec::new();
        }
        let orders: Vec<Vec<String>> = if olds.len() == 1 {
            vec![olds.clone()]
        } else {
            vec![olds.clone(), olds.iter().rev().cloned().collect()]
        };
        let mut next = Vec::new();
        for map in &maps {
            for order in &orders {
                let mut map = map.clone();
                map.extend(news.iter().cloned().zip(order.iter().cloned()));
                next.push(map);
            }
        }
        maps = next;
    }
    maps
}

/// The map of a pair that Semilla derives: each new field maps one old field.
fn typemap(old: &str, new: &str, new_path: &str, generics: &[String], fields: &[(String, String)], tuple: bool) -> TypeMap {
    let new_args = type_path(new).map_or_default(|(_, args)| args);
    let old_path = type_path(old).map_or_default(|(path, _)| path);
    let mut map = TypeMap {
        new_path: new_path.to_string(),
        new_args,
        old: old.to_string(),
        holes: generics.to_vec(),
        ..TypeMap::default()
    };
    let mut sorted: Vec<&(String, String)> = fields.iter().collect();
    sorted.sort();
    for (new_field, old_field) in sorted {
        let old_name = if tuple { old_field.clone() } else { format!("{old_path}.{old_field}") };
        map.chains.push(Chain {
            new: vec![Proj::Field(format!("{new_path}.{new_field}"), String::new())],
            old: vec![Proj::Field(old_name.clone(), String::new())],
            borrow: false,
        });
        map.lines.push(Line {
            new: format!("{new_path}.{new_field}"),
            old: if tuple { format!("{old}.{old_field}") } else { old_name },
            kind: "maps".into(),
            detail: String::new(),
        });
    }
    let mut names: Vec<String> = fields
        .iter()
        .map(|(_, old_field)| if tuple { old_field.clone() } else { format!("{old_path}.{old_field}") })
        .collect();
    names.sort();
    map.old_fields.insert(String::new(), names);
    map
}

#[cfg(test)]
#[path = "tests103.rs"]
mod tests103;

#[cfg(test)]
mod tests106 {
    use super::*;

    fn body(lines: &[&str]) -> Mir {
        let mut text = String::from(
            "fn _(_1: &mut shop::View<'_>) -> () {\n    let _0: ();\n    let _3: &mut std::vec::Vec<u32>;\n    let _4: &mut std::vec::Vec<u32>;\n    bb0: {\n",
        );
        for line in lines {
            let _ = writeln!(text, "        {line};");
        }
        text.push_str("        return;\n    }\n}\n");
        parse_mir(&text)
    }

    #[test]
    fn a_copy_of_a_reference_field_goes_into_its_uses_and_a_second_path_stays() {
        // R106.3-2 (positive): the copy of the reference and its dereference are one access.
        let mir = body(&["_3 = no_retag ((*_1).shop::View.items: &mut std::vec::Vec<u32>)", "_4 = &mut (*_3)"]);
        let (texts, _) = fold(&mir, true);
        assert!(
            texts
                .iter()
                .any(|text| text == "_4 = &mut (*((*_1).shop::View.items: &mut std::vec::Vec<u32>))"),
            "{texts:?}"
        );
        // Negative: with no map of a borrow, no fold.
        let (plain, _) = fold(&mir, false);
        assert!(plain.iter().any(|text| text.starts_with("_3 = no_retag")), "{plain:?}");
        // Negative: a use of the reference itself (a second path to the field) keeps the copy.
        let alias = body(&["_3 = no_retag ((*_1).shop::View.items: &mut std::vec::Vec<u32>)", "_4 = move _3"]);
        let (texts, _) = fold(&alias, true);
        assert!(texts.iter().any(|text| text.starts_with("_3 = no_retag")), "{texts:?}");
        // Negative: a write of the field between the copy and the use keeps the copy.
        let write = body(&[
            "_3 = no_retag ((*_1).shop::View.items: &mut std::vec::Vec<u32>)",
            "((*_1).shop::View.items: &mut std::vec::Vec<u32>) = move _4",
            "_4 = &mut (*_3)",
        ]);
        let (texts, _) = fold(&write, true);
        assert!(texts.iter().any(|text| text.starts_with("_3 = no_retag")), "{texts:?}");
    }

    #[test]
    fn a_borrow_of_a_field_of_the_old_value_is_a_line_through_the_borrow() {
        let mut defs = BTreeMap::new();
        defs.insert(2, (0, "&mut (_1.shop::Core.items: std::vec::Vec<u32>)".to_string()));
        defs.insert(3, (1, "&mut (*_2)".to_string()));
        // R106.3-2 (positive): a reborrow of a borrow of a field.
        assert_eq!(
            borrow_of("_3", &defs, 0),
            Some(vec![Proj::Field("shop::Core.items".into(), "std::vec::Vec<u32>".into())])
        );
        // Negative: a copy of the field is no borrow; a borrow of the whole old value has no field.
        assert_eq!(borrow_of("copy (_1.shop::Core.items: std::vec::Vec<u32>)", &defs, 0), None);
        assert_eq!(borrow_of("&mut _1", &defs, 0), None);
        // R106.3-4: `same_item` of one type in the two versions passes the borrow; two types do not.
        defs.insert(4, (2, "const fn(&mut after::shop::List) -> &mut before::shop::List {semilla_intent::same_item::<&mut after::shop::List, &mut before::shop::List>}(move _3)".to_string()));
        defs.insert(5, (3, "const fn(&mut after::shop::List) -> &mut before::shop::Other {semilla_intent::same_item::<&mut after::shop::List, &mut before::shop::Other>}(move _3)".to_string()));
        assert!(borrow_of("_4", &defs, 0).is_some());
        assert_eq!(borrow_of("_5", &defs, 0), None);
    }

    #[test]
    fn a_reference_field_maps_only_through_the_reference() {
        let map = TypeMap {
            new_path: "shop::View".into(),
            new_args: vec!["'_".into()],
            old: "shop::Core".into(),
            chains: vec![Chain {
                new: vec![Proj::Field("shop::View.items".into(), String::new())],
                old: vec![Proj::Field("shop::Core.items".into(), "std::vec::Vec<u32>".into())],
                borrow: true,
            }],
            ..TypeMap::default()
        };
        // R106.3-2 (positive): the dereference of the reference field is the field.
        let (place, _) = parse_place("(*((*_1).shop::View.items: &mut std::vec::Vec<u32>))").unwrap();
        assert_eq!(
            map.place_back(&place).map(|place| print_place(&place)),
            Ok("((*_1).shop::Core.items: std::vec::Vec<u32>)".to_string())
        );
        // Negative: a read of the reference itself is a second path (an alias): no map.
        let (alias, _) = parse_place("((*_1).shop::View.items: &mut std::vec::Vec<u32>)").unwrap();
        assert!(map.place_back(&alias).is_err());
    }
}
