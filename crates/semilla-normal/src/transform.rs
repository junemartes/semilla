//! The transformations of a changed body (design 94).
//!
//! - [R94.1-1] [R94.2-1] **Extract and inline of a function.** The check puts the canonical MIR
//!   of a callee in at its call (`inline`), then aligns the result again with the other version
//!   of the body (`elements::diff_keyed`). An element that differed before and is equal after it
//!   is explained by the transformation. The candidates come from the data of the step: a call
//!   of a changed body to a callee that the step adds (or that does not change), at the place
//!   of the changed elements (an extract); the reverse for an inline. Each candidate gets one
//!   check: no search over maps.
//! - [R94.4-2] [R94.4-3] **A new order of the same parts** (`permutation`): the two texts have
//!   the same elements under one map of the locals and of the straight runs of blocks, in
//!   another order. Each pair of elements whose order changes is checked for a dependence.
//!
//! The inline of this module works on the canonical text of the driver (the N0 normal form),
//! with the conditions of the inliner of the driver (`semilla-mir`, `inline.rs`): a direct call
//! of a local function with no generic arguments and a normal return, a callee that is not
//! recursive, an argument that the callee reads only (else a new local with a copy), and the
//! unwind edges of the callee to the unwind action of the call. The check of the verifier adds
//! the conditions that only the syntax tree knows (`#[track_caller]`).
//!
//! Each rule reads only the two texts and their element ranges. A doubt never gives "explained".

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use serde::{Deserialize, Serialize};

use crate::elements::{self, Element, ElementDiff, OrderKey, Place, RecordElements};

mod closure;
mod inline;
mod items;
mod permutation;
mod symmetric;
mod target;

use closure::prepare_closure;
use inline::inline;
use items::items;
pub use permutation::{permutation, permutation_with};
use symmetric::canonical_symmetric;
pub use target::check_target;

/// The kind of a transformation of a body (design 94).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// A region of the old body is a new callee: the new body calls it (R94.1-1).
    #[default]
    Extract,
    /// The old body calls a callee, and the new body has its code (R94.2-1).
    Inline,
}

/// [R94.1-1] The check of one candidate of an extract or an inline: a callee put in at one call.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Transform {
    pub kind: Kind,
    /// The def path of the callee.
    pub callee: String,
    /// The place of the call: in the new body for an extract, in the old body for an inline.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub call: Option<Place>,
    /// [R94.5-1] Why the check cannot put the callee in at the call. Then the other fields have
    /// no data.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refused: Option<String>,
    /// True if the check holds: the callee can go in at the call, an element that differed
    /// before is equal after it, and at least half of the places of the callee are equal.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub holds: bool,
    /// [R94.1-3] True if a different candidate of the body explains an element of the same
    /// region: a tie. A tie gives no pair (a statement of the agent decides it).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub tie: bool,
    /// The count of the element places of the other side that differ before the check and are
    /// equal after it.
    #[serde(default)]
    pub explained: usize,
    /// The places of the elements of the callee, and how many are equal after the check.
    #[serde(default)]
    pub callee_places: usize,
    #[serde(default)]
    pub callee_equal: usize,
    /// The places of the other side that the check explains (their tokens).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub region: Vec<Place>,
    /// The token places of the elements of the callee in the text with the callee (R94.1-2: an
    /// element of the callee that differs after the check is code that the check does not
    /// explain).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub callee_at: Vec<Place>,
    /// The elements that differ after the check: old (0) and new (1).
    #[serde(default)]
    pub left: [Vec<Element>; 2],
    /// True if no element and no other part differs after the check.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub equal: bool,
    /// [R95.3-1] [R95.4-1] [R95.5-1] [R95.5-2] [R95.6-1] The rules of design 95 that the check
    /// used, with a short text each (the most specific rule first).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub via: Vec<(String, String)>,
}

/// [R94.4-2] A new order of the same parts of a body (design 94): the elements of the two texts
/// are equal under one map of the locals and of the straight runs of blocks.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reorder {
    /// The count of the pairs of elements whose order changes.
    pub flips: usize,
    /// [R94.4-3] The pairs whose order changes and that depend on each other: the two places
    /// (old side) and the cause. Empty: the parts are independent.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dependent: Vec<(Option<Place>, Option<Place>, String)>,
    /// The places (old side) of the elements whose order changes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub moved: Vec<Place>,
    /// [R95.1-1] The places of the elements of each side (old 0, new 1) that are not a part of
    /// the new order: the real edits of the body (each one an element that differs in the map
    /// of design 90). Empty: the change is only a new order.
    #[serde(default, skip_serializing_if = "residue_empty")]
    pub residue: [Vec<Place>; 2],
    /// [R95.2-1] The count of the calls of the moved parts whose effect summary has no effect.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub pure_calls: usize,
}

fn residue_empty(residue: &[Vec<Place>; 2]) -> bool {
    residue.iter().all(Vec::is_empty)
}

fn is_zero<T: Default + PartialEq>(count: &T) -> bool {
    *count == T::default()
}

/// The most candidates that one body pair checks.
pub const MOST_CANDIDATES: usize = 8;
/// The largest body (elements) that the checks of this module read.
pub const MOST_ELEMENTS: usize = 2000;
/// The most pairs of elements that the order check compares in one body.
pub const MOST_PAIRS: usize = 2_000_000;

// ---------------------------------------------------------------------------------------------
// The canonical text.

/// One element of a parsed text: its text (with no `;`) and its ranges.
#[derive(Clone, Debug)]
struct Elem {
    text: String,
    tokens: Option<Place>,
    call: Option<Place>,
    symbols: Vec<usize>,
    /// True for an element of the callee (an inline).
    callee: bool,
}

/// A parsed canonical text of the driver.
#[derive(Clone, Debug)]
struct Text {
    arg_types: Vec<String>,
    ret: String,
    /// [R95.3-1] The generic parameters of the signature line (` generics <T#0, N#1>`): the
    /// name and the index of each one, in order. An unnamed parameter (of a closure) has an
    /// empty name.
    generics: Vec<(String, usize)>,
    /// The declared locals that are not arguments (also `_0`), with their types.
    locals: BTreeMap<usize, String>,
    blocks: Vec<(usize, Vec<Elem>)>,
}

/// The end of the bracket group that opens at `open` (a `(`, `[`, or `{`).
fn matching(text: &str, open: usize) -> Option<usize> {
    let mut depth = 0i32;
    let mut in_string = false;
    let mut escaped = false;
    for (at, c) in text[open..].char_indices() {
        if in_string {
            match c {
                '\\' if !escaped => escaped = true,
                '"' if !escaped => in_string = false,
                _ => escaped = false,
            }
            continue;
        }
        match c {
            '"' => in_string = true,
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(open + at);
                }
            }
            _ => {}
        }
    }
    None
}

/// The parts of a list at the top level, split at `, `.
fn split_list(text: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let (mut depth, mut start, mut in_string, mut escaped) = (0i32, 0usize, false, false);
    let bytes = text.as_bytes();
    let mut at = 0;
    while at < bytes.len() {
        let c = bytes[at];
        if in_string {
            match c {
                b'\\' if !escaped => escaped = true,
                b'"' if !escaped => in_string = false,
                _ => escaped = false,
            }
            at += 1;
            continue;
        }
        match c {
            b'"' => in_string = true,
            b'(' | b'[' | b'{' | b'<' => depth += 1,
            b'>' if at == 0 || bytes[at - 1] != b'-' => depth -= 1,
            b')' | b']' | b'}' => depth -= 1,
            b',' if depth == 0 && bytes.get(at + 1) == Some(&b' ') => {
                parts.push(text[start..at].to_string());
                start = at + 2;
                at += 1;
            }
            _ => {}
        }
        at += 1;
    }
    if start < text.len() {
        parts.push(text[start..].to_string());
    }
    parts
}

/// Parses a canonical text with the ranges of its elements. `None` for a text with a line that
/// this module does not read, or ranges that do not fit.
fn parse_text(text: &str, record: &RecordElements) -> Option<Text> {
    let ranges = record.ranges()?;
    let symbols = record_symbols(record);
    let mut lines = text.lines();
    let sig = lines.next()?;
    let inner = sig.strip_prefix("fn _")?;
    let close = matching(inner, 0)?;
    let args = &inner[1..close];
    let tail = inner[close + 1..].strip_prefix(" -> ")?.strip_suffix(" {")?;
    let (tail, generics) = match tail.split_once(" generics <") {
        Some((ret, list)) => {
            let mut generics = Vec::new();
            for part in split_list(list.strip_suffix('>')?) {
                let (name, index) = part.rsplit_once('#')?;
                generics.push((name.to_string(), index.parse().ok()?));
            }
            (ret, generics)
        }
        None => (tail, Vec::new()),
    };
    let mut arg_types = Vec::new();
    for (index, part) in split_list(args).into_iter().enumerate() {
        let (name, ty) = part.split_once(": ")?;
        if name != format!("_{}", index + 1) {
            return None;
        }
        arg_types.push(ty.to_string());
    }
    let mut out = Text {
        arg_types,
        ret: tail.to_string(),
        generics,
        locals: BTreeMap::new(),
        blocks: Vec::new(),
    };
    let mut index = 0usize;
    let mut ended = false;
    for line in lines {
        if ended {
            return None;
        }
        if let Some(element) = line.strip_prefix("        ") {
            let (_, list) = out.blocks.last_mut()?;
            let (tokens, call) = ranges.get(index)?.clone();
            let text = element.strip_suffix(';').unwrap_or(element).to_string();
            list.push(Elem {
                text,
                tokens,
                call,
                symbols: symbols.get(index).cloned().unwrap_or_default(),
                callee: false,
            });
            index += 1;
        } else if let Some(tail) = line.strip_prefix("    let _") {
            let (number, ty) = tail.split_once(": ")?;
            out.locals.insert(number.parse().ok()?, ty.strip_suffix(';')?.to_string());
        } else if let Some(tail) = line.strip_prefix("    bb") {
            out.blocks.push((tail.strip_suffix(": {")?.parse().ok()?, Vec::new()));
        } else if line == "    }" {
        } else if line == "}" {
            ended = true;
        } else {
            return None;
        }
    }
    (ended && index == ranges.len()).then_some(out)
}

/// The symbols of each element, as indexes into the table `s` of the record.
fn record_symbols(record: &RecordElements) -> Vec<Vec<usize>> {
    let mut out = vec![Vec::new(); record.n];
    for run in &record.y {
        let (Some(first), Some(count)) = (run.first(), run.get(1)) else {
            continue;
        };
        for index in *first as usize..(*first as usize).saturating_add(*count as usize) {
            if let Some(slot) = out.get_mut(index) {
                *slot = run[2..].iter().map(|symbol| *symbol as usize).collect();
            }
        }
    }
    out
}

impl Text {
    fn args(&self) -> usize {
        self.arg_types.len()
    }

    /// The largest local number.
    fn top_local(&self) -> usize {
        self.locals.keys().copied().max().unwrap_or(0).max(self.args())
    }

    fn top_block(&self) -> usize {
        self.blocks.iter().map(|(number, _)| *number).max().unwrap_or(0)
    }

    fn elements(&self) -> impl Iterator<Item = &Elem> {
        self.blocks.iter().flat_map(|(_, list)| list.iter())
    }

    /// The canonical text, with the blocks in the order of their numbers.
    fn print(&self) -> String {
        let mut out = String::new();
        let args: Vec<String> = self
            .arg_types
            .iter()
            .enumerate()
            .map(|(index, ty)| format!("_{}: {ty}", index + 1))
            .collect();
        let generics: Vec<String> = self.generics.iter().map(|(name, index)| format!("{name}#{index}")).collect();
        let generics = if generics.is_empty() {
            String::new()
        } else {
            format!(" generics <{}>", generics.join(", "))
        };
        let _ = writeln!(out, "fn _({}) -> {}{generics} {{", args.join(", "), self.ret);
        for (local, ty) in &self.locals {
            let _ = writeln!(out, "    let _{local}: {ty};");
        }
        let mut blocks: Vec<&(usize, Vec<Elem>)> = self.blocks.iter().collect();
        blocks.sort_by_key(|(number, _)| *number);
        for (number, list) in blocks {
            let _ = writeln!(out, "    bb{number}: {{");
            for element in list {
                let _ = writeln!(out, "        {};", element.text);
            }
            out.push_str("    }\n");
        }
        out.push_str("}\n");
        out
    }

    /// The elements in the order of the printed text.
    fn printed(&self) -> Vec<&Elem> {
        let mut blocks: Vec<&(usize, Vec<Elem>)> = self.blocks.iter().collect();
        blocks.sort_by_key(|(number, _)| *number);
        blocks.into_iter().flat_map(|(_, list)| list.iter()).collect()
    }

    /// The element ranges of the printed text, with the symbols of `table` (a list of symbol
    /// entries of the two records), the files, and the declarations of the locals.
    fn record(
        &self,
        files: &[String],
        table: &[elements::RecordSymbol],
        own: Option<u32>,
        version: u8,
        evaluated: bool,
        declarations: &BTreeMap<usize, Vec<i64>>,
    ) -> RecordElements {
        let mut out = RecordElements {
            f: files.to_vec(),
            s: table.to_vec(),
            v: version,
            o: own,
            c: evaluated,
            ..Default::default()
        };
        let file_index = |file: &str| files.iter().position(|known| known == file).map_or(-1, crate::num::count_i64);
        for (index, element) in self.printed().into_iter().enumerate() {
            let mut run = vec![crate::num::count_i64(index), 1];
            match &element.tokens {
                Some(place) => run.extend([
                    file_index(&place.file),
                    crate::num::count_i64(place.start),
                    crate::num::count_i64(place.end),
                ]),
                None => run.extend([-1, 0, 0]),
            }
            if let Some(call) = &element.call {
                run.extend([file_index(&call.file), crate::num::count_i64(call.start), crate::num::count_i64(call.end)]);
            }
            out.r.push(run);
            if !element.symbols.is_empty() {
                let mut symbols = vec![crate::num::index_u32(index), 1];
                symbols.extend(element.symbols.iter().map(|symbol| crate::num::index_u32(*symbol)));
                out.y.push(symbols);
            }
            out.n += 1;
        }
        let top = declarations.keys().copied().max().unwrap_or(0);
        out.l = (0..=top).map(|local| declarations.get(&local).cloned().unwrap_or_default()).collect();
        out
    }
}

// ---------------------------------------------------------------------------------------------
// The numbers and the uses of a local in an element text.

/// One number of an element text: a local (`_3`) or a block (`bb4`), outside the string
/// constants.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Num {
    Local(usize),
    Block(usize),
}

/// The numbers of an element text in order: the start, the end, and the number.
fn numbers(text: &str) -> Vec<(usize, usize, Num)> {
    let bytes = text.as_bytes();
    let word = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'_';
    let mut out = Vec::new();
    let (mut at, mut in_string, mut escaped) = (0, false, false);
    while at < bytes.len() {
        let c = bytes[at];
        if in_string {
            match c {
                b'\\' if !escaped => escaped = true,
                b'"' if !escaped => in_string = false,
                _ => escaped = false,
            }
            at += 1;
            continue;
        }
        if c == b'"' {
            in_string = true;
            at += 1;
            continue;
        }
        let before_ok = at == 0 || !word(bytes[at - 1]);
        let prefix = if before_ok && c == b'_' {
            1
        } else if before_ok && text[at..].starts_with("bb") {
            2
        } else {
            0
        };
        if prefix > 0 {
            let digits = bytes[at + prefix..].iter().take_while(|byte| byte.is_ascii_digit()).count();
            let end = at + prefix + digits;
            if digits > 0 && (end == bytes.len() || !word(bytes[end])) {
                let value = text[at + prefix..end].parse().unwrap_or(usize::MAX);
                out.push((at, end, if prefix == 1 { Num::Local(value) } else { Num::Block(value) }));
                at = end;
                continue;
            }
        }
        at += text[at..].chars().next().map_or(1, char::len_utf8);
    }
    out
}

/// The text with each number replaced.
fn renumber(text: &str, local: &dyn Fn(usize) -> String, block: &dyn Fn(usize) -> usize) -> String {
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for (start, end, number) in numbers(text) {
        out.push_str(&text[at..start]);
        match number {
            Num::Local(value) => out.push_str(&local(value)),
            Num::Block(value) => {
                let _ = write!(out, "bb{}", block(value));
            }
        }
        at = end;
    }
    out.push_str(&text[at..]);
    out
}

/// The kind of one mention of a local in an element.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Use {
    /// The element writes the local (or a field of it), or drops it.
    Write,
    /// A borrow or a raw address of the local (or of a field of it).
    Borrow,
    /// A read: an operand, a place through a deref (the value of a pointer), a projection.
    Read,
}

/// The place text before ` = ` at the start of an element, if the element is an assignment
/// (a statement or the destination of a call).
fn assigned(text: &str) -> Option<&str> {
    let first = text.as_bytes().first()?;
    if !(*first == b'_' || *first == b'(' || text.starts_with("discriminant(")) {
        return None;
    }
    let mut depth = 0i32;
    for (at, c) in text.char_indices() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            ' ' if depth == 0 && text[at..].starts_with(" = ") => return Some(&text[..at]),
            _ => {}
        }
    }
    None
}

/// The markers of a borrow in an element text.
const BORROWS: &[&str] = &["&shared ", "&mut ", "&fake ", "&raw Mut ", "&raw Not ", "reborrow Mut ", "reborrow Not "];

/// The mentions of each local in an element text.
fn uses(text: &str) -> Vec<(usize, Use)> {
    let place = assigned(text);
    let set_discriminant = text.starts_with("discriminant(") && place.is_some();
    let drop = text.starts_with("drop(");
    let mut out = Vec::new();
    for (start, _, number) in numbers(text) {
        let Num::Local(local) = number else { continue };
        let before = &text[..start];
        // A place through a deref of the local reads the pointer.
        let deref = before.ends_with("(*");
        let kind = if !deref && BORROWS.iter().any(|marker| before.trim_end_matches('(').ends_with(marker)) {
            Use::Borrow
        } else if !deref && (place.is_some_and(|place| start < place.len()) || set_discriminant || (drop && before == "drop(")) {
            Use::Write
        } else {
            Use::Read
        };
        out.push((local, kind));
    }
    out
}

/// True if an element writes through a pointer (a place with a deref before ` = `).
fn writes_memory(text: &str) -> bool {
    assigned(text).is_some_and(|place| place.contains("(*")) || text.starts_with("copy_nonoverlapping(")
}

/// True if an element reads through a pointer.
fn reads_memory(text: &str) -> bool {
    let value = assigned(text).map_or(text, |place| &text[place.len()..]);
    value.contains("(*")
}

// ---------------------------------------------------------------------------------------------
// [R95.2-1] The effect summary of a call, from the records of the driver.

/// [R95.2-1] The facts of one call of a body from the form of the equivalence check (the field
/// `q` of a record, design 61): the effect summary of R64.3-1 and the body that rustc resolves
/// the call to.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CallFact {
    /// False if the call has no summary (the call reads and writes the world).
    pub summary: bool,
    /// The cause of an effect on the world. `None`: the summary has no such effect.
    pub world: Option<String>,
    /// True if the call can stop with no return value (a panic, a loop).
    pub panics: bool,
    /// [R95.4-1] The name of the body of the workspace that the call runs (the driver resolves
    /// the instance of the call): an impl method for a trait method on a concrete type.
    pub resolved: Option<String>,
}

impl CallFact {
    /// True if the summary is complete and has no effect on the world: no write, no I/O, and
    /// no other effect (R64.3-1). It can still panic.
    #[must_use]
    pub fn pure(&self) -> bool {
        self.summary && self.world.is_none()
    }
}

/// The facts of the calls of a body, by the source place of the call.
pub type CallFacts = BTreeMap<Place, Vec<CallFact>>;

/// [R95.2-1] The call facts of a form of the equivalence check. `None` for a form that the
/// check does not read (no form, or a body with no form: the mark `u`).
pub fn call_facts(form: &str) -> Option<CallFacts> {
    let value: serde_json::Value = serde_json::from_str(form).ok()?;
    if value.get("u").is_some_and(|cause| !cause.is_null()) {
        return None;
    }
    let files: Vec<String> = value
        .get("f")?
        .as_array()
        .map_or_default(|list| list.iter().filter_map(|file| file.as_str().map(str::to_string)).collect());
    let mut out: CallFacts = BTreeMap::new();
    for block in value.get("b")?.as_array()? {
        let Some(term) = block.get("t") else { continue };
        let Some(call) = term.get("k").and_then(|kind| kind.get("Call")).and_then(|call| call.get(0)) else {
            continue;
        };
        let Some([file, start, end]) = term
            .get("r")
            .and_then(|place| place.as_array())
            .map(|place| place.iter().map(serde_json::Value::as_i64).collect::<Vec<_>>())
            .as_deref()
            .map(|place| {
                [
                    place.first().copied().flatten(),
                    place.get(1).copied().flatten(),
                    place.get(2).copied().flatten(),
                ]
            })
        else {
            continue;
        };
        let (Some(file), Some(start), Some(end)) = (
            file.and_then(|file| usize::try_from(file).ok()).and_then(|file| files.get(file)),
            start.and_then(|start| usize::try_from(start).ok()),
            end.and_then(|end| usize::try_from(end).ok()),
        ) else {
            continue;
        };
        let summary = call.get("e").filter(|summary| summary.is_object());
        let fact = CallFact {
            summary: summary.is_some(),
            world: summary
                .and_then(|summary| summary.get("w"))
                .and_then(|cause| cause.as_str())
                .map(str::to_string),
            panics: summary.is_none_or(|summary| summary.get("p").and_then(serde_json::Value::as_bool).unwrap_or(false)),
            resolved: call.get("w").and_then(|name| name.as_str()).map(str::to_string),
        };
        out.entry(Place {
            file: file.clone(),
            start,
            end,
        })
        .or_default()
        .push(fact);
    }
    Some(out)
}

/// [R95.2-1] The summary of the call element at a place: `Some((pure, panics))` if each call of
/// the form at the place has a complete summary; `None` if a call has no summary or the form has
/// no call at the place (then the call is an effect, as before).
fn summary_at(facts: Option<&CallFacts>, place: Option<&Place>) -> Option<(bool, bool)> {
    let list = facts?.get(place?)?;
    if list.is_empty() || list.iter().any(|fact| !fact.summary) {
        return None;
    }
    Some((list.iter().all(CallFact::pure), list.iter().any(|fact| fact.panics)))
}

// ---------------------------------------------------------------------------------------------
// [R95.3-1] [R95.4-1] The generic arguments of a call.

/// The primitive types of the language (a language fact): a generic parameter with such a name
/// hides the type in the text, so the check does not replace it.
const PRIMITIVES: &[&str] = &[
    "bool", "char", "str", "u8", "u16", "u32", "u64", "u128", "usize", "i8", "i16", "i32", "i64", "i128", "isize", "f16", "f32", "f64", "f128",
];

fn ident_char(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

/// The end of the type text that starts at `at`: the first `,`, `;`, ` as `, or closing bracket
/// at the depth 0.
fn type_end(text: &str, at: usize) -> usize {
    let bytes = text.as_bytes();
    let mut depth = 0i32;
    let mut index = at;
    while index < bytes.len() {
        match bytes[index] {
            b'>' if index > 0 && bytes[index - 1] == b'-' => {}
            b'<' | b'(' | b'[' | b'{' => depth += 1,
            b'>' | b')' | b']' | b'}' | b',' | b';' if depth == 0 => return index,
            b'>' | b')' | b']' | b'}' => depth -= 1,
            b' ' if depth == 0 && text[index..].starts_with(" as ") => return index,
            _ => {}
        }
        index += 1;
    }
    index
}

/// The path of a call text with no generic arguments (`depot::Wrap::<u32>::get` gives
/// `depot::Wrap::get`, `<depot::Wrap<u32> as depot::Tax>::rate` gives `<depot::Wrap as
/// depot::Tax>::rate`): a bracket group `<…>` after a name or after `::` goes.
#[must_use]
pub fn skeleton(path: &str) -> String {
    let bytes = path.as_bytes();
    let mut out = String::with_capacity(path.len());
    let mut index = 0;
    while index < bytes.len() {
        let after_name = index > 0 && (ident_char(bytes[index - 1]) || bytes[index - 1] == b':');
        if bytes[index] == b'<' && after_name {
            let mut depth = 0i32;
            let mut end = index;
            while end < bytes.len() {
                match bytes[end] {
                    b'>' if end > 0 && bytes[end - 1] == b'-' => {}
                    b'<' => depth += 1,
                    b'>' => {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    _ => {}
                }
                end += 1;
            }
            while out.ends_with(':') {
                out.pop();
            }
            index = end + 1;
            continue;
        }
        out.push(bytes[index] as char);
        index += 1;
    }
    out
}

/// [R95.3-1] The generic arguments of a call for a body with the name `name` and the generic
/// parameters `params`, in the order of the parameters. A parameter that the name shows
/// (`depot::Wrap::<T>::get`, `<depot::Wrap<T> as depot::Tax>::rate`) takes the type at its place
/// in the call path; the other parameters take the arguments after the name
/// (`depot::part::<u32>`), in order. A lifetime argument is not a parameter of the text. `None`
/// if the two paths do not fit.
#[must_use]
pub fn bind_args(call: &str, name: &str, params: &[String]) -> Option<Vec<String>> {
    let mut bound: BTreeMap<&str, String> = BTreeMap::new();
    let (c, n) = (call.as_bytes(), name.as_bytes());
    let (mut i, mut j) = (0usize, 0usize);
    while j < n.len() {
        let starts = j == 0 || !(ident_char(n[j - 1]) || n[j - 1] == b'\'' || n[j - 1] == b':' || n[j - 1] == b'.');
        if starts && ident_char(n[j]) {
            let end = name[j..].bytes().position(|byte| !ident_char(byte)).map_or(n.len(), |found| j + found);
            let word = &name[j..end];
            if params.iter().any(|param| param == word) {
                let stop = type_end(call, i);
                let value = &call[i..stop];
                if value.is_empty() {
                    return None;
                }
                match bound.get(word) {
                    Some(known) if known != value => return None,
                    _ => {
                        bound.insert(word, value.to_string());
                    }
                }
                (i, j) = (stop, end);
                continue;
            }
        }
        if i >= c.len() || c[i] != n[j] {
            return None;
        }
        i += 1;
        j += 1;
    }
    let rest = &call[i..];
    let trailing: Vec<String> = if rest.is_empty() {
        Vec::new()
    } else {
        split_list(rest.strip_prefix("::<")?.strip_suffix('>')?)
            .into_iter()
            .filter(|arg| !arg.starts_with('\''))
            .collect()
    };
    let open = params.iter().filter(|param| !bound.contains_key(param.as_str())).count();
    if open != trailing.len() {
        return None;
    }
    let mut trailing = trailing.into_iter();
    params
        .iter()
        .map(|param| bound.get(param.as_str()).cloned().or_else(|| trailing.next()))
        .collect()
}

/// The text with each whole word `from` replaced by `to` (not a part of a path, a field, a
/// lifetime, or a string constant), and each const parameter `param FROM#K` by `to`.
fn replace_param(text: &str, from: &str, index: usize, to: &str) -> String {
    let marker = format!("param {from}#{index}");
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let (mut at, mut in_string, mut escaped) = (0usize, false, false);
    while at < bytes.len() {
        let c = bytes[at];
        if in_string {
            match c {
                b'\\' if !escaped => escaped = true,
                b'"' if !escaped => in_string = false,
                _ => escaped = false,
            }
            out.push(c as char);
            at += 1;
            continue;
        }
        if c == b'"' {
            in_string = true;
            out.push('"');
            at += 1;
            continue;
        }
        let starts = at == 0 || !(ident_char(bytes[at - 1]) || matches!(bytes[at - 1], b'\'' | b':' | b'.' | b'#'));
        if starts && text[at..].starts_with(&marker) && bytes.get(at + marker.len()).is_none_or(|next| !ident_char(*next)) {
            out.push_str(to);
            at += marker.len();
            continue;
        }
        if starts && text[at..].starts_with(from) && bytes.get(at + from.len()).is_none_or(|next| !ident_char(*next) && *next != b'#') {
            out.push_str(to);
            at += from.len();
            continue;
        }
        let width = text[at..].chars().next().map_or(1, char::len_utf8);
        out.push_str(&text[at..at + width]);
        at += width;
    }
    out
}

/// [R95.3-1] The text of a generic callee with each generic parameter replaced by the argument
/// of the call: a type parameter at each place of its name, and a const parameter at each place
/// `param N#k`. `Err`: the cause why the check does not replace them.
fn substitute(text: &Text, args: &[String]) -> Result<Text, String> {
    if args.len() != text.generics.len() {
        return Err(format!(
            "the call has {} generic argument(s), and the callee has {} generic parameter(s)",
            args.len(),
            text.generics.len()
        ));
    }
    for (name, _) in &text.generics {
        if name.is_empty() {
            return Err("a generic parameter with no name".into());
        }
        if PRIMITIVES.contains(&name.as_str()) {
            return Err(format!("the generic parameter `{name}` has the name of a primitive type"));
        }
    }
    let all = |line: &str| -> String {
        text.generics
            .iter()
            .zip(args)
            .fold(line.to_string(), |line, ((name, index), arg)| replace_param(&line, name, *index, arg))
    };
    let mut out = text.clone();
    out.generics.clear();
    out.arg_types = text.arg_types.iter().map(|ty| all(ty)).collect();
    out.ret = all(&text.ret);
    for ty in out.locals.values_mut() {
        *ty = all(ty);
    }
    for (_, list) in &mut out.blocks {
        for element in list.iter_mut() {
            element.text = all(&element.text);
        }
    }
    instance_form(&mut out);
    Ok(out)
}

/// True if a type text has no destructor by the rules of the language: a scalar, `()`, `!`, a
/// reference, a raw pointer, a function pointer, and a tuple or an array of such types.
fn no_drop_glue(ty: &str) -> bool {
    let ty = ty.trim();
    if PRIMITIVES.contains(&ty) && ty != "str"
        || matches!(ty, "()" | "!")
        || ty.starts_with('&')
        || ty.starts_with("*const ")
        || ty.starts_with("*mut ")
        || ty.starts_with("fn(")
    {
        return true;
    }
    if let Some(inner) = ty.strip_prefix('(').and_then(|rest| rest.strip_suffix(')')) {
        return split_list(inner.trim_end_matches(',')).iter().all(|part| no_drop_glue(part));
    }
    if let Some(inner) = ty.strip_prefix('[').and_then(|rest| rest.strip_suffix(']')) {
        return inner.rsplit_once("; ").is_some_and(|(item, _)| no_drop_glue(item));
    }
    false
}

/// [R95.3-1] The parts of the text of a generic body that the instance of the call does not have
/// (the compiler removes them in the MIR of an instance): an unwind edge to a block with only
/// `resume` is `unwind continue`, and a drop of a local whose type has no destructor (after the
/// replacement) is a jump to its target.
fn instance_form(text: &mut Text) {
    let resumes: BTreeSet<usize> = text
        .blocks
        .iter()
        .filter(|(_, list)| list.len() == 1 && list[0].text == "resume")
        .map(|(number, _)| *number)
        .collect();
    let types: BTreeMap<usize, String> = text
        .locals
        .clone()
        .into_iter()
        .chain(text.arg_types.iter().enumerate().map(|(index, ty)| (index + 1, ty.clone())))
        .collect();
    for (_, list) in &mut text.blocks {
        for element in list.iter_mut() {
            for block in &resumes {
                element.text = element.text.replace(&format!("unwind: bb{block}]"), "unwind continue]");
            }
            if let Some(rest) = element.text.strip_prefix("drop(_")
                && let Some((local, tail)) = rest.split_once(") -> [return: bb")
                && let Ok(local) = local.parse::<usize>()
                && let Some(target) = tail.split(',').next().and_then(|digits| digits.parse::<usize>().ok())
                && types.get(&local).is_some_and(|ty| no_drop_glue(ty))
            {
                element.text = format!("goto -> bb{target}");
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The inline of a callee at a call (R94.1-1, R94.2-1).

/// [R95.3-1] [R95.4-1] The callee of a candidate: the text of the call (`depot::part::<u32>`,
/// `<depot::Food as depot::Tax>::rate`), the name of the body, and the generic arguments of the
/// call for the generic parameters of the body.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Target {
    pub path: String,
    pub name: String,
    pub args: Vec<String>,
    /// [R95.6-1] True for a closure body that the body defines and calls.
    pub closure: bool,
}

/// The def paths of the direct calls of an element text: the text between ` {` and `}(` (a
/// qualified path `<A as B>::m` has spaces).
#[must_use]
pub fn called_paths(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(found) = text[from..].find("}(") {
        let end = from + found;
        // The start: the ` {` whose group closes at `end`.
        let bytes = text.as_bytes();
        let (mut depth, mut start) = (0i32, None);
        for index in (0..end).rev() {
            match bytes[index] {
                b'}' => depth += 1,
                b'{' if depth == 0 => {
                    start = Some(index);
                    break;
                }
                b'{' => depth -= 1,
                _ => {}
            }
        }
        if let Some(start) = start.filter(|start| *start > 0 && bytes[start - 1] == b' ') {
            let path = &text[start + 1..end];
            let plain = (!path.contains(['(', ')', ' '])) || (path.starts_with('<') && path.contains(" as "));
            if !path.is_empty() && plain {
                out.push(path);
            }
        }
        from = end + 2;
    }
    out
}

/// The blocks that a walk of the edges from `entry` reaches.
fn reached_blocks(text: &Text, entry: usize) -> BTreeSet<usize> {
    let by_number: BTreeMap<usize, &Vec<Elem>> = text.blocks.iter().map(|(number, list)| (*number, list)).collect();
    let mut seen = BTreeSet::new();
    let mut stack = vec![entry];
    while let Some(block) = stack.pop() {
        if !seen.insert(block) {
            continue;
        }
        for element in by_number.get(&block).into_iter().flat_map(|list| list.iter()) {
            stack.extend(numbers(&element.text).into_iter().filter_map(|(_, _, number)| match number {
                Num::Block(next) => Some(next),
                Num::Local(_) => None,
            }));
        }
    }
    seen
}

/// [R95.5-2] The locals that an element of the blocks that `from` reaches names.
fn mentioned_after(text: &Text, from: &[usize]) -> BTreeSet<usize> {
    let by_number: BTreeMap<usize, &Vec<Elem>> = text.blocks.iter().map(|(number, list)| (*number, list)).collect();
    let mut seen: BTreeSet<usize> = BTreeSet::new();
    let mut stack: Vec<usize> = from.to_vec();
    let mut out = BTreeSet::new();
    while let Some(block) = stack.pop() {
        if !seen.insert(block) {
            continue;
        }
        for element in by_number.get(&block).into_iter().flat_map(|list| list.iter()) {
            for (_, _, number) in numbers(&element.text) {
                match number {
                    Num::Local(local) => {
                        out.insert(local);
                    }
                    Num::Block(next) => stack.push(next),
                }
            }
        }
    }
    out
}

/// The parts of a call element of a callee.
struct Call {
    dest: String,
    fn_ty: String,
    args: Vec<String>,
    target: usize,
    /// The unwind action: `None` for `unwind continue`, `Some(block)` for a cleanup block.
    unwind: Option<usize>,
}

/// The call of `path` in an element text, or the cause why it is not a call that the check can
/// put the callee in at.
fn parse_call(text: &str, path: &str) -> Result<Call, String> {
    let marker = format!(" {{{path}}}(");
    let at = text.find(&marker).ok_or_else(|| "no direct call".to_string())?;
    let head = &text[..at];
    let (dest, fn_ty) = head.split_once(" = const ").ok_or_else(|| "no direct call".to_string())?;
    let open = at + marker.len() - 1;
    let close = matching(text, open).ok_or_else(|| "no direct call".to_string())?;
    let rest = &text[close + 1..];
    let tail = rest
        .strip_prefix(" -> [return: bb")
        .ok_or_else(|| "a call with no normal return".to_string())?;
    let (target, unwind) = tail.split_once(", ").ok_or_else(|| "a call with no normal return".to_string())?;
    let target = target.parse().map_err(|_| "a call with no normal return".to_string())?;
    let unwind = match unwind {
        "unwind continue]" => None,
        other => match other
            .strip_prefix("unwind: bb")
            .and_then(|rest| rest.strip_suffix(']'))
            .and_then(|number| number.parse().ok())
        {
            Some(block) => Some(block),
            None => return Err(format!("a call with the unwind action `{}`", other.trim_end_matches(']'))),
        },
    };
    Ok(Call {
        dest: dest.to_string(),
        fn_ty: fn_ty.to_string(),
        args: split_list(&text[open + 1..close]),
        target,
        unwind,
    })
}

/// A function type with no lifetimes: no binder `for<'a> ` and no lifetime name (`&'a T` is
/// `&T`). A lifetime has no part in the compiled code, and a late-bound lifetime is no generic
/// argument of the call.
fn plain_fn_type(text: &str) -> String {
    let mut text = text.trim().to_string();
    if let Some(rest) = text.strip_prefix("for<") {
        let mut depth = 1i32;
        let mut end = None;
        for (at, c) in rest.char_indices() {
            match c {
                '<' => depth += 1,
                '>' => {
                    depth -= 1;
                    if depth == 0 {
                        end = Some(at);
                        break;
                    }
                }
                _ => {}
            }
        }
        if let Some(end) = end {
            text = rest[end + 1..].trim_start().to_string();
        }
    }
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\'' && chars.peek().is_some_and(|next| next.is_alphabetic() || *next == '_') {
            while chars.peek().is_some_and(|next| next.is_alphanumeric() || *next == '_') {
                chars.next();
            }
            if chars.peek() == Some(&',') {
                chars.next();
                if chars.peek() == Some(&' ') {
                    chars.next();
                }
            } else if chars.peek() == Some(&' ') {
                chars.next();
            }
            continue;
        }
        out.push(c);
    }
    out
}

/// The local of a plain local text (`_3`).
fn plain_local(text: &str) -> Option<usize> {
    text.strip_prefix('_')?.parse().ok()
}

/// The local of a place text with no deref and no index: a local (`_3`), a field of a place
/// (`(_3.0: u32)`, `(_3.depot::Pair.a: u32)`), or a downcast of a place (`(_3 as depot::E::A)`).
/// `None` for each other text (an rvalue, a constant, a deref, an index).
fn place_local(text: &str) -> Option<usize> {
    if let Some(local) = plain_local(text) {
        return Some(local);
    }
    let inner = text.strip_prefix('(')?.strip_suffix(')')?;
    let (base, rest) = if inner.starts_with('(') {
        let close = matching(inner, 0)?;
        (&inner[..=close], &inner[close + 1..])
    } else {
        let end = inner.find(['.', ' ']).unwrap_or(inner.len());
        (&inner[..end], &inner[end..])
    };
    let local = place_local(base)?;
    let plain = |part: &str| !part.is_empty() && !part.contains([' ', '(', ')', ',', '*', '[']);
    if let Some(field) = rest.strip_prefix('.') {
        let (name, ty) = field.split_once(": ")?;
        (plain(name) && !ty.is_empty()).then_some(local)
    } else {
        rest.strip_prefix(" as ").filter(|variant| plain(variant)).map(|_| local)
    }
}

/// The place of an operand text that is a place (`_3`, `move _3`, `(_3.0: u32)`), with no deref
/// and no index, and its local. `None` for a constant, an rvalue, or a place through a deref.
fn operand_place(text: &str) -> Option<(String, usize)> {
    let place = text.strip_prefix("move ").unwrap_or(text);
    place_local(place).map(|local| (place.to_string(), local))
}

/// The locals of a text that something borrows.
fn borrowed(text: &Text) -> BTreeSet<usize> {
    text.elements()
        .flat_map(|element| uses(&element.text))
        .filter(|(_, kind)| *kind == Use::Borrow)
        .map(|(local, _)| local)
        .collect()
}

/// True if a block of `text` calls `path` directly.
fn calls(text: &Text, path: &str) -> bool {
    let marker = format!(" {{{path}}}(");
    text.elements().any(|element| element.text.contains(&marker))
}

/// The order keys of the elements of a text in the order of the printed text: the place of each
/// element in a walk of the blocks from the entry (a reverse postorder), then in its block: the
/// order of the run. The code of a callee runs at the place of its call, also when the call is
/// a part of a larger expression (the order of the source puts the larger expression first).
fn order_keys(text: &Text) -> Vec<OrderKey> {
    let by_number: BTreeMap<usize, &Vec<Elem>> = text.blocks.iter().map(|(number, list)| (*number, list)).collect();
    let mut seen: BTreeSet<usize> = BTreeSet::new();
    let mut post: Vec<usize> = Vec::new();
    // An iterative depth-first walk: (block, index of the next successor).
    let successors = |block: usize| -> Vec<usize> {
        by_number.get(&block).and_then(|list| list.last()).map_or_default(|last| {
            numbers(&last.text)
                .into_iter()
                .filter_map(|(_, _, number)| match number {
                    Num::Block(target) => Some(target),
                    Num::Local(_) => None,
                })
                .collect()
        })
    };
    if let Some((entry, _)) = text.blocks.first() {
        let mut stack: Vec<(usize, usize)> = vec![(*entry, 0)];
        seen.insert(*entry);
        while let Some((block, next)) = stack.pop() {
            let list = successors(block);
            match list.get(next) {
                Some(target) => {
                    stack.push((block, next + 1));
                    if by_number.contains_key(target) && seen.insert(*target) {
                        stack.push((*target, 0));
                    }
                }
                None => post.push(block),
            }
        }
    }
    let mut rank: BTreeMap<usize, usize> = post.iter().rev().enumerate().map(|(at, block)| (*block, at)).collect();
    for (number, _) in &text.blocks {
        let next = rank.len();
        rank.entry(*number).or_insert(next);
    }
    let mut blocks: Vec<&(usize, Vec<Elem>)> = text.blocks.iter().collect();
    blocks.sort_by_key(|(number, _)| *number);
    let mut out = Vec::new();
    for (number, list) in blocks {
        for index in 0..list.len() {
            out.push((String::new(), vec![(rank[number], index)]));
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------
// [R95.6-1] A closure that the body defines and calls.

/// [R95.6-1] The names of the closure bodies that a canonical text makes (`closure NAME::<…>(…)`
/// or `closure NAME(…)`).
#[must_use]
pub fn closure_bodies(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in text.lines() {
        let Some((_, rest)) = line.split_once(" = closure ") else { continue };
        let end = rest.find("::<").into_iter().chain(rest.find('(')).min().unwrap_or(rest.len());
        let name = rest[..end].to_string();
        if name.contains("{closure#") && !out.contains(&name) {
            out.push(name);
        }
    }
    out
}

/// The elements of a text that name a local: (block index, element index).
fn mentions_of(text: &Text, local: usize) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    for (block, (_, list)) in text.blocks.iter().enumerate() {
        for (index, element) in list.iter().enumerate() {
            if numbers(&element.text).iter().any(|(_, _, number)| *number == Num::Local(local)) {
                out.push((block, index));
            }
        }
    }
    out
}

/// The one element that writes a local, with its value text (after ` = `).
fn one_write(text: &Text, local: usize) -> Option<((usize, usize), String)> {
    let head = format!("_{local} = ");
    let writes: Vec<(usize, usize)> = mentions_of(text, local)
        .into_iter()
        .filter(|(block, index)| {
            uses(&text.blocks[*block].1[*index].text)
                .iter()
                .any(|(found, kind)| *found == local && *kind == Use::Write)
        })
        .collect();
    let [at] = writes[..] else { return None };
    let value = text.blocks[at.0].1[at.1].text.strip_prefix(&head)?.to_string();
    Some((at, value))
}

/// [R95.6-1] True if an element after `at` (in its block, or in a block that its block reaches)
/// writes or borrows the local.
fn written_after(text: &Text, at: (usize, usize), local: usize) -> bool {
    let touched = |element: &Elem| uses(&element.text).iter().any(|(found, kind)| *found == local && *kind != Use::Read);
    let (_, list) = &text.blocks[at.0];
    if list.iter().skip(at.1 + 1).any(touched) {
        return true;
    }
    let successors: Vec<usize> = list.last().map_or_default(|last| {
        numbers(&last.text)
            .into_iter()
            .filter_map(|(_, _, number)| match number {
                Num::Block(next) => Some(next),
                Num::Local(_) => None,
            })
            .collect()
    });
    let mut reached = BTreeSet::new();
    for next in successors {
        reached.extend(reached_blocks(text, next));
    }
    text.blocks
        .iter()
        .filter(|(number, _)| reached.contains(number))
        .any(|(_, list)| list.iter().any(touched))
}

/// The cause of a closure call of an other closure body (not a candidate).
const OTHER_CLOSURE: &str = "a call of an other closure";

/// [R95.6-1] The parts of a text that the closure call leaves after the inline: a write of a
/// local that no element reads, with a value with no effect (a borrow, a closure value, a tuple,
/// a copy of a reference) goes; a copy of a reference `_x = no_retag P` forwards into its uses;
/// a deref `(*_r)` of a borrow `_r = &shared P` or `&mut P` with one write, whose other uses are
/// such derefs, is the place `P` (the borrow rules keep `P` from a change while the borrow
/// lives).
fn closure_cleanup(text: &mut Text) {
    let quiet = |value: &str| {
        value.starts_with("&shared ")
            || value.starts_with("&mut ")
            || value.starts_with("closure ")
            || value.starts_with("tuple(")
            || value.starts_with("no_retag ")
            || value == "const ()"
    };
    loop {
        let mut changed = false;
        let top = text.top_local();
        for local in 1..=top {
            if local <= text.args() {
                continue;
            }
            let found = mentions_of(text, local);
            let Some((at, value)) = one_write(text, local) else { continue };
            if found.len() == 1 && quiet(&value) {
                text.blocks[at.0].1.remove(at.1);
                changed = true;
                break;
            }
            if let Some(source) = value.strip_prefix("no_retag ").and_then(plain_local)
                && !borrowed(text).contains(&local)
            {
                text.blocks[at.0].1.remove(at.1);
                for (_, list) in &mut text.blocks {
                    for element in list.iter_mut() {
                        element.text = renumber(
                            &element.text,
                            &|found| if found == local { format!("_{source}") } else { format!("_{found}") },
                            &|block| block,
                        );
                    }
                }
                changed = true;
                break;
            }
            let place = value.strip_prefix("&shared ").or_else(|| value.strip_prefix("&mut ")).filter(|place| {
                place_local(place).is_some()
                    || place
                        .strip_prefix("(*_")
                        .and_then(|rest| rest.strip_suffix(')'))
                        .is_some_and(|digits| digits.parse::<usize>().is_ok())
            });
            if let Some(place) = place {
                let deref = format!("(*_{local})");
                let only_derefs = found.iter().filter(|spot| **spot != at).all(|(block, index)| {
                    let element = &text.blocks[*block].1[*index].text;
                    numbers(element).iter().filter(|(_, _, number)| *number == Num::Local(local)).count() == element.matches(&deref).count()
                });
                if found.len() > 1 && only_derefs {
                    let place = place.to_string();
                    text.blocks[at.0].1.remove(at.1);
                    for (_, list) in &mut text.blocks {
                        for element in list.iter_mut() {
                            element.text = element.text.replace(&deref, &place);
                        }
                    }
                    changed = true;
                    break;
                }
            }
        }
        if !changed {
            changed = (text.args() + 1..=text.top_local()).any(|local| forward_copy(text, local));
        }
        if !changed {
            break;
        }
    }
}

/// The blocks that each block names in its elements (the edges), and the count of the
/// references to each block.
fn references(text: &Text) -> BTreeMap<usize, usize> {
    let mut count: BTreeMap<usize, usize> = BTreeMap::new();
    for element in text.elements() {
        for (_, _, number) in numbers(&element.text) {
            if let Num::Block(block) = number {
                *count.entry(block).or_default() += 1;
            }
        }
    }
    count
}

/// The rules 3, 3b, and 3c of the normal form of the driver (`semilla-mir`, `normalize.rs`) at
/// the places that the inline makes: a jump over a block with only a `goto`, the merge of a
/// block with its only predecessor, and the forward of a copy into the local of the result and
/// into a new local of an argument, in one block.
fn normal_form(text: &mut Text, dest: usize, fresh: &[usize]) -> (usize, usize) {
    let entry = text.blocks.first().map(|(number, _)| *number);
    // [R95.3-1] A block of the callee that no edge reaches (a cleanup block of a generic body
    // with no unwind edge left) never runs.
    if let Some(entry) = entry {
        let reached = reached_blocks(text, entry);
        text.blocks.retain(|(number, _)| reached.contains(number));
    }
    // [R95.5-1] A write of `()` into a local of the callee that no element reads has no effect
    // (the value of an `if` with no `else` before an early `return`).
    let mentions = |text: &Text, local: usize| {
        text.elements()
            .flat_map(|element| numbers(&element.text))
            .filter(|(_, _, number)| *number == Num::Local(local))
            .count()
    };
    let units: Vec<usize> = text
        .elements()
        .filter(|element| element.callee)
        .filter_map(|element| element.text.strip_suffix(" = const ()").and_then(plain_local))
        .filter(|local| *local != dest && mentions(text, *local) == 1)
        .collect();
    let before = text.elements().count();
    for (_, list) in &mut text.blocks {
        list.retain(|element| {
            !(element.callee
                && element
                    .text
                    .strip_suffix(" = const ()")
                    .and_then(plain_local)
                    .is_some_and(|local| units.contains(&local)))
        });
    }
    let units_removed = before - text.elements().count();
    loop {
        let mut changed = false;
        // Rule 3: a block with only a `goto` (not the entry block).
        if let Some(at) = text.blocks.iter().position(|(number, list)| {
            Some(*number) != entry
                && list.len() == 1
                && list[0]
                    .text
                    .strip_prefix("goto -> bb")
                    .and_then(|rest| rest.parse::<usize>().ok())
                    .is_some_and(|target| target != *number)
        }) {
            let (from, list) = text.blocks.remove(at);
            let target: usize = list[0].text["goto -> bb".len()..].parse().unwrap_or(from);
            for (_, list) in &mut text.blocks {
                for element in list.iter_mut() {
                    element.text = renumber(&element.text, &|local| format!("_{local}"), &|block| {
                        if block == from { target } else { block }
                    });
                }
            }
            changed = true;
        }
        // Rule 3b: a block that ends with a `goto` to a block with no other predecessor.
        let counts = references(text);
        let merge = text.blocks.iter().enumerate().find_map(|(at, (number, list))| {
            let target: usize = list.last()?.text.strip_prefix("goto -> bb")?.parse().ok()?;
            (target != *number && Some(target) != entry && counts.get(&target) == Some(&1)).then_some((at, target))
        });
        if let Some((at, target)) = merge
            && let Some(from) = text.blocks.iter().position(|(number, _)| *number == target)
        {
            let (_, moved) = text.blocks.remove(from);
            let at = if from < at { at - 1 } else { at };
            let list = &mut text.blocks[at].1;
            list.pop();
            list.extend(moved);
            changed = true;
        }
        if !changed {
            break;
        }
    }
    // Rule 3c, in one block: a local with one write `_t = P` (P a local or fields of a local),
    // read only after the copy in the same block, with no write of the local of P between, and
    // no borrow of the two locals in the body.
    for local in std::iter::once(dest).chain(fresh.iter().copied()) {
        forward_copy(text, local);
    }
    // [R95.5-3] A value that goes to a place through a local: `_t = V` and, as the next element
    // of the block, `P = _t`, with no other mention of `_t`, is `P = V`.
    let mut folded = 0;
    while (text.args() + 1..=text.top_local()).any(|local| fold_into_place(text, local)) {
        folded += 1;
    }
    (folded, units_removed)
}

/// [R95.5-3] The result of a call in a place that is not a local: the old code writes the value
/// into the place (`P = V`), and the code in place writes it into a local that the next element
/// copies into the place (`_t = V; P = _t`). With no other mention of `_t` and no borrow of it,
/// the two elements are `P = V`: the value is evaluated first in each form, and no element is
/// between them. True if the two elements fold.
fn fold_into_place(text: &mut Text, local: usize) -> bool {
    let found = mentions_of(text, local);
    let [(block, first), (other, second)] = found[..] else { return false };
    if block != other || second != first + 1 || borrowed(text).contains(&local) {
        return false;
    }
    let list = &text.blocks[block].1;
    let Some(value) = list[first].text.strip_prefix(&format!("_{local} = ")) else {
        return false;
    };
    let Some(place) = list[second].text.strip_suffix(&format!(" = _{local}")) else {
        return false;
    };
    // A value with an edge (a call) is a terminator, and a place that names the local is no fold.
    if value.contains("-> [") || numbers(place).iter().any(|(_, _, number)| *number == Num::Local(local)) || assigned(&list[second].text).is_none() {
        return false;
    }
    let folded = format!("{place} = {value}");
    // The folded element keeps the place of the value (the code of the callee).
    let list = &mut text.blocks[block].1;
    list[first].text = folded;
    list.remove(second);
    true
}

/// Rule 3c of the normal form for one local (see `normal_form`): true if the copy went forward.
fn forward_copy(text: &mut Text, local: usize) -> bool {
    let borrowed = borrowed(text);
    let mentions: Vec<(usize, usize, Use)> = text
        .blocks
        .iter()
        .enumerate()
        .flat_map(|(block, (_, list))| {
            list.iter().enumerate().flat_map(move |(index, element)| {
                uses(&element.text)
                    .into_iter()
                    .filter(move |(found, _)| *found == local)
                    .map(move |(_, kind)| (block, index, kind))
            })
        })
        .collect();
    let writes: Vec<&(usize, usize, Use)> = mentions.iter().filter(|(_, _, kind)| *kind != Use::Read).collect();
    let [(block, index, Use::Write)] = writes[..] else { return false };
    let (block, index) = (*block, *index);
    let element = &text.blocks[block].1[index].text;
    let Some(value) = element.strip_prefix(&format!("_{local} = ")) else {
        return false;
    };
    let Some((place, source)) = operand_place(value) else { return false };
    if borrowed.contains(&local) || borrowed.contains(&source) || source == local {
        return false;
    }
    let reads: Vec<&(usize, usize, Use)> = mentions.iter().filter(|(_, _, kind)| *kind == Use::Read).collect();
    if reads.is_empty() || reads.iter().any(|(at_block, at, _)| *at_block != block || *at <= index) {
        return false;
    }
    let last_read = reads.iter().map(|(_, at, _)| *at).max().unwrap_or(index);
    let list = &text.blocks[block].1;
    // No element between the copy and the last read writes the local of P, or names it in a
    // call or a drop (the last read can be such an element: it reads P first).
    let blocked = (index + 1..last_read).any(|at| uses(&list[at].text).iter().any(|(found, kind)| *found == source && *kind != Use::Read))
        || (index + 1..=last_read).any(|at| uses(&list[at].text).iter().any(|(found, kind)| *found == source && *kind == Use::Write));
    if blocked {
        return false;
    }
    let place = place.clone();
    let list = &mut text.blocks[block].1;
    for element in list.iter_mut().skip(index + 1).take(last_read - index) {
        element.text = renumber(
            &element.text,
            &|found| if found == local { place.clone() } else { format!("_{found}") },
            &|block| block,
        );
    }
    list.remove(index);
    true
}

/// The reborrow chain of an argument (Decided by Claude, design 94): a local `_r` of an argument
/// of the call with one write `_r = &shared (*_p)` (or `&mut`), each other mention a deref
/// `(*_r)`, and a local `_p` that the body never writes, is the place `*_p`: the two pointers
/// have one address, and no write changes `_p`. The deref reads `*_p`, and the reborrow goes.
fn reborrows(text: &mut Text, passed: &[usize]) {
    for local in passed {
        let mut write: Option<(usize, usize, usize)> = None;
        let mut fits = true;
        for (block, (_, list)) in text.blocks.iter().enumerate() {
            for (index, element) in list.iter().enumerate() {
                for (start, end, number) in numbers(&element.text) {
                    if number != Num::Local(*local) {
                        continue;
                    }
                    let text = &element.text;
                    if start == 0 && end < text.len() && text[end..].starts_with(" = &") {
                        let value = &text[end + 3..];
                        let source = ["&shared (*_", "&mut (*_"]
                            .iter()
                            .find_map(|marker| value.strip_prefix(marker))
                            .and_then(|rest| rest.strip_suffix(')'))
                            .and_then(|digits| digits.parse::<usize>().ok());
                        match (source, write) {
                            (Some(source), None) => write = Some((block, index, source)),
                            _ => fits = false,
                        }
                    } else if !(text[..start].ends_with("(*") && text[end..].starts_with(')')) {
                        fits = false;
                    }
                }
            }
        }
        let Some((block, index, source)) = write.filter(|_| fits) else {
            continue;
        };
        let written = text
            .elements()
            .flat_map(|element| uses(&element.text))
            .any(|(found, kind)| found == source && kind == Use::Write);
        if written {
            continue;
        }
        for (_, list) in &mut text.blocks {
            for element in list.iter_mut() {
                element.text = element.text.replace(&format!("(*_{local})"), &format!("(*_{source})"));
            }
        }
        text.blocks[block].1.remove(index);
    }
}

// ---------------------------------------------------------------------------------------------
// The candidates of a body pair.

/// The data of one side of a body pair: the text, the element ranges, and the name.
pub struct Side<'a> {
    pub name: &'a str,
    pub text: &'a str,
    pub record: &'a RecordElements,
}

/// The places of a list of elements (the tokens and the call).
fn places(list: &[Element]) -> BTreeSet<(Option<Place>, Option<Place>)> {
    list.iter().map(|element| (element.tokens.clone(), element.call.clone())).collect()
}

/// [R94.1-1] [R94.2-1] Checks one candidate: the callee `callee` put in at its call in the side
/// `at` (1 for an extract: the new body; 0 for an inline: the old body), then the alignment with
/// the other side. `before` is the element diff of the body pair before the check.
#[must_use]
pub fn check(sides: [&Side; 2], callee: &Side, kind: Kind, before: &ElementDiff) -> Vec<Transform> {
    check_target(
        sides,
        callee,
        &Target {
            path: callee.name.to_string(),
            name: callee.name.to_string(),
            args: Vec::new(),
            closure: false,
        },
        kind,
        before,
        None,
    )
}

/// [R95.3-1] The names of the generic parameters of the signature line of a canonical text.
#[must_use]
pub fn generic_names(text: &str) -> Vec<String> {
    let Some(list) = text
        .lines()
        .next()
        .and_then(|line| line.split_once(" generics <"))
        .and_then(|(_, list)| list.strip_suffix("> {"))
    else {
        return Vec::new();
    };
    split_list(list)
        .into_iter()
        .map(|part| part.rsplit_once('#').map_or(part.clone(), |(name, _)| name.to_string()))
        .collect()
}

/// [R95.3-1] [R95.4-1] [R95.5-1] [R95.5-2] [R95.6-1] The rules of design 95 that a check used,
/// the most specific first, each with a short text.
fn via(target: &Target, callee: &Text, closure: Option<&Text>, written: &[(usize, usize)], folded: usize, units: usize) -> Vec<(String, String)> {
    let mut out = Vec::new();
    if let Some(body) = closure {
        let by_ref = body
            .arg_types
            .iter()
            .take(body.args().saturating_sub(callee.args().saturating_sub(1)))
            .filter(|ty| ty.starts_with('&'))
            .count();
        let captures = body.args().saturating_sub(callee.args().saturating_sub(1));
        out.push((
            "R95.6-1".to_string(),
            format!("the closure with {captures} capture(s), {by_ref} by reference, called in the body"),
        ));
    }
    if target.path.starts_with('<') && !target.closure {
        out.push((
            "R95.4-1".to_string(),
            format!("the impl method that rustc resolves for the call of `{}`", target.path),
        ));
    }
    if !target.args.is_empty() {
        let names = callee.generics.iter().map(|(name, _)| name.as_str());
        let pairs: Vec<String> = names.zip(&target.args).map(|(name, arg)| format!("`{name}` = `{arg}`")).collect();
        out.push(("R95.3-1".to_string(), format!("the generic arguments of the call: {}", pairs.join(", "))));
    }
    for (param, local) in written {
        out.push((
            "R95.5-2".to_string(),
            format!("the callee writes its parameter {param}, and the caller does not read `_{local}` after the call (no copy)"),
        ));
    }
    // An early `return`: the edges into the blocks with only `return` are the ways out of the
    // callee, and the value of the `if` before the `return` is a write of `()` with no reader.
    let counts = references(callee);
    let ways: usize = callee
        .blocks
        .iter()
        .filter(|(_, list)| list.len() == 1 && list[0].text == "return")
        .map(|(number, _)| counts.get(number).copied().unwrap_or(0))
        .sum();
    if units > 0 {
        out.push((
            "R95.5-1".to_string(),
            format!(
                "an early `return`: {} way(s) out of the callee, {units} write(s) of `()` with no reader",
                ways.max(1)
            ),
        ));
    }
    if folded > 0 {
        out.push(("R95.5-3".to_string(), format!("{folded} value(s) go to their place with no local")));
    }
    out
}

/// [R94.1-3] Marks the ties of the candidates of one body pair: two candidates that hold and
/// explain a place of the same region (a call of a different callee, or a different call).
pub fn mark_ties(list: &mut [Transform]) {
    let holding: Vec<usize> = (0..list.len()).filter(|at| list[*at].holds).collect();
    let mut tied = BTreeSet::new();
    for (i, a) in holding.iter().enumerate() {
        for b in &holding[i + 1..] {
            let region: BTreeSet<&Place> = list[*a].region.iter().collect();
            if list[*b].region.iter().any(|place| region.contains(place)) {
                tied.insert(*a);
                tied.insert(*b);
            }
        }
    }
    for at in tied {
        list[at].tie = true;
    }
}

// ---------------------------------------------------------------------------------------------
// A new order of the same parts (R94.4-2, R94.4-3).

/// The class of an element for the dependence rules.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Class {
    Statement,
    Call,
    Assert,
    Drop,
    Jump,
}

fn class(text: &str) -> Class {
    if text.starts_with("assert(") {
        Class::Assert
    } else if text.starts_with("drop(") {
        Class::Drop
    } else if text.starts_with("goto ") || text.starts_with("switchInt(") || matches!(text, "return" | "resume" | "unreachable" | "abort") {
        Class::Jump
    } else if text.contains("-> [return: ") || text.contains("-> [no return") {
        Class::Call
    } else {
        Class::Statement
    }
}

/// The key of the order of the source of an element (design 40.3, rule 3): the file, the start,
/// and the end from the largest value (a longer place first).
fn source_key(place: &Place) -> OrderKey {
    (place.file.clone(), vec![(place.start, usize::MAX - place.end)])
}

/// The key of a `switchInt` element with its values in one order: a switch on distinct values
/// has the same meaning in each order of the values.
fn sorted_switch(text: &str) -> String {
    let Some((head, list)) = text.split_once(" -> [") else {
        return text.to_string();
    };
    if !head.starts_with("switchInt(") {
        return text.to_string();
    }
    let Some(list) = list.strip_suffix(']') else { return text.to_string() };
    let mut parts = split_list(list);
    let otherwise = parts.iter().position(|part| part.starts_with("otherwise: ")).map(|at| parts.remove(at));
    parts.sort_by(|a, b| {
        a.split_once(": ")
            .map(|(value, _)| value)
            .cmp(&b.split_once(": ").map(|(value, _)| value))
    });
    parts.extend(otherwise);
    format!("{head} -> [{}]", parts.join(", "))
}

/// One element of a side of the order check.
// Each bool is an independent fact of the dependence rules.
#[allow(clippy::struct_excessive_bools)]
struct Item {
    key: String,
    numbers: Vec<Num>,
    /// The chain of the element and its place in the chain.
    chain: usize,
    position: usize,
    place: Option<Place>,
    call: Option<Place>,
    order: OrderKey,
    text: String,
    /// [R95.2-1] The facts of the dependence rules: an effect (a call with no summary or with an
    /// effect, a drop, a write through a reference), a panic (a call that can panic, an
    /// `assert`, a drop), a read or a write through a reference, and a call whose summary has
    /// no effect.
    effect: bool,
    panics: bool,
    memory: bool,
    pure_call: bool,
    /// The pairs of numbers (indexes of `numbers`) that are the two operands of a symmetric
    /// operation: the printer gives them the order of their local numbers (design 47, G1).
    swaps: Vec<(usize, usize)>,
}

/// The pairs of the indexes of the local numbers of a text that are the two operands of a
/// symmetric operation (`elements::SYMMETRIC`), each operand with one local.
fn symmetric_pairs(text: &str) -> Vec<(usize, usize)> {
    let spans: Vec<(usize, usize, Num)> = numbers(text);
    let mut out = Vec::new();
    for op in elements::SYMMETRIC {
        let mut from = 0;
        while let Some(found) = text[from..].find(op) {
            let at = from + found;
            from = at + op.len();
            if at > 0 && text[..at].ends_with(|c: char| c.is_ascii_alphanumeric() || c == '_') {
                continue;
            }
            let open = at + op.len() - 1;
            let Some(close) = matching(text, open) else { continue };
            let inner = &text[open + 1..close];
            let parts = split_list(inner);
            let [a, b] = parts.as_slice() else { continue };
            let (a_start, b_start) = (open + 1, open + 1 + a.len() + 2);
            let locals_in = |start: usize, end: usize| -> Vec<usize> {
                spans
                    .iter()
                    .enumerate()
                    .filter(|(_, (s, _, number))| *s >= start && *s < end && matches!(number, Num::Local(_)))
                    .map(|(index, _)| index)
                    .collect()
            };
            if let ([x], [y]) = (
                locals_in(a_start, a_start + a.len()).as_slice(),
                locals_in(b_start, b_start + b.len()).as_slice(),
            ) {
                // The index in the list of the numbers that the key keeps (each number).
                out.push((*x, *y));
            }
        }
    }
    out
}

/// [R94.4-3] [R95.2-1] The dependence facts of one element: `(effect, panics, memory, pure
/// call)`. A call whose effect summary (R64.3-1) is complete and has no effect on the world is
/// no effect part, unless an argument is a `&mut` reference or a raw pointer (the call writes
/// its target); it reads through each reference argument; it can panic if its summary says so.
/// A call with no summary in the records is an effect that can panic, as before.
fn effect_facts(text: &Text, element: &str, facts: Option<&CallFacts>, place: Option<&Place>) -> (bool, bool, bool, bool) {
    let memory = reads_memory(element) || writes_memory(element);
    match class(element) {
        Class::Call => {
            let type_of = |local: usize| -> Option<&String> {
                text.locals
                    .get(&local)
                    .or_else(|| local.checked_sub(1).and_then(|at| text.arg_types.get(at)))
            };
            let args: Vec<usize> = element
                .find("}(")
                .and_then(|at| matching(element, at + 1).map(|close| &element[at + 2..close]))
                .map_or_default(|list| {
                    split_list(list)
                        .iter()
                        .filter_map(|arg| plain_local(arg.strip_prefix("move ").unwrap_or(arg)))
                        .collect()
                });
            let types: Vec<&String> = args.iter().filter_map(|local| type_of(*local)).collect();
            let writes = types
                .iter()
                .any(|ty| ty.starts_with("&mut ") || ty.starts_with("*mut ") || ty.starts_with("*const "));
            let reads = types.iter().any(|ty| ty.starts_with('&'));
            match summary_at(facts, place) {
                Some((true, panics)) if !writes && types.len() == args.len() => (false, panics, memory || reads, true),
                _ => (true, true, memory, false),
            }
        }
        Class::Drop => (true, true, memory, false),
        Class::Assert => (writes_memory(element), true, memory, false),
        Class::Jump => (false, false, memory, false),
        Class::Statement => (writes_memory(element), false, memory, false),
    }
}

/// [R94.4-3] The cause of a dependence of two elements, or `None` if they are independent.
fn depends(a: &Item, b: &Item) -> Option<String> {
    let (x, y) = (class(&a.text), class(&b.text));
    if x == Class::Jump || y == Class::Jump {
        return Some("a jump between the parts".into());
    }
    let sets = |text: &str| {
        let mut reads = BTreeSet::new();
        let mut writes = BTreeSet::new();
        for (local, kind) in uses(text) {
            match kind {
                Use::Read => {
                    reads.insert(local);
                }
                Use::Write => {
                    writes.insert(local);
                }
                Use::Borrow => {
                    reads.insert(local);
                    writes.insert(local);
                }
            }
        }
        (reads, writes)
    };
    let ((reads_a, writes_a), (reads_b, writes_b)) = (sets(&a.text), sets(&b.text));
    if writes_a.iter().any(|local| reads_b.contains(local) || writes_b.contains(local)) || writes_b.iter().any(|local| reads_a.contains(local)) {
        return Some("a place that one part writes and the other part reads or writes".into());
    }
    if a.effect && b.effect {
        return Some("two parts with an effect each (a call, a drop, or a write through a reference)".into());
    }
    if a.panics && b.panics {
        return Some("two parts that each can panic".into());
    }
    if (a.panics && (b.effect || b.memory)) || (b.panics && (a.effect || a.memory)) {
        return Some("a part that can panic and a part with an effect or a read through a reference".into());
    }
    if (a.effect && b.memory) || (b.effect && a.memory) {
        return Some("a part with an effect and a read through a reference".into());
    }
    None
}

#[cfg(test)]
mod tests;

// ---------------------------------------------------------------------------------------------
// [R104.4-1] The map of code across functions (design 104): N bodies into M bodies.

/// The most calls that the map check puts in for one root body on one side (Decided by Claude).
pub const MOST_MAP_CALLS: usize = 16;

/// [R104.4-1] One body of a side of a map: its name, its canonical text, and its ranges.
#[derive(Clone, Copy)]
pub struct MapBody<'a> {
    pub name: &'a str,
    pub text: &'a str,
    pub record: &'a RecordElements,
}

/// An element that differs: its place, its form (the text with no number of a local or a
/// block), and the numbers of its locals in order.
pub type ElementForm = (Option<Place>, String, Vec<usize>);

/// [R104.4-1] The result of the map check of one root body (a body of the set on the two sides
/// that a member outside it can call): each call of an inner member put in, on each side, then
/// one alignment of the two texts.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MapRoot {
    pub name: String,
    /// The calls that the check put in on each side: the callee and the place of the call.
    pub calls: [Vec<(String, Option<Place>)>; 2],
    /// The token place of each element of each text with the callees in it.
    pub places: [Vec<Place>; 2],
    /// The elements that differ after the check: old (0) and new (1).
    pub left: [Vec<Element>; 2],
    /// The element places that are equal and that come from a callee on one side at least.
    pub moved: usize,
    /// The element places that are equal.
    pub equal: usize,
    /// [R104.4-3] Why the check cannot decide: the result is "not checked".
    pub refused: Option<String>,
    /// True if the alignment has a difference with no element (a part with no source place).
    pub other: bool,
    /// [R104.7-1] The elements that differ, in the order of the text, each with its form (the
    /// text with no number of a local or a block) and the numbers of its locals in order.
    pub forms: [Vec<ElementForm>; 2],
    /// The count of the arguments of the body on each side.
    pub args: [usize; 2],
}

/// [R104.7-1] The form of an element text: each local `_N` is `_?` and each block `bbN` is `bb?`,
/// with the numbers of its locals in order.
fn element_form(text: &str) -> (String, Vec<usize>) {
    let mut out = String::new();
    let mut locals = Vec::new();
    let mut at = 0;
    for (start, end, number) in numbers(text) {
        out.push_str(&text[at..start]);
        match number {
            Num::Local(local) => {
                out.push_str("_?");
                locals.push(local);
            }
            Num::Block(_) => out.push_str("bb?"),
        }
        at = end;
    }
    out.push_str(&text[at..]);
    (out, locals)
}

/// The look-up of an inner member by its name: its body and the target of its call.
pub type Lookup<'a, 'f> = &'f dyn Fn(&str) -> Option<(MapBody<'a>, Target)>;

/// A callee that the check put in: its name and the place of the call.
type PutIn = (String, Option<Place>);

/// [R104.4-1] Puts each call of an inner member (that `lookup` gives) in at its call, until no
/// such call is left: the text, its record, and the calls that the check put in. `Err`: the
/// cause why the check cannot put a callee in (the conditions of R94.5-1).
fn put_in_members<'a>(root: MapBody<'a>, lookup: Lookup<'a, '_>) -> Result<(Text, RecordElements, Vec<PutIn>), String> {
    let mut text = parse_text(root.text, root.record).ok_or_else(|| format!("a text of `{}` that the check does not read", root.name))?;
    let mut record = root.record.clone();
    let mut calls = Vec::new();
    loop {
        let mut found: Option<((usize, usize), MapBody<'a>, Target)> = None;
        'search: for (block, (_, list)) in text.blocks.iter().enumerate() {
            for (index, element) in list.iter().enumerate() {
                for path in called_paths(&element.text) {
                    if let Some((body, target)) = lookup(path) {
                        found = Some(((block, index), body, target));
                        break 'search;
                    }
                }
            }
        }
        let Some((at, body, target)) = found else { break };
        if body.name == root.name {
            return Err(format!("`{}` calls itself: a recursive callee gives no check", root.name));
        }
        if calls.len() >= MOST_MAP_CALLS {
            return Err(format!("more than {MOST_MAP_CALLS} calls of the members in `{}`", root.name));
        }
        let callee = parse_text(body.text, body.record).ok_or_else(|| format!("a text of `{}` that the check does not read", body.name))?;
        let place = text.blocks[at.0].1[at.1].tokens.clone();
        let inlined = inline((&text, &record), at, (&callee, body.record), &target, root.name)
            .map_err(|cause| format!("`{}` cannot go in at its call in `{}`: {cause}", body.name, root.name))?;
        record = inlined.text.record(
            &inlined.files,
            &inlined.table,
            record.o,
            record.v.min(body.record.v),
            record.c,
            &inlined.declarations,
        );
        text = inlined.text;
        canonical_symmetric(&mut text);
        calls.push((body.name.to_string(), place));
    }
    Ok((text, record, calls))
}

/// [R104.4-1] [R104.4-2] [R104.4-3] The map check of one root body: each inner member of a side
/// goes in at each of its calls in the text of the root on that side, then the two texts align
/// (`elements::diff_keyed`). An element that is equal on the two sides is equal under the maps
/// of the alignment; each other element is an element that differs (a real edit).
pub fn map_root<'a>(old: MapBody<'a>, new: MapBody<'a>, lookup: [Lookup<'a, '_>; 2]) -> MapRoot {
    let mut out = MapRoot {
        name: new.name.to_string(),
        ..Default::default()
    };
    let sides = match (put_in_members(old, lookup[0]), put_in_members(new, lookup[1])) {
        (Ok(a), Ok(b)) => [a, b],
        (Err(cause), _) | (_, Err(cause)) => {
            out.refused = Some(cause);
            return out;
        }
    };
    if sides.iter().any(|(text, _, _)| text.elements().count() > MOST_ELEMENTS) {
        out.refused = Some(format!("a body with more than {MOST_ELEMENTS} elements"));
        return out;
    }
    let printed = [sides[0].0.print(), sides[1].0.print()];
    let keys = [order_keys(&sides[0].0), order_keys(&sides[1].0)];
    let Some(diff) = elements::diff_keyed((&printed[0], &sides[0].1), (&printed[1], &sides[1].1), [Some(&keys[0]), Some(&keys[1])]) else {
        out.refused = Some("the alignment has no data for the texts with the callees".into());
        return out;
    };
    let left = [places(&diff.old), places(&diff.new)];
    for side in 0..2 {
        let text = &sides[side].0;
        let mut seen: BTreeSet<(Option<Place>, Option<Place>)> = BTreeSet::new();
        for element in text.elements() {
            let key = (element.tokens.clone(), element.call.clone());
            if (key.0.is_none() && key.1.is_none()) || !seen.insert(key.clone()) {
                continue;
            }
            if let Some(tokens) = &element.tokens {
                out.places[side].push(tokens.clone());
            }
            if !left[side].contains(&key) {
                out.equal += 1;
                if element.callee {
                    out.moved += 1;
                }
            }
        }
        out.calls[side].clone_from(&sides[side].2);
        out.args[side] = text.args();
        for element in text.printed() {
            let key = (element.tokens.clone(), element.call.clone());
            if left[side].contains(&key) && element.tokens.is_some() {
                let (form, locals) = element_form(&element.text);
                out.forms[side].push((element.tokens.clone(), form, locals));
            }
        }
    }
    out.other = diff.other;
    out.left = [diff.old, diff.new];
    out
}

/// [R104.7-1] The elements of a removed region of one root (old side) that are equal to the
/// elements of an added region of another root (new side) under one map of the locals: the
/// longest common run of forms, then one map of the locals that is one to one (an argument maps
/// to the argument with the same number). The old and the new places of the matched elements.
#[must_use]
pub fn cross_match(
    old: &[(Option<Place>, String, Vec<usize>)],
    old_args: usize,
    new: &[(Option<Place>, String, Vec<usize>)],
    new_args: usize,
) -> Option<(Vec<Place>, Vec<Place>)> {
    if old.is_empty() || new.is_empty() || old.len() * new.len() > MOST_PAIRS {
        return None;
    }
    // The longest common subsequence of the forms.
    let (n, m) = (old.len(), new.len());
    let mut table = vec![vec![0u32; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            table[i][j] = if old[i].1 == new[j].1 {
                table[i + 1][j + 1] + 1
            } else {
                table[i + 1][j].max(table[i][j + 1])
            };
        }
    }
    let (mut i, mut j) = (0, 0);
    let mut pairs = Vec::new();
    while i < n && j < m {
        if old[i].1 == new[j].1 {
            pairs.push((i, j));
            i += 1;
            j += 1;
        } else if table[i + 1][j] >= table[i][j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    if pairs.is_empty() {
        return None;
    }
    let mut forward: BTreeMap<usize, usize> = BTreeMap::new();
    let mut back: BTreeMap<usize, usize> = BTreeMap::new();
    for (a, b) in &pairs {
        for (x, y) in old[*a].2.iter().zip(&new[*b].2) {
            let argument = (*x <= old_args && *x > 0) || (*y <= new_args && *y > 0);
            if argument && x != y {
                return None;
            }
            if *forward.entry(*x).or_insert(*y) != *y || *back.entry(*y).or_insert(*x) != *x {
                return None;
            }
        }
    }
    let places = |list: &[(Option<Place>, String, Vec<usize>)], index: &mut dyn Iterator<Item = usize>| -> Vec<Place> {
        index.filter_map(|at| list[at].0.clone()).collect()
    };
    Some((
        places(old, &mut pairs.iter().map(|(a, _)| *a)),
        places(new, &mut pairs.iter().map(|(_, b)| *b)),
    ))
}
