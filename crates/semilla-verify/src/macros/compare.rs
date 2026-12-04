//! [R118-3] The differences of a pair of calls: the tree diff of pass A on the plain texts of
//! the two expansions.
//!
//! The text of each region is the marked text of the driver with no mark ([`Marked`]). Each
//! call pair with a different digest is a module `cN` of a virtual crate on each side, with each
//! region in the form that the parser of a source file takes. The diff of pass A
//! ([`semilla_syntax::diff_maps`]) compares the two crates. Each edit is a difference: the node
//! of the edit on each side, and the marks whose node is inside it. A node of the diff with no
//! mark (a statement, a type, a path) takes the marks inside it; a node with no mark inside
//! takes the innermost mark that holds it.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::sync::atomic::{AtomicUsize, Ordering};

use semilla_syntax::marked::Marked;
use semilla_syntax::{Edit, Workspace};

use super::class::{At, Changed, Difference, NodeSet};
use super::{Call, CallPairs, CallResult, FileIndex, Lines, Side};

/// One region in a virtual file: the call pair, the region, its plain text, and its offset.
pub(super) struct Placed {
    pub(super) pair: usize,
    pub(super) region: usize,
    pub(super) marked: Marked,
    pub(super) offset: usize,
    /// The mark of the first node of the region, and the row of each node from it.
    pub(super) first: usize,
    pub(super) rows: Vec<semilla_core::macros::Row>,
}

/// The virtual file of one side: its text and its regions.
#[derive(Default)]
pub(super) struct Virtual {
    pub(super) text: String,
    pub(super) placed: Vec<Placed>,
    /// The byte range of the module of each call pair.
    modules: BTreeMap<usize, (usize, usize)>,
}

impl Virtual {
    /// The form of a region of the kind `kind` that a source file takes: the text before and
    /// after the plain text.
    fn wrap(kind: &str) -> (&'static str, &'static str) {
        match kind {
            "i" => ("", "\n"),
            "s" => ("impl Region {\n", "\n}\n"),
            "p" => ("fn region() {\nmatch () {\n", " => (),\n}\n}\n"),
            _ => ("fn region() {\n", "\n}\n"),
        }
    }

    /// [R119-4] The marked text of a region. The text of the code file has no mark of the first
    /// node of the region (the text is the part between its two marks), so the first node gets
    /// the range of the whole text with no layout: a region of one node (a literal of `line!()`)
    /// has a node too.
    fn marked(text: &str, first: usize) -> Marked {
        let mut marked = Marked::new(text);
        let start = marked.plain.len() - marked.plain.trim_start().len();
        let end = marked.plain.trim_end().len().max(start);
        marked.ranges.entry(first).or_insert((start, end));
        marked
    }

    /// Adds the module of the call pair `pair` with the regions of `call`.
    fn add(&mut self, pair: usize, call: &Call, side: &Side<'_>, codes: &BTreeMap<usize, semilla_core::macros::Code>) {
        let start = self.text.len();
        let _ = writeln!(self.text, "mod c{pair} {{");
        call.regions.iter().for_each(|index| {
            let region = &side.record.index.r[*index];
            let code = codes.get(&region.m);
            let marked = code.map_or_default(|code| Self::marked(&code.t, region.m));
            let (before, after) = Self::wrap(&region.k);
            self.text.push_str(before);
            let offset = self.text.len();
            self.text.push_str(&marked.plain);
            self.text.push_str(after);
            self.placed.push(Placed {
                pair,
                region: *index,
                marked,
                offset,
                first: region.m,
                rows: code.map_or_default(|code| code.n.clone()),
            });
        });
        self.text.push_str("}\n");
        self.modules.insert(pair, (start, self.text.len()));
    }

    /// The marks of each region in a byte range of the file.
    fn nodes(&self, range: (usize, usize)) -> NodeSet {
        self.placed
            .iter()
            .filter(|placed| placed.offset <= range.1 && range.0 <= placed.offset + placed.marked.plain.len())
            .map(|placed| {
                let start = range.0.saturating_sub(placed.offset);
                let end = range.1.saturating_sub(placed.offset).min(placed.marked.plain.len());
                (placed.region, placed.marked.marks_in(start, end))
            })
            .filter(|(_, marks)| !marks.is_empty())
            .collect()
    }

    /// The call pair of a byte range.
    fn pair_at(&self, at: usize) -> Option<usize> {
        self.modules
            .iter()
            .find(|(_, (start, end))| *start <= at && at < *end)
            .map(|(pair, _)| *pair)
    }
}

/// [R119-5] The two virtual crates of the expanded code of the call pairs of two units, and the
/// source place of each name of a side that is a copy of a source name: the byte range of the
/// name in the virtual file → the file and the byte range in the source. The name record of the
/// compiler has the meaning of a name at its source place.
#[derive(Debug, Clone)]
pub(crate) struct Crates {
    pub(crate) trees: [Workspace; 2],
    pub(crate) names: [Names; 2],
}

/// [R119-5] [R119-9] The names of a virtual file of one side: the source place of each name
/// that is a copy of a source name, and the target that the resolver gives for each name of
/// the expanded code (also a name that the macro makes), by its byte range in the virtual file.
#[derive(Debug, Default, Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct Names {
    #[serde(with = "semilla_core::stored::pairs")]
    pub(crate) copies: Copies,
    #[serde(with = "semilla_core::stored::pairs")]
    pub(crate) made: BTreeMap<(usize, usize), Made>,
}

/// [R127-7] The virtual crates of the call pairs of two units in the form of a stored outcome:
/// the text and the names of the virtual file of each side. The parse of a text gives the same
/// tree each time, so the trees come from the texts when a reader needs them (the fit of a pair
/// of code), at most one time in a process.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct Virtuals {
    pub(super) texts: [String; 2],
    pub(super) names: [Names; 2],
    #[serde(skip)]
    pub(super) parsed: std::sync::OnceLock<Option<Crates>>,
}

impl Virtuals {
    /// The two virtual crates: the parsed trees and the names.
    pub(crate) fn crates(&self) -> Option<&Crates> {
        self.parsed
            .get_or_init(|| {
                let [old, new] = Self::parse(&self.texts)?;
                Some(Crates {
                    trees: [old, new],
                    names: self.names.clone(),
                })
            })
            .as_ref()
    }

    /// The trees of the two virtual files: each text is the library root of a crate.
    pub(super) fn parse(texts: &[String; 2]) -> Option<[Workspace; 2]> {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let root = std::env::temp_dir().join(format!("semilla-macros-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        let _scratch = crate::expand::Scratch(root.clone());
        let load = |side: &str, text: &str| -> Option<Workspace> {
            let dir = root.join(side);
            std::fs::create_dir_all(dir.join("src")).ok()?;
            std::fs::write(dir.join("src/lib.rs"), text).ok()?;
            let metadata = semilla_syntax::metadata::CargoMetadata::one_library(&dir, "expanded", "2021", &dir.join("src/lib.rs"));
            Workspace::load_with_metadata(&dir, &metadata).ok()
        };
        Some([load("old", &texts[0])?, load("new", &texts[1])?])
    }
}

/// [R119-9] The target of a name of the expanded code that the resolver gives: a definition (its
/// def path, and its file, the line of its start, and its name in the tree), or a local.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) enum Made {
    Local,
    Def(String, Option<(String, usize, String)>),
}

impl Virtual {
    /// [R119-5] [R119-9] The names of the file: the copies of source names, and the target of
    /// each name that the record of the driver gives.
    fn names(&self, side: &Side<'_>) -> Names {
        Names {
            copies: self.copies(side),
            made: self.made(side),
        }
    }

    /// [R119-9] The target that the resolver gives for each name of the file: an index of the
    /// definitions of the record (`n`), or a local. A name of the type check has no target here.
    fn made(&self, side: &Side<'_>) -> BTreeMap<(usize, usize), Made> {
        let record = &side.record;
        let place = |found: &semilla_core::macros::Named| {
            let (file_index, start, end) = found.s?;
            let file = record.file((file_index, start, end))?;
            let text = side.tree.rust_files.get(file)?;
            Some((file.to_string(), Lines::pos(text, start).0, found.n.clone()))
        };
        self.placed
            .iter()
            .flat_map(|placed| {
                placed.marked.ranges.iter().filter_map(move |(mark, (start, end))| {
                    let row = placed.rows.get(mark.checked_sub(placed.first)?)?;
                    let made = match row.target()? {
                        -1 => Made::Local,
                        target => {
                            let found = record.index.n.get(usize::try_from(target).ok()?)?;
                            Made::Def(found.p.clone(), place(found))
                        }
                    };
                    Some(((placed.offset + start, placed.offset + end), made))
                })
            })
            .collect()
    }

    /// [R119-5] The source place of each node of the file that is a copy of a source range.
    fn copies(&self, side: &Side<'_>) -> Copies {
        self.placed
            .iter()
            .flat_map(|placed| {
                placed.marked.ranges.iter().filter_map(|(mark, (start, end))| {
                    let row = placed.rows.get(mark.checked_sub(placed.first)?)?;
                    let place = row.place().filter(|_| row.relation() == "a")?;
                    let file = side.record.file(place)?;
                    let source = side.tree.rust_files.get(file)?.get(place.1..place.2)?;
                    let text = placed.marked.plain.get(*start..*end)?;
                    semilla_syntax::marked::same_tokens(text, source)
                        .then(|| ((placed.offset + start, placed.offset + end), (file.to_string(), place.1, place.2)))
                })
            })
            .collect()
    }
}

/// The source place of each copy of a source name in a virtual file: the byte range in the
/// virtual file → the file and the byte range in the source.
pub(crate) type Copies = BTreeMap<(usize, usize), (String, usize, usize)>;

/// The differences of the call pairs of two units: the virtual crates, and the nodes and the
/// edit of each difference by call pair.
type Diffs = (Option<Virtuals>, BTreeMap<usize, Vec<([NodeSet; 2], Edit)>>);

/// The compare of the calls of two units.
pub(super) struct Compare<'s, 'a> {
    sides: &'s [Side<'a>; 2],
    changed: &'s Changed,
}

impl<'s, 'a> Compare<'s, 'a> {
    pub(super) fn new(sides: &'s [Side<'a>; 2], changed: &'s Changed) -> Compare<'s, 'a> {
        Compare { sides, changed }
    }

    /// The codes of the regions of the calls of a side.
    fn codes<'c>(&self, side: usize, calls: impl Iterator<Item = &'c Call>) -> BTreeMap<usize, semilla_core::macros::Code> {
        let record = &self.sides[side].record;
        let marks: BTreeSet<usize> = calls.flat_map(|call| call.regions.iter().map(|index| record.index.r[*index].m)).collect();
        record.codes(&marks)
    }

    /// The result of each call pair with a difference, and the virtual crates of the pairs
    /// with a partner. `unit`: the index of these virtual crates in the outcome.
    pub(super) fn run(&self, pairs: &CallPairs, unit: usize) -> (Vec<CallResult>, Option<Virtuals>) {
        let changed: Vec<usize> = (0..pairs.len()).filter(|index| self.differs(pairs[*index])).collect();
        let call = |side: usize, pair: usize| pairs[pair][side].map(|index| &self.sides[side].calls[index]);
        let files: [Virtual; 2] = [0, 1].map(|side| {
            let codes = self.codes(side, changed.iter().filter_map(|pair| call(side, *pair)));
            let mut file = Virtual::default();
            changed
                .iter()
                .filter_map(|pair| Some((*pair, call(side, *pair)?)))
                .for_each(|(pair, found)| file.add(pair, found, &self.sides[side], &codes));
            file
        });
        let both: Vec<usize> = changed.iter().copied().filter(|pair| pairs[*pair].iter().all(Option::is_some)).collect();
        let (crates, mut by_pair) = if both.is_empty() { (None, BTreeMap::new()) } else { self.diff(&files) };
        let results = changed
            .iter()
            .map(|pair| {
                let nodes = match pairs[*pair] {
                    [Some(_), Some(_)] => by_pair
                        .remove(pair)
                        .unwrap_or_default()
                        .into_iter()
                        .map(|(nodes, edit)| (nodes, Some(At { unit, edit })))
                        .collect(),
                    _ => vec![([0, 1].map(|side| Self::whole(&files[side], *pair)), None)],
                };
                self.result(pairs[*pair], &files, nodes)
            })
            .collect();
        (results, crates)
    }

    /// True if the two calls of a pair differ: a call with no partner, or other digests.
    fn differs(&self, pair: [Option<usize>; 2]) -> bool {
        match pair {
            [Some(old), Some(new)] => self.sides[0].digests(&self.sides[0].calls[old]) != self.sides[1].digests(&self.sides[1].calls[new]),
            _ => true,
        }
    }

    /// Each node of the regions of a call pair on one side.
    fn whole(file: &Virtual, pair: usize) -> NodeSet {
        file.placed
            .iter()
            .filter(|placed| placed.pair == pair)
            .map(|placed| (placed.region, placed.marked.ranges.keys().copied().collect()))
            .collect()
    }

    /// The differences of each call pair: the edits of the diff of pass A on the two virtual
    /// files, each with its nodes on each side.
    fn diff(&self, files: &[Virtual; 2]) -> Diffs {
        let texts = [files[0].text.clone(), files[1].text.clone()];
        let Some([old, new]) = Virtuals::parse(&texts) else {
            return (None, BTreeMap::new());
        };
        let trees = [&old, &new];
        let index = trees.map(FileIndex::of_tree);
        let edits = semilla_syntax::diff_other_maps(&old, &new, &semilla_syntax::Renames::default()).0;
        let mut out: BTreeMap<usize, Vec<([NodeSet; 2], Edit)>> = BTreeMap::new();
        edits
            .iter()
            .filter(|edit| edit.view != semilla_core::View::File)
            .filter_map(|edit| {
                let ranges = [0, 1].map(|side| FileIndex::edit(&index[side], trees[side], edit, side).map(|(_, range)| range));
                let pair = ranges
                    .iter()
                    .enumerate()
                    .find_map(|(side, range)| files[side].pair_at(range.as_ref()?.0))?;
                let nodes = [0, 1].map(|side| ranges[side].map_or_default(|range| files[side].nodes(range)));
                Some((pair, (nodes, edit.clone())))
            })
            .for_each(|(pair, found)| out.entry(pair).or_default().push(found));
        let names = [0, 1].map(|side| files[side].names(&self.sides[side]));
        let crates = Crates {
            trees: [old, new],
            names: names.clone(),
        };
        let parsed = std::sync::OnceLock::from(Some(crates));
        (Some(Virtuals { texts, names, parsed }), out)
    }

    /// The result of one call pair: its name, its places, and its differences with their data.
    fn result(&self, pair: [Option<usize>; 2], files: &[Virtual; 2], nodes: Vec<([NodeSet; 2], Option<At>)>) -> CallResult {
        let calls = [0, 1].map(|side| pair[side].map(|index| &self.sides[side].calls[index]));
        let (name, kind) = (0..2)
            .find_map(|side| {
                let expansion = self.sides[side].record.expansion(calls[side]?.top)?;
                Some((expansion.n.clone(), expansion.k.clone()))
            })
            .unwrap_or_default();
        let places = [0, 1].map(|side| calls[side].and_then(|call| self.sides[side].place_text(call)));
        let differences = nodes
            .into_iter()
            .filter(|(sets, _)| sets.iter().any(|set| !set.is_empty()))
            .map(|(sets, at)| Difference {
                at,
                ..Difference::new(&super::class::Context {
                    sides: self.sides,
                    files,
                    changed: self.changed,
                    nodes: sets,
                })
            })
            .collect();
        let ranges = [0, 1].map(|side| calls[side].and_then(|call| call.place.clone()));
        CallResult {
            name,
            kind,
            places,
            differences,
            ranges,
        }
    }
}
