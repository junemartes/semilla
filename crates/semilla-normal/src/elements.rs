//! The element compare of a changed body (design 40.3).
//!
//! An element is a statement or a terminator of the canonical MIR text: one line in a block.
//! The driver records the source range of each element (`el` in the record). For a body that
//! is different, this module aligns the elements of the two sides and gives the elements that
//! differ, each with its source range.
//!
//! The alignment does not depend on the numbers of the locals and of the blocks:
//! 1. The key of an element is its text with each local number and each block number removed
//!    (`_3 = Add(_1, _2)` gives `_ = Add(_, _)`). The printer gives the operands of a symmetric
//!    operation an order that does not read the text of a local number (design 47, G1).
//! 2. A copy into a temporary (`_t = _p`) that the next element of the same block uses one time,
//!    with no other use, folds into that element: the use reads `_p`. (One side can have the
//!    copy and the other not: the normal form forwards a copy only if no borrow of `_p` has a
//!    path to the use, design 46.)
//! 3. The elements go in the order of the source (the start of the place, the longer place
//!    first; an element with no place takes the place of an element of its own block), not in the
//!    order of the blocks. So a swap of two branch targets, which changes
//!    the order of the blocks, does not change the order of the alignment.
//! 4. The longest common subsequence of the keys aligns the elements, with a weight: a pair of
//!    places with the same length and the same offset from the start or from the end of the
//!    body counts two times.
//! 5. The pairs vote for the pairs of their locals; the pairs with the most votes give a
//!    one-to-one map of the locals with equal types. The return local and the arguments map to
//!    themselves.
//! 6. A second alignment uses the keys with the locals of the map (a local with no partner is
//!    `?`), and its pairs vote for the locals with no partner. A pair whose locals do not agree
//!    with the map differs.
//! 7. A block starts with its first element. Each target of a terminator pair must go to two
//!    blocks whose first elements are a pair, or one of whose first elements differs. A pair
//!    that breaks this rule differs. The check runs again until no pair changes.
//! 8. Each element with no partner differs. A folded copy differs if its use differs.
//!
//! A part of the text that is not an element (the signature line, the lines after the body)
//! that differs sets `other`. If all elements align, each pair keeps the rules, and the other
//! parts are equal, the two texts are equal after a renumber of the locals and the blocks and
//! after the forward of the folded copies (a copy next to its only use keeps the behavior): the
//! blocks are the runs of elements that end with a terminator, so the same order of the
//! elements gives the same blocks.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

mod pairing;
mod regions;

use pairing::diff_body;
use regions::region_pairs;

/// A source range: the file (relative to the workspace root), and the start and end byte
/// offsets in the file as written.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Place {
    pub file: String,
    pub start: usize,
    pub end: usize,
}

/// One element that differs.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Element {
    /// The range of the tokens of the element in the source. `None`: the element has no
    /// source range (code of the standard library, of a different crate, or of the compiler).
    pub tokens: Option<Place>,
    /// The range of the outermost macro call, for an element from a macro expansion.
    pub call: Option<Place>,
    /// True for a terminator with no value of the source: `goto`, `return`, `resume`,
    /// `unreachable`, and a `drop` (design 40.3). Such an element at the end of a block is the
    /// glue of the blocks.
    #[serde(default)]
    pub glue: bool,
    /// True for a jump with no value: `goto`, `return`, `resume`, `unreachable` (fix round 2).
    #[serde(default)]
    pub jump: bool,
    /// The symbols that the element names (design 44), with the place of each definition.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub symbols: Vec<Symbol>,
}

/// A symbol that an element or a definition names (design 44): the def path, and the place of
/// the definition in a file of the workspace.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Symbol {
    pub path: String,
    pub place: Option<Place>,
}

/// A symbol of a record: the def path, the file (an index into the file list), the start, and
/// the end.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct RecordSymbol(pub String, pub i64, pub i64, pub i64);

/// The symbol of a record entry, with its place. `None` for an entry that is not valid.
#[must_use]
pub fn record_symbol(files: &[String], symbol: &RecordSymbol) -> Option<Symbol> {
    let RecordSymbol(path, file, start, end) = symbol;
    let place = match usize::try_from(*file) {
        Ok(file) => Some(Place {
            file: files.get(file)?.clone(),
            start: usize::try_from(*start).ok()?,
            end: usize::try_from(*end).ok()?,
        }),
        Err(_) => None,
    };
    Some(Symbol { path: path.clone(), place })
}

/// The definitions of a crate and the symbols that each one names (design 44): the record of
/// the driver.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecordDefs {
    pub f: Vec<String>,
    pub s: Vec<RecordSymbol>,
    /// Each definition: the index of its symbol, then pairs of a named symbol and its flags.
    pub d: Vec<Vec<u32>>,
}

impl RecordDefs {
    /// Each definition with the symbols that it names, and the flags of each one.
    #[must_use]
    pub fn entries(&self) -> Vec<(Symbol, Vec<(Symbol, u8)>)> {
        let symbol = |index: &u32| self.s.get(*index as usize).and_then(|found| record_symbol(&self.f, found));
        self.d
            .iter()
            .filter_map(|entry| {
                let own = symbol(entry.first()?)?;
                let named = entry[1..]
                    .chunks(2)
                    .filter_map(|pair| Some((symbol(pair.first()?)?, u8::try_from(*pair.get(1)?).ok()?)))
                    .collect();
                Some((own, named))
            })
            .collect()
    }
}

/// The elements that differ in a changed body, on each side.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ElementDiff {
    /// The elements of the old body with no equal partner.
    pub old: Vec<Element>,
    /// The elements of the new body with no equal partner.
    pub new: Vec<Element>,
    /// True if a part of the text that is not an element differs: the signature line, or a
    /// line after the body.
    pub other: bool,
    /// True if a record of the body has no symbol data (design 44): a driver before 8f.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub no_symbols: bool,
    /// [R151-2] The position digest of the driver that the two texts of each pair of targets
    /// share, when they differ only in position values. `None`: a pair differs in more.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub positions: Option<String>,
    /// [R97.2-1] The element table of the body pair (design 97): the texts, the ranges, the
    /// pairs, and the declarations of the locals. It is data of this process only: no store and
    /// no record has it.
    #[serde(skip)]
    pub table: Option<std::sync::Arc<Table>>,
    /// [R98.1-2] Each distinct element table of the diffs of this body pair (the targets and the
    /// checked configurations), for the graph compare of design 98: each pair of graphs takes the
    /// table that fits it. Data of this process only, as `table`.
    #[serde(skip)]
    pub graph_tables: Vec<std::sync::Arc<Table>>,
}

/// [R97.2-1] The element table of a changed body pair (design 97). The verifier has no parser
/// of the records: it reads the texts and the alignment here.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Table {
    /// The canonical text of each side.
    pub texts: [String; 2],
    /// The range of each element of each side, in the order of the text: the tokens and the
    /// outermost macro call. An element with no range has the range of its neighbor (the rule
    /// of [`diff_keyed`]), as the elements that differ have.
    pub ranges: [Vec<(Option<Place>, Option<Place>)>; 2],
    /// The pairs of the alignment: the old index, the new index, and true for an equal pair
    /// (false: a pair of elements that differ in one region, design 90).
    pub pairs: Vec<(usize, usize, bool)>,
    /// The kind and the first declaration place of each local of each side (design 45).
    pub decls: [Vec<(i64, Option<Place>)>; 2],
    /// True for each element of each side with an equal partner (a folded copy has the state of
    /// its use).
    pub same: [Vec<bool>; 2],
    /// [R100.1-1] The pairs of equal elements in two regions (old index, new index): the element
    /// moved across an anchor (design 100). Each one is also a pair of `pairs` (not equal).
    pub moved: Vec<(usize, usize)>,
}

impl ElementDiff {
    /// True for the diff of a body that is equal (no element differs).
    fn is_empty(&self) -> bool {
        self.old.is_empty() && self.new.is_empty() && !self.other
    }

    /// Adds the elements of a different diff (an other target or configuration).
    pub fn merge(&mut self, other: ElementDiff) {
        // [R151-2] Only the position changes when it changes only by the position in each diff.
        self.positions = match (self.is_empty(), other.is_empty()) {
            (true, _) => other.positions.clone(),
            (false, true) => self.positions.take(),
            (false, false) => self.positions.take().filter(|_| other.positions.is_some()),
        };
        // [R97.2-1] One table for the body pair: the tables of two diffs with elements must be
        // equal, else the body has no table (a check reads one text for each side).
        for table in &other.graph_tables {
            if !self.graph_tables.contains(table) {
                self.graph_tables.push(table.clone());
            }
        }
        self.table = match (self.table.take(), other.table.clone()) {
            (Some(known), Some(found)) if known == found => Some(known),
            (known, None) if other.is_empty() => known,
            (None, found) if self.is_empty() => found,
            _ => None,
        };
        self.old.extend(other.old);
        self.new.extend(other.new);
        unique(&mut self.old);
        unique(&mut self.new);
        self.other |= other.other;
        self.no_symbols |= other.no_symbols;
    }
}

/// Sorts a list of elements and removes the copies.
fn unique(list: &mut Vec<Element>) {
    list.sort();
    list.dedup();
}

/// The element ranges of a record, as the driver writes them (see the driver, `spans.rs`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct RecordElements {
    /// The count of the elements.
    pub n: usize,
    /// The files of the ranges.
    pub f: Vec<String>,
    /// The runs of elements with the same ranges: `[first, count, file, start, end]`, and
    /// `[call file, call start, call end]` for a span from a macro call. `file` is `-1` if the
    /// tokens have no source range.
    pub r: Vec<Vec<i64>>,
    /// The symbol table of the body (design 44).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub s: Vec<RecordSymbol>,
    /// The symbols of the elements: runs `[first, count, symbol…]`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub y: Vec<Vec<u32>>,
    /// The version of the symbol data: 0 for a record with no symbol data.
    #[serde(default)]
    pub v: u8,
    /// The declaration of each local (design 45): `[kind, file, start, end]`, then `[file,
    /// start, end]` of a type annotation. Empty for a record before 8g.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub l: Vec<Vec<i64>>,
}

impl RecordElements {
    /// The symbols of each element (design 44). `None` if the data is not valid.
    #[must_use]
    pub fn symbols(&self) -> Option<Vec<Vec<Symbol>>> {
        self.runs(&self.y)
    }

    /// The symbol list of each element from runs `[first, count, symbol…]` of the table `s`.
    fn runs(&self, runs: &[Vec<u32>]) -> Option<Vec<Vec<Symbol>>> {
        let table: Vec<Option<Symbol>> = self.s.iter().map(|symbol| record_symbol(&self.f, symbol)).collect();
        let mut out = vec![Vec::new(); self.n];
        for run in runs {
            let (first, count) = (*run.first()? as usize, *run.get(1)? as usize);
            let list: Vec<Symbol> = run[2..]
                .iter()
                .filter_map(|index| table.get(*index as usize).cloned().flatten())
                .collect();
            for index in first..first.checked_add(count)? {
                out.get_mut(index)?.clone_from(&list);
            }
        }
        Some(out)
    }

    /// The kind and the declaration ranges of each local (design 45). An entry that is not
    /// valid has the kind `-1` and no range.
    #[must_use]
    pub fn declarations(&self) -> Vec<(i64, Vec<Place>)> {
        let place = |file: &i64, start: &i64, end: &i64| -> Option<Place> {
            let file = self.f.get(usize::try_from(*file).ok()?)?.clone();
            let (start, end) = (usize::try_from(*start).ok()?, usize::try_from(*end).ok()?);
            (start <= end).then_some(Place { file, start, end })
        };
        self.l
            .iter()
            .map(|entry| {
                let kind = entry.first().copied().unwrap_or(-1);
                let places = entry.get(1..).unwrap_or_default().chunks(3).filter_map(|part| match part {
                    [file, start, end] => place(file, start, end),
                    _ => None,
                });
                (kind, places.collect())
            })
            .collect()
    }

    /// The ranges of each element: the tokens and the outermost macro call. `None` if the
    /// data is not valid.
    #[must_use]
    pub fn ranges(&self) -> Option<Vec<(Option<Place>, Option<Place>)>> {
        let mut out = vec![(None, None); self.n];
        let place = |file: i64, start: i64, end: i64| -> Option<Option<Place>> {
            if file < 0 {
                return Some(None);
            }
            let file = self.f.get(usize::try_from(file).ok()?)?.clone();
            let (start, end) = (usize::try_from(start).ok()?, usize::try_from(end).ok()?);
            (start <= end).then_some(Some(Place { file, start, end }))
        };
        for run in &self.r {
            let (first, count) = (usize::try_from(*run.first()?).ok()?, usize::try_from(*run.get(1)?).ok()?);
            let tokens = place(*run.get(2)?, *run.get(3)?, *run.get(4)?)?;
            let call = match run.get(5..8) {
                Some([file, start, end]) => place(*file, *start, *end)?,
                _ => None,
            };
            for index in first..first.checked_add(count)? {
                *out.get_mut(index)? = (tokens.clone(), call.clone());
            }
        }
        Some(out)
    }
}

/// Writes shared element ranges (for `BodyRecord::elements`).
///
/// # Errors
/// Returns the error of `serializer`.
pub fn serialize_shared<S: serde::Serializer>(value: &Option<std::sync::Arc<RecordElements>>, serializer: S) -> Result<S::Ok, S::Error> {
    value.as_deref().serialize(serializer)
}

/// Reads shared element ranges (for `BodyRecord::elements`).
///
/// # Errors
/// Returns the error of `deserializer` when the value is not a list of element ranges.
pub fn deserialize_shared<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Option<std::sync::Arc<RecordElements>>, D::Error> {
    Ok(Option::<RecordElements>::deserialize(deserializer)?.map(std::sync::Arc::new))
}

/// The parts of a canonical text.
struct Parsed<'a> {
    /// The lines that are not an element or a local declaration.
    other: Vec<&'a str>,
    /// The type of each declared local.
    locals: BTreeMap<usize, &'a str>,
    /// The count of the arguments.
    args: usize,
    /// Each element: its text and the index of its block.
    elements: Vec<(&'a str, usize)>,
}

fn parse(text: &str) -> Parsed<'_> {
    let mut parsed = Parsed {
        other: Vec::new(),
        locals: BTreeMap::new(),
        args: 0,
        elements: Vec::new(),
    };
    let mut block = 0;
    for line in text.lines() {
        if let Some(element) = line.strip_prefix("        ") {
            parsed.elements.push((element.strip_suffix(';').unwrap_or(element), block));
        } else if let Some(rest) = line.strip_prefix("    let _") {
            let (number, ty) = rest.split_once(": ").unwrap_or((rest, ""));
            let ty = ty.strip_suffix(';').unwrap_or(ty);
            match number.parse() {
                Ok(number) => {
                    parsed.locals.insert(number, ty);
                }
                Err(_) => parsed.other.push(line),
            }
        } else if let Some(rest) = line.strip_prefix("    bb") {
            block = rest.trim_end_matches(": {").parse().unwrap_or(block);
        } else if line != "    }" {
            if line.starts_with("fn _(") {
                parsed.args = arg_count(line);
                // The type of each argument: the text up to the next argument.
                for arg in 1..=parsed.args {
                    let Some(from) = line.find(&format!("_{arg}: ")).map(|at| at + format!("_{arg}: ").len()) else {
                        break;
                    };
                    let next = if arg < parsed.args {
                        format!(", _{}: ", arg + 1)
                    } else {
                        ") -> ".to_string()
                    };
                    let to = line[from..].find(&next).map_or(line.len(), |at| from + at);
                    parsed.locals.insert(arg, &line[from..to]);
                }
            }
            parsed.other.push(line);
        }
    }
    parsed
}

/// The count of the arguments of the signature line `fn _(_1: T, _2: U) -> R {`.
fn arg_count(line: &str) -> usize {
    let mut count = 0;
    while line.contains(&format!("_{}: ", count + 1)) {
        count += 1;
    }
    count
}

/// One number in an element text: a local (`_3`) or a block (`bb4`).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Number {
    Local(usize),
    Block(usize),
}

/// The key of an element (its text without the numbers of the locals and the blocks), and the
/// numbers in order.
fn key(text: &str) -> (String, Vec<Number>) {
    let spans = number_spans(text);
    let mut out = String::with_capacity(text.len());
    let mut numbers = Vec::with_capacity(spans.len());
    let mut at = 0;
    for (start, end, number) in spans {
        let prefix = if matches!(number, Number::Local(_)) { 1 } else { 2 };
        out.push_str(&text[at..start + prefix]);
        numbers.push(number);
        at = end;
    }
    out.push_str(&text[at..]);
    (out, numbers)
}

/// The numbers of an element text in order: the start and the end of each local (`_3`) and
/// each block (`bb4`), and the number.
fn number_spans(text: &str) -> Vec<(usize, usize, Number)> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut at = 0;
    let word = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'_';
    while at < bytes.len() {
        let before_ok = at == 0 || !word(bytes[at - 1]);
        let prefix = if before_ok && bytes[at] == b'_' {
            Some(1)
        } else if before_ok && text[at..].starts_with("bb") {
            Some(2)
        } else {
            None
        };
        if let Some(prefix) = prefix {
            let digits = bytes[at + prefix..].iter().take_while(|byte| byte.is_ascii_digit()).count();
            let end = at + prefix + digits;
            if digits > 0 && (end == bytes.len() || !word(bytes[end])) {
                let value = text[at + prefix..end].parse().unwrap_or(usize::MAX);
                out.push((at, end, if prefix == 1 { Number::Local(value) } else { Number::Block(value) }));
                at = end;
                continue;
            }
        }
        at += text[at..].chars().next().map_or(1, char::len_utf8);
    }
    out
}

/// The operations whose operands the printer sorts (see the driver, `print.rs`, `binary`): the
/// order of the operands has no effect.
pub(crate) const SYMMETRIC: &[&str] = &[
    "Add(",
    "Mul(",
    "BitAnd(",
    "BitOr(",
    "BitXor(",
    "Eq(",
    "Ne(",
    "AddUnchecked(",
    "MulUnchecked(",
    "CheckedAdd(",
    "CheckedMul(",
];

/// The most cells of the table of the longest common subsequence. A larger middle part is not
/// aligned: each of its elements differs (a doubt gives "different", never "equal").
const MOST_CELLS: usize = 4_000_000;

/// [R100.5-1] The alignment with the source node of each pair (design 100): `node(i, j)` is
/// `Some(true)` when the two places are the same source node (the same layout of the element
/// places around them, [`fingerprints`]), `Some(false)` when they are two other nodes, and `None`
/// when no layout is known. A pair of the same source node counts two times more, so the parts of
/// one construct (the state machine of one `.await`) pair with the parts of the same construct,
/// not with an equal construct at the same offset from the end of the body. The common start and
/// end align first only with pairs that are not of two other nodes.
pub(crate) fn align_weighted(
    old: &[String],
    new: &[String],
    anchored: impl Fn(usize, usize) -> bool,
    node: impl Fn(usize, usize) -> Option<bool>,
) -> Vec<(usize, usize)> {
    let fixed = |i: usize, j: usize| anchored(i, j) && node(i, j) != Some(false);
    let start = (0..old.len().min(new.len())).take_while(|&i| old[i] == new[i] && fixed(i, i)).count();
    let end = (0..(old.len() - start).min(new.len() - start))
        .take_while(|&k| old[old.len() - 1 - k] == new[new.len() - 1 - k] && fixed(old.len() - 1 - k, new.len() - 1 - k))
        .count();
    let mut pairs: Vec<(usize, usize)> = (0..start).map(|i| (i, i)).collect();
    let (a, b) = (&old[start..old.len() - end], &new[start..new.len() - end]);
    if !a.is_empty() && !b.is_empty() && (a.len() + 1).saturating_mul(b.len() + 1) <= MOST_CELLS {
        let width = b.len() + 1;
        let weight = |i: usize, j: usize| 1 + u32::from(anchored(start + i, start + j)) + 2 * u32::from(node(start + i, start + j) == Some(true));
        let mut table = vec![0u32; (a.len() + 1) * width];
        for i in (0..a.len()).rev() {
            for j in (0..b.len()).rev() {
                let skip = table[(i + 1) * width + j].max(table[i * width + j + 1]);
                table[i * width + j] = if a[i] == b[j] {
                    skip.max(table[(i + 1) * width + j + 1] + weight(i, j))
                } else {
                    skip
                };
            }
        }
        let (mut i, mut j) = (0, 0);
        while i < a.len() && j < b.len() {
            if a[i] == b[j] && table[i * width + j] == table[(i + 1) * width + j + 1] + weight(i, j) {
                pairs.push((start + i, start + j));
                i += 1;
                j += 1;
            } else if table[(i + 1) * width + j] >= table[i * width + j + 1] {
                i += 1;
            } else {
                j += 1;
            }
        }
    }
    pairs.extend((0..end).map(|k| (old.len() - end + k, new.len() - end + k)));
    pairs
}

/// Folds each copy into a temporary (`_t = _p`) that the next element of the same block uses,
/// when the temporary has no other use: the use reads `_p` in its key. Returns the use of each
/// folded copy. The copy and its use are next to each other, so no write is between them.
fn fold_copies(parsed: &Parsed, keys: &mut [(String, Vec<Number>)], args: usize) -> Vec<Option<usize>> {
    let mut uses: BTreeMap<usize, usize> = BTreeMap::new();
    for (_, numbers) in keys.iter() {
        for number in numbers {
            if let Number::Local(local) = number {
                *uses.entry(*local).or_default() += 1;
            }
        }
    }
    let mut folded = vec![None; keys.len()];
    for index in 0..keys.len().saturating_sub(1) {
        let (Number::Local(temp), Number::Local(source)) = (match keys[index].1[..] {
            [first, second] if keys[index].0 == "_ = _" => (first, second),
            _ => continue,
        }) else {
            continue;
        };
        let next = index + 1;
        let typed = parsed.locals.get(&temp).is_some_and(|ty| parsed.locals.get(&source) == Some(ty));
        if temp <= args
            || !typed
            || parsed.elements[next].1 != parsed.elements[index].1
            || uses.get(&temp) != Some(&2)
            || !keys[next].1.contains(&Number::Local(temp))
        {
            continue;
        }
        for number in &mut keys[next].1 {
            if *number == Number::Local(temp) {
                *number = Number::Local(source);
            }
        }
        folded[index] = Some(next);
    }
    folded
}

/// The place of an element for its order: the outermost macro call, else its tokens.
pub(crate) fn place_of(ranges: &(Option<Place>, Option<Place>)) -> Option<&Place> {
    ranges.1.as_ref().or(ranges.0.as_ref())
}

/// The file, the first start, and the last end of the places of a body (in the file of its
/// first place).
fn bounds(ranges: &[(Option<Place>, Option<Place>)]) -> Option<(String, usize, usize)> {
    let file = ranges.iter().find_map(place_of)?.file.clone();
    let places = ranges.iter().filter_map(place_of).filter(|place| place.file == file);
    let (start, end) = places.fold((usize::MAX, 0), |(start, end), place| (start.min(place.start), end.max(place.end)));
    Some((file, start, end))
}

/// The element whose place an element with no range takes (design 40.3, alignment 9; FIX 2 of
/// design 45): the next element of its own block with a range (the driver wraps a value as
/// opaque just before its use), else the next element with a range (an `opaque` call ends its
/// block, and its value goes to the next block), else the element before it. An element with a
/// range takes its own place. The order of the alignment and the owner rules use the same place.
fn near(blocks: &[usize], ranges: &[(Option<Place>, Option<Place>)], index: usize) -> usize {
    let has_range = |at: &usize| ranges[*at].0.is_some() || ranges[*at].1.is_some();
    if has_range(&index) {
        return index;
    }
    let block = blocks[index];
    let in_block = |at: &usize| blocks[*at] == block && has_range(at);
    (index + 1..ranges.len())
        .find(in_block)
        .or_else(|| (index + 1..ranges.len()).find(has_range))
        .or_else(|| (0..index).rev().find(has_range))
        .unwrap_or(index)
}

/// The elements in the order of the source: by the start of their place, the longer place
/// first. An element with no place takes the place of [`near`]. A folded copy is not in the
/// list.
fn source_order(blocks: &[usize], ranges: &[(Option<Place>, Option<Place>)], folded: &[Option<usize>]) -> Vec<usize> {
    let mut keyed = Vec::new();
    for index in 0..ranges.len() {
        if folded[index].is_some() {
            continue;
        }
        let key = place_of(&ranges[near(blocks, ranges, index)]).map_or((String::new(), usize::MAX, 0), |place| {
            (place.file.clone(), place.start, usize::MAX - place.end)
        });
        keyed.push((key, index));
    }
    keyed.sort();
    keyed.into_iter().map(|(_, index)| index).collect()
}

/// [R100.5-1] The source node of each element (design 100): a hash of the layout of the element
/// places around its place, or `None`. The container of a place is the smallest element place
/// that holds it (the place itself included) and holds at least two other element places; the
/// key is the length of the place, its offset in the container, and the layout of the container
/// (its length and the offsets of each element place inside it). Two places with equal keys have
/// the same shape of code around them: the same source node, read from the places of the
/// compiler only (no source text). A container that is the whole body, or no container, gives
/// `None`: the layout of the body changes with each edit. The cost is the sum of the inner places
/// of each place: no search.
fn fingerprints(blocks: &[usize], ranges: &[(Option<Place>, Option<Place>)], bounds: Option<&(String, usize, usize)>) -> Vec<Option<u64>> {
    use std::hash::{Hash, Hasher};
    let Some((file, body_start, body_end)) = bounds else {
        return vec![None; ranges.len()];
    };
    let own: Vec<Option<(usize, usize)>> = (0..ranges.len())
        .map(|index| {
            place_of(&ranges[near(blocks, ranges, index)])
                .filter(|place| place.file == *file)
                .map(|place| (place.start, place.end))
        })
        .collect();
    let mut places: Vec<(usize, usize)> = own.iter().flatten().copied().collect();
    places.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.cmp(&a.1)));
    places.dedup();
    let count = places.len();
    let mut inner = vec![0usize; count];
    let mut shape = vec![0u64; count];
    let mut parent: Vec<Option<usize>> = vec![None; count];
    let mut stack: Vec<usize> = Vec::new();
    for at in 0..count {
        let (start, end) = places[at];
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        (end - start).hash(&mut hasher);
        for &(from, to) in &places[at + 1..count] {
            if from >= end {
                break;
            }
            if to <= end {
                (from - start, to - start).hash(&mut hasher);
                inner[at] += 1;
            }
        }
        shape[at] = hasher.finish();
        while let Some(&top) = stack.last() {
            if places[top].0 <= start && end <= places[top].1 {
                break;
            }
            stack.pop();
        }
        parent[at] = stack.last().copied();
        stack.push(at);
    }
    let key = |at: usize| -> Option<u64> {
        let mut container = at;
        let mut steps = 0;
        while inner[container] < 2 {
            container = parent[container]?;
            steps += 1;
            if steps > 64 {
                return None;
            }
        }
        if places[container] == (*body_start, *body_end) {
            return None;
        }
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        (places[at].1 - places[at].0, places[at].0 - places[container].0, shape[container]).hash(&mut hasher);
        Some(hasher.finish())
    };
    let keys: BTreeMap<(usize, usize), Option<u64>> = (0..count).map(|at| (places[at], key(at))).collect();
    own.iter()
        .map(|place| place.and_then(|place| keys.get(&place).copied().flatten()))
        .collect()
}

/// A one-to-one map of numbers.
#[derive(Default)]
struct Bijection {
    forward: BTreeMap<usize, usize>,
    back: BTreeMap<usize, usize>,
}

impl Bijection {
    fn add(&mut self, a: usize, b: usize) {
        self.forward.insert(a, b);
        self.back.insert(b, a);
    }
}

/// The diffs that this process computed (design 40.6): the configurations of a step often
/// have the same two texts. The key is a hash of the two texts and their ranges.
static DIFFS: std::sync::Mutex<Option<std::collections::HashMap<u64, Option<ElementDiff>>>> = std::sync::Mutex::new(None);

/// The most diffs in memory. Then the memory starts again.
const MOST_DIFFS: usize = 20_000;

/// [`diff`] with the diffs in memory.
pub fn diff_cached(old: (&str, &RecordElements), new: (&str, &RecordElements)) -> Option<ElementDiff> {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    (old, new).hash(&mut hasher);
    let key = hasher.finish();
    if let Some(found) = DIFFS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .as_ref()
        .and_then(|known| known.get(&key))
    {
        return found.clone();
    }
    let found = diff(old, new);
    let mut known = DIFFS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let known = known.get_or_insert_with(Default::default);
    if known.len() >= MOST_DIFFS {
        known.clear();
    }
    known.insert(key, found.clone());
    found
}

/// Compares two canonical texts with their element ranges. `None` if the ranges do not fit the
/// texts (an old record, or a text with a line that is not an element).
#[must_use]
pub fn diff(old: (&str, &RecordElements), new: (&str, &RecordElements)) -> Option<ElementDiff> {
    diff_keyed(old, new, [None, None])
}

/// [R94.1-1] The key of the order of one element in [`diff_keyed`] (design 94): a text, then a
/// list of number pairs, compared in this order. The check of design 94 gives each element the
/// place of its block in the run of the body and its place in the block.
pub type OrderKey = (String, Vec<(usize, usize)>);

/// [R94.1-1] [`diff`] with the order of the elements of a side from the keys of `order` (one key
/// for each element, in the order of the text), in place of the order of the source places. The
/// places of the output stay the places of the ranges. A side with keys has no anchored pairs
/// (the offsets of its places are not the offsets of one body).
#[must_use]
pub fn diff_keyed(old: (&str, &RecordElements), new: (&str, &RecordElements), order: [Option<&[OrderKey]>; 2]) -> Option<ElementDiff> {
    diff_inner(old, new, order, [&BTreeSet::new(), &BTreeSet::new()])
}

/// [R100.3-1] [`diff`] with the elements that the check of a transformation explains (design
/// 100): the elements of each side whose token place is in `explained` leave the rest of their
/// region before it pairs (R100.1-1 to R100.1-3), so the rest pairs only with the elements that no
/// transformation explains. The equal pairs (step (a) of R90.1-1) do not change.
#[must_use]
pub fn diff_explained(old: (&str, &RecordElements), new: (&str, &RecordElements), explained: [&BTreeSet<Place>; 2]) -> Option<ElementDiff> {
    diff_inner(old, new, [None, None], explained)
}

/// [`diff_body`] with the jump elements: a `goto`, and the MIR terminators that end a body.
fn diff_inner(
    old: (&str, &RecordElements),
    new: (&str, &RecordElements),
    order: [Option<&[OrderKey]>; 2],
    explained: [&BTreeSet<Place>; 2],
) -> Option<ElementDiff> {
    let jump = |text: &str| text.starts_with("goto -> ") || matches!(text, "return" | "resume" | "unreachable");
    diff_body(old, new, order, explained, jump)
}

/// [R98.1-3] The callee of a call element: the text in the braces before its arguments
/// (`{core::num::<impl u32>::wrapping_add}(…)`). `None`: no such text (a call through a local).
fn callee_text(text: &str) -> Option<&str> {
    let end = text.rfind(") -> ")?;
    let open = {
        let bytes = text.as_bytes();
        let mut depth = 0i32;
        let mut found = None;
        for at in (0..=end).rev() {
            match bytes[at] {
                b')' => depth += 1,
                b'(' => {
                    depth -= 1;
                    if depth == 0 {
                        found = Some(at);
                        break;
                    }
                }
                _ => {}
            }
        }
        found?
    };
    let head = text[..open].strip_suffix('}')?;
    let bytes = head.as_bytes();
    let mut depth = 0i32;
    for at in (0..bytes.len()).rev() {
        match bytes[at] {
            b'}' => depth += 1,
            b'{' if depth == 0 => return Some(&head[at + 1..]),
            b'{' => depth -= 1,
            _ => {}
        }
    }
    None
}

/// [R98.1-3] The kind of an element for the pairs by the order of a region (design 98): 0 for a
/// statement, else the class of the terminator (`switchInt`, `assert`, `goto`, `return`, `drop`,
/// `unreachable`, `resume` or `abort`, a call).
fn element_kind(parsed: &Parsed, index: usize) -> u8 {
    let (text, block) = parsed.elements[index];
    if parsed.elements.get(index + 1).is_some_and(|(_, next)| *next == block) {
        return 0;
    }
    match text.split(['(', ' ', ';']).next().unwrap_or("") {
        "switchInt" => 1,
        "assert" => 2,
        "goto" => 3,
        "return" => 4,
        "drop" => 5,
        "unreachable" => 6,
        "resume" | "abort" => 7,
        _ if text.contains(" -> ") => 8,
        _ => 9,
    }
}

/// [R90.1-1] [R100.1-1] The data of the rest of a diff: the elements that differ, for
/// [`region_pairs`] (design 100).
struct Rest<'a> {
    /// The order of the source of each side (the indices of the elements).
    order: [&'a [usize]; 2],
    /// The equal partner of each old element.
    partner: &'a [Option<usize>],
    /// True for each element with an equal partner.
    same: [&'a [bool]; 2],
    symbols: [&'a [Vec<Symbol>]; 2],
    kinds: [&'a [u8]; 2],
    texts: [&'a [&'a str]; 2],
    /// The key of each element (the text without its numbers, and the numbers).
    keys: [&'a [(String, Vec<Number>)]; 2],
    /// The map of the locals (old to new).
    locals: &'a BTreeMap<usize, usize>,
    /// [R100.3-1] The elements that the check of a transformation explains.
    explained: [&'a BTreeSet<usize>; 2],
    /// The type of each local of each side.
    types: [&'a BTreeMap<usize, &'a str>; 2],
}

/// Pairs of element indexes.
type Pairs = Vec<(usize, usize)>;

/// The data of one side of a diff.
struct Side<'a> {
    parsed: &'a Parsed<'a>,
    same: &'a [bool],
    blocks: &'a [usize],
    ranges: &'a [(Option<Place>, Option<Place>)],
    record: &'a RecordElements,
}

/// The local that an element writes: the local of the place before ` = ` (`_3 = …`,
/// `(_3.0: u32) = …`, a call `_3 = f(…) -> …`).
fn written(text: &str) -> Option<usize> {
    let (place, _) = text.split_once(" = ")?;
    if !(place.starts_with('_') || place.starts_with('(')) {
        return None;
    }
    let at = place.find('_')?;
    let digits: String = place[at + 1..].chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}

#[cfg(test)]
mod tests {
    use std::fmt::Write as _;

    use super::*;

    fn record(n: usize) -> RecordElements {
        RecordElements {
            n,
            f: vec!["src/lib.rs".into()],
            r: (0..n)
                .map(|i| {
                    let i = crate::num::count_i64(i);
                    vec![i, 1, 0, i * 10, i * 10 + 5]
                })
                .collect(),
            ..Default::default()
        }
    }

    fn text(elements: &[&str]) -> String {
        // A terminator ends its block.
        let mut out = "fn _(_1: u32) -> u32 {\n    let _0: u32;\n    let _2: u32;\n    let _3: u32;\n    bb0: {\n".to_string();
        let mut block = 0;
        for (index, element) in elements.iter().enumerate() {
            let _ = writeln!(out, "        {element};");
            if (*element == "return" || element.starts_with("switchInt")) && index + 1 < elements.len() {
                block += 1;
                let _ = write!(out, "    }}\n    bb{block}: {{\n");
            }
        }
        out.push_str("    }\n}\n");
        out
    }

    // rule+ R90.1-1
    #[test]
    fn a_changed_element_pairs_with_the_old_element_of_its_region() {
        let old = text(&["_2 = Add(_1, const u32 = 1)", "_0 = _2", "return"]);
        let new = text(&["_2 = Add(_1, const u32 = 2)", "_0 = _2", "return"]);
        let diff = super::diff((&old, &record(3)), (&new, &record(3))).unwrap();
        assert_eq!((diff.old.len(), diff.new.len()), (1, 1), "{diff:?}");
        assert_eq!(changed(&diff), vec![(0, 0)], "{diff:?}");
    }

    // rule- R90.1-1
    #[test]
    fn a_new_element_with_no_old_element_in_its_region_has_no_partner() {
        let old = text(&["_2 = Add(_1, const u32 = 1)", "_0 = _2", "return"]);
        let new = text(&["_2 = Add(_1, const u32 = 1)", "_3 = Mul(_1, const u32 = 3)", "_0 = _2", "return"]);
        let diff = super::diff((&old, &record(3)), (&new, &record(4))).unwrap();
        assert!(diff.old.is_empty() && diff.new.len() == 1, "{diff:?}");
        assert!(changed(&diff).is_empty(), "{diff:?}");
    }

    // rule+ R90.1-2 R90.7-4
    #[test]
    fn a_large_body_with_many_equal_elements_aligns_in_polynomial_time_and_the_same_each_time() {
        // 2 000 equal statements and one changed statement in the middle: the alignment is a
        // common subsequence (no search), and two runs give the same map.
        for count in [1_000usize, 2_000] {
            let mut old: Vec<String> = (0..count).map(|_| "_2 = Add(_1, const u32 = 1)".to_string()).collect();
            old.push("_0 = _2".into());
            old.push("return".into());
            let mut new = old.clone();
            new[count / 2] = "_2 = Add(_1, const u32 = 2)".into();
            let (old_text, new_text) = (
                text(&old.iter().map(String::as_str).collect::<Vec<_>>()),
                text(&new.iter().map(String::as_str).collect::<Vec<_>>()),
            );
            let started = std::time::Instant::now();
            let first = super::diff((&old_text, &record(count + 2)), (&new_text, &record(count + 2))).unwrap();
            let second = super::diff((&old_text, &record(count + 2)), (&new_text, &record(count + 2))).unwrap();
            assert!(started.elapsed().as_secs() < 60, "{count}: {:?}", started.elapsed());
            assert_eq!(first, second);
            // Each element that differs is in one region with its partner.
            assert_eq!(changed(&first).len(), first.old.len().min(first.new.len()), "{count}");
            assert_ne!(first.new, [] as [crate::elements::Element; 0]);
        }
    }

    #[test]
    fn a_new_statement_shifts_no_other_element() {
        let old = text(&["_2 = Add(_1, const u32 = 1)", "_0 = _2", "return"]);
        let new = text(&["_2 = Mul(_1, const u32 = 3)", "_3 = Add(_1, const u32 = 1)", "_0 = _3", "return"]);
        let diff = super::diff((&old, &record(3)), (&new, &record(4))).unwrap();
        assert!(diff.old.is_empty(), "{diff:?}");
        assert_eq!(diff.new.len(), 1);
        assert_eq!(diff.new[0].tokens.as_ref().unwrap().start, 0);
        assert!(!diff.other);
    }

    #[test]
    fn a_swap_of_two_operands_differs() {
        let old = text(&["_2 = Sub(_1, _3)", "_0 = _2", "return"]);
        let new = text(&["_2 = Sub(_3, _1)", "_0 = _2", "return"]);
        let diff = super::diff((&old, &record(3)), (&new, &record(3))).unwrap();
        assert_eq!((diff.old.len(), diff.new.len()), (1, 1), "{diff:?}");
    }

    #[test]
    fn a_swap_of_two_targets_differs() {
        let old = text(&[
            "switchInt(_1) -> [0: bb1, otherwise: bb2]",
            "_0 = const u32 = 1",
            "return",
            "_0 = const u32 = 2",
            "return",
        ]);
        let new = text(&[
            "switchInt(_1) -> [0: bb2, otherwise: bb1]",
            "_0 = const u32 = 1",
            "return",
            "_0 = const u32 = 2",
            "return",
        ]);
        let diff = super::diff((&old, &record(5)), (&new, &record(5))).unwrap();
        assert!(!diff.old.is_empty() && !diff.new.is_empty(), "{diff:?}");
    }

    #[test]
    fn a_changed_local_type_and_a_changed_signature_differ() {
        let old = text(&["_2 = _1", "_0 = _2", "return"]);
        let new = old.replace("let _2: u32", "let _2: u64");
        let found = diff((&old, &record(3)), (&new, &record(3))).unwrap();
        assert_ne!(found.old, [] as [crate::elements::Element; 0]);
        let new = old.replace("fn _(_1: u32)", "fn _(_1: u64)");
        assert!(diff_other(&old, &new));
    }

    fn diff_other(old: &str, new: &str) -> bool {
        diff((old, &record(3)), (new, &record(3))).unwrap().other
    }

    #[test]
    fn ranges_that_do_not_fit_give_no_diff() {
        let old = text(&["_0 = _1", "return"]);
        assert!(diff((&old, &record(3)), (&old, &record(2))).is_none());
        let runs = RecordElements {
            n: 2,
            f: vec!["a.rs".into()],
            r: vec![vec![0, 2, 0, 4, 9, 0, 1, 20]],
            ..Default::default()
        };
        let ranges = runs.ranges().unwrap();
        assert_eq!(ranges[1].0.as_ref().unwrap().start, 4);
        assert_eq!(ranges[1].1.as_ref().unwrap().end, 20);
    }

    /// The element ranges with the given starts (each range has the length 5).
    fn record_at(starts: &[usize]) -> RecordElements {
        RecordElements {
            n: starts.len(),
            f: vec!["src/lib.rs".into()],
            r: starts
                .iter()
                .enumerate()
                .map(|(i, start)| {
                    vec![
                        crate::num::count_i64(i),
                        1,
                        0,
                        crate::num::count_i64(*start),
                        crate::num::count_i64(*start) + 5,
                    ]
                })
                .collect(),
            ..Default::default()
        }
    }

    /// A text with explicit blocks.
    fn blocks(blocks: &[&[&str]]) -> String {
        let mut out = "fn _(_1: u32) -> u32 {\n    let _0: u32;\n    let _2: u32;\n    let _3: u32;\n".to_string();
        for (index, block) in blocks.iter().enumerate() {
            let _ = writeln!(out, "    bb{index}: {{");
            for element in *block {
                let _ = writeln!(out, "        {element};");
            }
            out.push_str("    }\n");
        }
        out.push_str("}\n");
        out
    }

    // rule+ R98.1-3
    // rule- R98.1-3
    #[test]
    fn the_rest_of_a_region_pairs_by_order_with_the_elements_of_its_own_kind() {
        // The old call and the new call are in one region with a new `goto` before the new
        // call. With no symbols, the rest pairs by order: the call pairs with the call, never
        // with the `goto`.
        let old = blocks(&[
            &[
                "_2 = Add(_1, const u32 = 1)",
                "_3 = const fn(u32) -> u32 {demo::f}(_2) -> [return: bb1, unwind continue]",
            ],
            &["_0 = _3", "return"],
        ]);
        let new = blocks(&[
            &["_2 = Add(_1, const u32 = 1)", "goto -> bb1"],
            &["_3 = const fn(u32, u32) -> u32 {demo::g}(_2, const u32 = 5) -> [return: bb2, unwind continue]"],
            &["_0 = _3", "return"],
        ]);
        let diff = super::diff((&old, &record_at(&[0, 10, 20, 30])), (&new, &record_at(&[0, 8, 10, 20, 30]))).unwrap();
        assert_eq!(changed(&diff), vec![(10, 10)], "{diff:?}");
        // The negative case: the `goto` (at 8) is new code with no partner.
        assert!(!changed(&diff).iter().any(|(_, b)| *b == 8), "{diff:?}");
        assert!(
            diff.new
                .iter()
                .any(|element| element.tokens.as_ref().is_some_and(|place| place.start == 8)),
            "{diff:?}"
        );
        // Two calls of one callee pair first: the old call of `f` pairs with the new call of
        // `f`, not with the new call of `g` before it (a callee of the standard library has no
        // symbol, so the order decided before).
        let old = blocks(&[
            &[
                "_2 = Add(_1, const u32 = 1)",
                "_3 = const fn(u32) -> u32 {demo::f}(_2, const u32 = 1) -> [return: bb1, unwind continue]",
            ],
            &["_0 = _3", "return"],
        ]);
        let new = blocks(&[
            &[
                "_2 = Add(_1, const u32 = 1)",
                "_4 = const fn(u32) -> u32 {demo::g}(_2) -> [return: bb1, unwind continue]",
            ],
            &["_3 = const fn(u32) -> u32 {demo::f}(_4, const u32 = 2) -> [return: bb2, unwind continue]"],
            &["_0 = _3", "return"],
        ]);
        let diff = super::diff((&old, &record_at(&[0, 10, 20, 30])), (&new, &record_at(&[0, 8, 10, 20, 30]))).unwrap();
        assert_eq!(changed(&diff), vec![(10, 10)], "{diff:?}");
    }

    /// The starts of the places of each pair of two elements that differ: (old, new).
    fn changed(diff: &ElementDiff) -> Vec<(usize, usize)> {
        let table = diff.table.as_ref().expect("a table");
        let start = |side: usize, index: usize| table.ranges[side][index].0.as_ref().map(|place| place.start);
        let pairs: BTreeSet<(usize, usize)> = table
            .pairs
            .iter()
            .filter(|(.., equal)| !equal)
            .filter_map(|(a, b, _)| Some((start(0, *a)?, start(1, *b)?)))
            .collect();
        pairs.into_iter().collect()
    }

    /// The callee of each pair of two calls of a diff: (old callee, new callee).
    fn call_pairs(diff: &ElementDiff) -> Vec<(String, String)> {
        let table = diff.table.as_ref().expect("a table");
        let element = |side: usize, index: usize| -> String {
            let text = table.texts[side]
                .lines()
                .filter_map(|line| line.strip_prefix("        "))
                .nth(index)
                .unwrap_or("");
            callee_text(text).unwrap_or("").to_string()
        };
        table
            .pairs
            .iter()
            .map(|(a, b, _)| (element(0, *a), element(1, *b)))
            .filter(|(x, y)| !x.is_empty() && !y.is_empty())
            .collect()
    }

    const CALL_F: &str = "_3 = const fn(u32) -> u32 {demo::f}(_1) -> [return: bb1, unwind continue]";
    const CALL_G: &str = "_3 = const fn(u32) -> u32 {demo::g}(_1) -> [return: bb2, unwind continue]";

    // rule+ R100.1-1
    // rule- R100.1-1
    #[test]
    fn an_equal_text_pairs_across_two_regions_and_is_moved() {
        // Two calls in a new order around an anchor: each call pairs with the call of its own
        // callee, also in an other region, and the pair is "moved".
        let swap = |text: &str| {
            text.replace("bb1, unwind", "bbX, unwind")
                .replace("bb2, unwind", "bb1, unwind")
                .replace("bbX, unwind", "bb2, unwind")
        };
        let old = blocks(&[
            &["_2 = Add(_1, const u32 = 1)", CALL_F],
            &["_2 = Mul(_2, const u32 = 3)", CALL_G],
            &["_0 = _2", "return"],
        ]);
        let new = blocks(&[
            &["_2 = Add(_1, const u32 = 1)", &swap(CALL_G)],
            &["_2 = Mul(_2, const u32 = 3)", &swap(CALL_F)],
            &["_0 = _2", "return"],
        ]);
        let diff = super::diff((&old, &record_at(&[0, 10, 20, 30, 40, 42])), (&new, &record_at(&[0, 10, 20, 30, 40, 42]))).unwrap();
        let pairs = call_pairs(&diff);
        assert!(pairs.iter().all(|(x, y)| x == y), "{pairs:?}");
        let table = diff.table.as_ref().unwrap();
        assert!(!table.moved.is_empty(), "{table:?}");
        // The negative case: two calls of two callees in two regions do not pair, and no pair
        // is moved.
        let new = blocks(&[
            &["_2 = Add(_1, const u32 = 1)", &CALL_F.replace("demo::f", "demo::h")],
            &["_2 = Mul(_2, const u32 = 3)", &CALL_G.replace("demo::g", "demo::k")],
            &["_0 = _2", "return"],
        ]);
        let diff = super::diff((&old, &record_at(&[0, 10, 20, 30, 40, 42])), (&new, &record_at(&[0, 10, 20, 30, 40, 42]))).unwrap();
        assert!(diff.table.as_ref().unwrap().moved.is_empty(), "{diff:?}");
    }

    // rule+ R100.1-2
    // rule- R100.1-2
    #[test]
    fn the_rest_of_a_region_pairs_by_the_callee_before_the_order() {
        // In one region, two calls with new arguments in a new order: each pairs with the call
        // of the same callee (the order would pair `f` with `g`).
        let old = blocks(&[
            &[
                "_2 = Add(_1, const u32 = 1)",
                "_3 = const fn(u32) -> u32 {demo::f}(_2, const u32 = 1) -> [return: bb1, unwind continue]",
            ],
            &["_3 = const fn(u32) -> u32 {demo::g}(_3, const u32 = 1) -> [return: bb2, unwind continue]"],
            &["_0 = _3", "return"],
        ]);
        let new = blocks(&[
            &[
                "_2 = Add(_1, const u32 = 1)",
                "_3 = const fn(u32) -> u32 {demo::g}(_2, const u32 = 2) -> [return: bb1, unwind continue]",
            ],
            &["_3 = const fn(u32) -> u32 {demo::f}(_3, const u32 = 2) -> [return: bb2, unwind continue]"],
            &["_0 = _3", "return"],
        ]);
        let diff = super::diff((&old, &record_at(&[0, 10, 20, 30, 32])), (&new, &record_at(&[0, 10, 20, 30, 32]))).unwrap();
        let pairs = call_pairs(&diff);
        assert!(!pairs.is_empty() && pairs.iter().all(|(x, y)| x == y), "{pairs:?}");
        // The negative case: step 2 runs inside each region. The call of `g` is equal and moves
        // across the anchor `_0 = Mul(…)`; the two calls of `f` with new arguments are in two
        // regions, so they do not pair.
        let old = blocks(&[
            &[
                "_2 = Add(_1, const u32 = 1)",
                "_3 = const fn(u32) -> u32 {demo::f}(_2, const u32 = 1) -> [return: bb1, unwind continue]",
            ],
            &[
                "_0 = Mul(_2, const u32 = 3)",
                "_3 = const fn(u32) -> u32 {demo::g}(_2) -> [return: bb2, unwind continue]",
            ],
            &["return"],
        ]);
        let new = blocks(&[
            &[
                "_2 = Add(_1, const u32 = 1)",
                "_3 = const fn(u32) -> u32 {demo::g}(_2) -> [return: bb1, unwind continue]",
            ],
            &[
                "_0 = Mul(_2, const u32 = 3)",
                "_3 = const fn(u32) -> u32 {demo::f}(_2, const u32 = 2) -> [return: bb2, unwind continue]",
            ],
            &["return"],
        ]);
        let diff = super::diff((&old, &record_at(&[0, 10, 20, 30, 40])), (&new, &record_at(&[0, 10, 20, 30, 40]))).unwrap();
        assert!(!call_pairs(&diff).iter().any(|(x, y)| x == "demo::f" && y == "demo::f"), "{diff:?}");
    }

    // rule+ R100.1-3
    // rule- R100.1-3
    #[test]
    fn the_last_rest_of_a_region_pairs_by_order_with_its_own_kind() {
        // Two changed statements of one region pair by their order.
        let old = blocks(&[&[
            "_2 = Add(_1, const u32 = 1)",
            "_3 = Add(_2, const u32 = 4)",
            "_0 = Mul(_3, const u32 = 2)",
            "return",
        ]]);
        let new = blocks(&[&[
            "_2 = Add(_1, const u32 = 1)",
            "_3 = Sub(_2, const u32 = 5)",
            "_0 = Div(_3, const u32 = 3)",
            "return",
        ]]);
        let diff = super::diff((&old, &record_at(&[0, 10, 20, 30])), (&new, &record_at(&[0, 10, 20, 30]))).unwrap();
        assert_eq!(changed(&diff), vec![(10, 10), (20, 20)], "{diff:?}");
        // The negative case: a statement never pairs with a terminator of the region.
        let new = blocks(&[
            &["_2 = Add(_1, const u32 = 1)", "switchInt(_2) -> [0: bb1, otherwise: bb2]"],
            &["_0 = const u32 = 1", "return"],
            &["_0 = const u32 = 2", "return"],
        ]);
        let diff = super::diff((&old, &record_at(&[0, 10, 20, 30])), (&new, &record_at(&[0, 10, 20, 30, 40, 50]))).unwrap();
        assert!(!changed(&diff).contains(&(10, 10)), "{diff:?}");
    }

    // rule+ R100.2-1
    // rule- R100.2-1
    #[test]
    fn a_call_of_a_new_callee_is_a_changed_call_only_in_the_same_place() {
        // One call in the region on each side: the call of `g` is the changed call of `f`.
        let old = blocks(&[&["_2 = Add(_1, const u32 = 1)", CALL_F], &["_0 = _2", "return"]]);
        let new = blocks(&[
            &["_2 = Add(_1, const u32 = 1)", &CALL_F.replace("demo::f", "demo::g")],
            &["_0 = _2", "return"],
        ]);
        let diff = super::diff((&old, &record_at(&[0, 10, 20, 22])), (&new, &record_at(&[0, 10, 20, 22]))).unwrap();
        assert_eq!(call_pairs(&diff), vec![("demo::f".to_string(), "demo::g".to_string())], "{diff:?}");
        // The negative case: two calls of two other callees in one region, each with a place of
        // its own (`_2`, `_3` with no partner in the map): a removed call and an added call.
        let old = blocks(&[
            &[
                "_2 = Add(_1, const u32 = 1)",
                "_4 = const fn(u32) -> u32 {demo::f}(_2) -> [return: bb1, unwind continue]",
            ],
            &["_5 = const fn(u32) -> u32 {demo::g}(_2) -> [return: bb2, unwind continue]"],
            &["_0 = _2", "return"],
        ]);
        let new = blocks(&[
            &[
                "_2 = Add(_1, const u32 = 1)",
                "_4 = const fn(u32) -> u32 {demo::h}(_2) -> [return: bb1, unwind continue]",
            ],
            &["_5 = const fn(u32) -> u32 {demo::k}(_2) -> [return: bb2, unwind continue]"],
            &["_0 = _2", "return"],
        ]);
        let diff = super::diff((&old, &record_at(&[0, 10, 20, 30, 32])), (&new, &record_at(&[0, 10, 20, 30, 32]))).unwrap();
        assert!(call_pairs(&diff).is_empty(), "{diff:?}");
    }

    // rule+ R100.3-1
    // rule- R100.3-1
    #[test]
    fn an_element_that_a_check_explains_leaves_the_rest_of_its_region() {
        // The old statement at 10 is code of the new callee (the check explains it): the new
        // statement at 10 does not pair with it.
        let old = blocks(&[&[
            "_2 = Add(_1, const u32 = 1)",
            "_3 = Mul(_2, const u32 = 3)",
            "_0 = Add(_3, const u32 = 9)",
            "return",
        ]]);
        let new = blocks(&[&[
            "_2 = Add(_1, const u32 = 1)",
            "_3 = Sub(_2, const u32 = 7)",
            "_0 = Add(_3, const u32 = 9)",
            "return",
        ]]);
        let (old_record, new_record) = (record_at(&[0, 10, 20, 30]), record_at(&[0, 10, 20, 30]));
        let explained = BTreeSet::from([Place {
            file: "src/lib.rs".into(),
            start: 10,
            end: 15,
        }]);
        let diff = super::diff_explained((&old, &old_record), (&new, &new_record), [&explained, &BTreeSet::new()]).unwrap();
        assert!(!changed(&diff).iter().any(|(a, _)| *a == 10), "{diff:?}");
        // The negative case: with no explained element, the two statements pair.
        let diff = super::diff_explained((&old, &old_record), (&new, &new_record), [&BTreeSet::new(), &BTreeSet::new()]).unwrap();
        assert!(changed(&diff).contains(&(10, 10)), "{diff:?}");
    }

    #[test]
    fn a_copy_into_a_temporary_folds_into_its_use() {
        // Fix round 1, D1: a deleted borrow lets the normal form forward a copy on one side.
        let old = text(&["_2 = _1", "_0 = Add(_2, const u32 = 1)", "return"]);
        let new = text(&["_0 = Add(_1, const u32 = 1)", "return"]);
        let found = super::diff((&old, &record(3)), (&new, &record(2))).unwrap();
        assert!(found.old.is_empty() && found.new.is_empty(), "{found:?}");
    }

    #[test]
    fn the_order_of_the_source_aligns_blocks_in_a_new_order() {
        // Fix round 1, D1: a negated condition swaps the targets, and the blocks come in a new
        // order. The order of the source pairs them; only the switch differs.
        let old = blocks(&[
            &["switchInt(_1) -> [0: bb1, otherwise: bb2]"],
            &["_0 = const u32 = 1", "return"],
            &["_0 = Add(_1, const u32 = 2)", "return"],
        ]);
        let new = blocks(&[
            &["_2 = Not(_1)", "switchInt(_2) -> [0: bb1, otherwise: bb2]"],
            &["_0 = Add(_1, const u32 = 2)", "return"],
            &["_0 = const u32 = 1", "return"],
        ]);
        let found = super::diff((&old, &record_at(&[0, 10, 12, 30, 32])), (&new, &record_at(&[0, 0, 30, 32, 10, 12]))).unwrap();
        let starts = |list: &[Element]| -> Vec<usize> {
            list.iter()
                .filter_map(|element| element.tokens.as_ref().map(|place| place.start))
                .collect()
        };
        assert_eq!((starts(&found.old), starts(&found.new)), (vec![0], vec![0]), "{found:?}");
        // The same switch with the old targets now goes to the other value: it differs.
        let swapped = blocks(&[
            &["switchInt(_1) -> [0: bb1, otherwise: bb2]"],
            &["_0 = Add(_1, const u32 = 2)", "return"],
            &["_0 = const u32 = 1", "return"],
        ]);
        let found = super::diff((&old, &record_at(&[0, 10, 12, 30, 32])), (&swapped, &record_at(&[0, 30, 32, 10, 12]))).unwrap();
        assert_eq!((starts(&found.old), starts(&found.new)), (vec![0], vec![0]), "{found:?}");
    }

    #[test]
    fn the_map_of_the_locals_follows_the_votes() {
        // Fix round 1, D1: a deleted statement uses a local of the same type before the kept
        // statements. The kept statements pair by their place at the end of the body, and the
        // map of the locals follows the most pairs.
        let old = text(&["_2 = Add(_1, const u32 = 1)", "_3 = Add(_1, const u32 = 1)", "_0 = Mul(_3, _3)", "return"]);
        let new = text(&["_2 = Add(_1, const u32 = 1)", "_0 = Mul(_2, _2)", "return"]);
        let found = super::diff((&old, &record_at(&[0, 10, 20, 30])), (&new, &record_at(&[0, 10, 20]))).unwrap();
        let starts = |list: &[Element]| -> Vec<usize> {
            list.iter()
                .filter_map(|element| element.tokens.as_ref().map(|place| place.start))
                .collect()
        };
        assert_eq!((starts(&found.old), found.new.len()), (vec![0], 0), "{found:?}");
    }

    #[test]
    fn the_key_keeps_the_order_of_the_operands_that_the_printer_gives() {
        // Design 47, G1: the printer sorts the operands of a symmetric operation with no read of
        // the text of a local number. The element compare keeps that order. A removed local
        // gives new numbers, and the map of the locals stays one-to-one.
        let old = text(&["_2 = Add(_1, _3)", "_0 = _2", "return"]);
        let new = text(&["_3 = Add(_1, _2)", "_0 = _3", "return"]);
        let found = super::diff((&old, &record(3)), (&new, &record(3))).unwrap();
        assert!(found.old.is_empty() && found.new.is_empty(), "{found:?}");
        // Negative: a swap of the operands that the printer keeps is a change (`Sub`, or an
        // addition of a type with no exact symmetric operation).
        let old = text(&["_3 = Sub(_1, _2)", "_0 = _3", "return"]);
        let new = text(&["_3 = Sub(_2, _1)", "_0 = _3", "return"]);
        let found = super::diff((&old, &record(3)), (&new, &record(3))).unwrap();
        assert!(!found.old.is_empty() && !found.new.is_empty(), "{found:?}");
    }

    #[test]
    fn the_order_and_the_owner_place_of_an_element_with_no_range_agree() {
        // FIX 2 of design 45: the order key took the next element with a range in any block,
        // and the last element with no range took an empty key and sorted first. Now the order
        // key takes the place of the owner rule: the next element of its own block, else the
        // next element (an `opaque` call ends its block), else the element before it.
        let at = |start: usize| {
            (
                Some(Place {
                    file: "a.rs".into(),
                    start,
                    end: start + 2,
                }),
                None,
            )
        };
        let ranges = vec![(None, None), at(30), at(10), (None, None), (None, None)];
        let blocks = [0, 1, 1, 1, 2];
        assert_eq!(
            (near(&blocks, &ranges, 0), near(&blocks, &ranges, 3), near(&blocks, &ranges, 4)),
            (1, 2, 2)
        );
        assert_eq!(source_order(&blocks, &ranges, &[None; 5]), vec![2, 3, 4, 0, 1]);
        let within = vec![(None, None), at(30), at(10)];
        assert_eq!(near(&[0, 1, 0], &within, 0), 2);
    }

    #[test]
    fn an_element_writes_the_local_of_its_place() {
        assert_eq!(written("(_3.0: u32) = Add(_1, _2)"), Some(3));
        assert_eq!(written("drop(_3) -> [return: bb1, unwind continue]"), None);
    }

    #[test]
    fn the_record_gives_the_kind_and_the_declaration_ranges_of_each_local() {
        // Design 45, part 1: `[kind, file, start, end]`, then the type annotation.
        let record = RecordElements {
            f: vec!["src/lib.rs".into()],
            l: vec![vec![0], vec![2, 0, 4, 5, 0, 7, 10], vec![3, 0, 12, 20], vec![3, 9, 1, 2]],
            ..Default::default()
        };
        let found = record.declarations();
        assert_eq!(found[0], (0, Vec::new()));
        assert_eq!(
            found[1].1.iter().map(|place| (place.start, place.end)).collect::<Vec<_>>(),
            vec![(4, 5), (7, 10)]
        );
        assert_eq!((found[2].0, found[2].1.len()), (3, 1));
        // A file index that is not valid gives no range.
        assert_eq!(found[3].1, [] as [crate::elements::Place; 0]);
    }

    #[test]
    fn the_key_has_no_numbers_of_locals_and_blocks() {
        let (key, numbers) = key("_12 = foo::bar_2(move _3) -> [return: bb4, unwind continue]");
        assert_eq!(key, "_ = foo::bar_2(move _) -> [return: bb, unwind continue]");
        assert_eq!(numbers.len(), 3);
    }
}
