//! [R118-4] The three data of a difference of expanded code, joined with the step, and its
//! class.
//!
//! - The origins: each node with a span of the source (the relation `a`) is a copy only if its
//!   tokens are equal to the source tokens at its place (the lexer of the parser library). A copy
//!   is changed if its place overlaps a changed node of pass A on its side.
//! - The chain: the definitions of each expansion between the source and the nodes.
//! - The equality of each definition in the two versions: the digest of a `macro_rules!` macro;
//!   the crate hash of a built-in macro (the tool chain); for a proc macro of a crate of the
//!   workspace, no changed file of its package, of each member that it depends on, and of the
//!   lock file; for a proc macro of a crate outside the workspace, the crate hash.
//!
//! The class: `from an edit` (a node is a copy of a changed source range), else `open: a
//! changed definition`, else `follows` (the input of an expansion of the chain has a changed
//! source range), else `no cause found`.

use std::collections::{BTreeMap, BTreeSet};

use semilla_core::macros::{Definition, MacroRecord};
use semilla_core::treejudge::PairPlaces;
use semilla_syntax::{Edit, Workspace};

use super::compare::Virtual;
use super::{Lines, Side};

/// The nodes of a difference on one side: each region (its index in the index of the record)
/// with the marks of its nodes.
pub(super) type NodeSet = Vec<(usize, Vec<usize>)>;

/// The class of a difference.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
pub enum Class {
    /// A node is a copy of a changed source range: the difference belongs to that edit.
    FromEdit,
    /// A definition of the chain is not equal in the two versions.
    ChangedDefinition,
    /// Each definition is equal, and the input of an expansion has a changed source range.
    Follows,
    /// No changed input and no changed definition.
    NoCause,
}

impl Class {
    /// The name of the class for a reader.
    #[must_use]
    pub fn text(self) -> &'static str {
        match self {
            Class::FromEdit => "from an edit",
            Class::ChangedDefinition => "open: a changed definition",
            Class::Follows => "follows",
            Class::NoCause => "no cause found",
        }
    }
}

/// One node with a span of the source: its place, if it is a copy, and if its place changes.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Origin {
    /// 0 for the old version, 1 for the new version.
    pub side: usize,
    /// `FILE:LINE`.
    pub place: String,
    pub copy: bool,
    pub changed: bool,
}

/// One difference of expanded code with its data.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Difference {
    /// The expanded code of the difference in each version (empty: no node).
    pub texts: [String; 2],
    pub origins: Vec<Origin>,
    /// The definitions of the chain, from the outside to the inside.
    pub chain: Vec<String>,
    /// Each definition that is not equal in the two versions, with where it changes.
    pub definitions: Vec<String>,
    /// Each changed source range of the input of an expansion of the chain.
    pub inputs: Vec<String>,
    /// [R119-30] The changed source ranges of the input of the macro that makes each node of
    /// the difference that is no copy: an outer expansion of the chain is no input of such a
    /// node.
    pub(crate) made_at: Vec<Source>,
    pub class: Class,
    /// [R119-5] The source range of each node that comes from the source: a copy of a source
    /// range (the relation `a`), or a node of a macro definition (the relation `d`).
    pub(crate) sources: Vec<Source>,
    /// [R119-13] The files that a node of the difference reads (a span of the relation `x`: a
    /// file that the expansion reads, such as the file of `include_str!`).
    pub(crate) reads: BTreeSet<String>,
    /// [R119-17] Each node of the difference is a copy of a changed source range (the relation
    /// `a`, with equal tokens): the difference is the source edit, seen through the macro.
    pub(crate) copies: bool,
    /// [R119-22] A node of the difference is no copy of a source range: the macro makes it (a
    /// node of its definition, a node at the call site, a node with no span of the source).
    pub(crate) made: bool,
    /// [R119-5] The edit of the diff of the expanded code, for the fit of a fact. `None`: a call
    /// with no partner.
    pub(crate) at: Option<At>,
    /// The index of the call of the difference in the outcome of the step.
    pub(crate) call: usize,
}

/// [R119-5] The source range of a node of expanded code: the side, the file, and the range.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Source {
    pub(crate) side: usize,
    pub(crate) file: String,
    pub(crate) range: (usize, usize),
    /// [R119-24] The definition that the resolver gives for a copied name (its def path), from
    /// the record of the driver (R119-9).
    pub(crate) target: Option<String>,
}

/// [R119-5] A difference of expanded code as an edit of the diff of the two virtual crates:
/// [R127-7] the index of the virtual crates of its pair of units in the outcome
/// ([`super::Outcome::virtuals`]), and the edit.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub(crate) struct At {
    pub(crate) unit: usize,
    pub(crate) edit: Edit,
}

/// The changed byte ranges of each file of one side, each with the statements of its pair.
pub(super) type Ranges = BTreeMap<String, Vec<((usize, usize), Vec<usize>)>>;

/// [R147-2] The source ranges that a statement of the tree intent file changes, and the changed
/// files, of a step.
pub(super) struct Changed {
    /// The changed byte ranges of each file of each side, each with its statements.
    pub(super) ranges: [Ranges; 2],
    files: BTreeSet<String>,
    pub(super) crates: [BTreeMap<String, semilla_syntax::CrateInfo>; 2],
}

impl Changed {
    /// [R147-2] The changed ranges of each side are the places of the pairs of the tree intent
    /// file that a statement of code writes, removes, or carries (the pairs that only hold a
    /// changed pair, the kept pairs, and the pairs of a comment statement do not count).
    pub(super) fn new(trees: [&Workspace; 2], pairs: &[PairPlaces]) -> Changed {
        let mut ranges: [Ranges; 2] = Default::default();
        pairs
            .iter()
            .filter(|pair| pair.code)
            .flat_map(|pair| {
                pair.places
                    .iter()
                    .zip(&pair.bytes)
                    .map(move |(place, bytes)| (place, bytes, &pair.statements))
            })
            .for_each(|(place, bytes, statements)| {
                ranges[usize::from(!place.old)]
                    .entry(place.file.clone())
                    .or_default()
                    .push((*bytes, statements.clone()));
            });
        let files = trees[0]
            .files
            .iter()
            .filter(|(path, entry)| trees[1].files.get(*path).is_none_or(|other| other.hash != entry.hash))
            .map(|(path, _)| path.clone())
            .chain(trees[1].files.keys().filter(|path| !trees[0].files.contains_key(*path)).cloned())
            .collect();
        let crates = [0, 1].map(|side| trees[side].crates.iter().map(|info| (info.name.clone(), info.clone())).collect());
        Changed { ranges, files, crates }
    }

    /// True if a source range of a side overlaps a changed range.
    fn overlaps(&self, side: usize, file: &str, (start, end): (usize, usize)) -> bool {
        self.ranges[side]
            .get(file)
            .is_some_and(|ranges| ranges.iter().any(|((from, to), _)| *from < end.max(start + 1) && start < *to))
    }

    /// The cause of a change of a member crate: a changed file of its package or of a member
    /// that it depends on, or a changed lock file. `None`: the crate is equal.
    fn member_change(&self, name: &str, seen: &mut BTreeSet<String>) -> Option<String> {
        if !seen.insert(name.to_string()) {
            return None;
        }
        let Some(info) = self.crates[1].get(name).or_else(|| self.crates[0].get(name)) else {
            return Some(format!("the crate `{name}` is a member in one version only"));
        };
        let prefix = if info.dir.is_empty() { String::new() } else { format!("{}/", info.dir) };
        self.files
            .iter()
            .find(|path| path.starts_with(&prefix) || path.as_str() == "Cargo.lock")
            .map(|path| format!("the step changes `{path}`"))
            .or_else(|| info.deps.iter().find_map(|dep| self.member_change(dep, seen)))
    }

    /// The cause of a change of a definition between the two versions, or `None` if it is
    /// equal.
    fn definition_change(&self, sides: &[Side<'_>; 2], old: Option<&Definition>, new: Option<&Definition>, place: Option<String>) -> Option<String> {
        let (old, new) = match (old, new) {
            (Some(old), Some(new)) => (old, new),
            (Some(known), None) => return self.one_record(sides, known, 0),
            (None, Some(known)) => return self.one_record(sides, known, 1),
            (None, None) => return None,
        };
        let is_member = self.crates.iter().any(|crates| crates.contains_key(&new.c));
        if new.k == "proc" && is_member {
            return self
                .member_change(&new.c, &mut BTreeSet::new())
                .map(|cause| format!("proc macro crate `{}`: {cause}", new.c));
        }
        (old.i != new.i).then(|| match (new.k.as_str(), place) {
            ("rules", Some(place)) => format!("the `macro_rules!` definition at {place} changes"),
            ("builtin", _) => "the built-in macro changes with the tool chain".to_string(),
            _ => format!("the crate `{}` of the macro changes (its version or the lock file)", new.c),
        })
    }

    /// [R119-12] The cause of a change of a definition that the record of one version has (the
    /// other version calls it nowhere), or `None` if it is equal. A version that has no call
    /// still has the definition: a proc macro of a member crate is equal when its crate is
    /// equal; a `macro_rules!` macro of the crate of the unit (its identity is its text) is
    /// equal when pass A changes no range of its definition; a macro of another crate is equal
    /// when its crate has one hash in the two versions (the crates that each unit loads).
    fn one_record(&self, sides: &[Side<'_>; 2], known: &Definition, side: usize) -> Option<String> {
        let version = if side == 0 { "new" } else { "old" };
        if known.k == "proc" && self.crates.iter().any(|crates| crates.contains_key(&known.c)) {
            return self
                .member_change(&known.c, &mut BTreeSet::new())
                .map(|cause| format!("proc macro crate `{}`: {cause}", known.c));
        }
        if known.i.starts_with("text ") {
            let (file, start, end) = known.s.and_then(|place| Some((sides[side].record.file(place)?, place.1, place.2)))?;
            return self
                .overlaps(side, file, (start, end))
                .then(|| format!("the `macro_rules!` definition in `{file}` changes (the {version} version calls it nowhere)"));
        }
        let hashes = |at: usize| -> BTreeSet<&str> {
            sides[at]
                .record
                .index
                .c
                .iter()
                .filter(|(name, _)| *name == known.c)
                .map(|(_, hash)| hash.as_str())
                .collect()
        };
        let (old, new) = (hashes(0), hashes(1));
        if old.is_empty() || new.is_empty() {
            let missing = if old.is_empty() { "old" } else { "new" };
            return Some(format!(
                "the record of the {missing} version has no hash of the crate `{}` (the {version} version calls the macro nowhere)",
                known.c
            ));
        }
        (old != new).then(|| format!("the crate `{}` of the macro changes (its hash)", known.c))
    }
}

impl Changed {
    /// Each definition of two records that is not equal in the two versions: its path, its
    /// place, and its cause.
    pub(super) fn definitions(&self, sides: &[Side<'_>; 2]) -> Vec<String> {
        let paths: BTreeSet<&str> = sides
            .iter()
            .flat_map(|side| side.record.index.d.iter().map(|found| found.p.as_str()))
            .collect();
        paths
            .into_iter()
            .filter_map(|path| {
                let find = |side: usize| sides[side].record.index.d.iter().find(|found| found.p == path);
                let place = (0..2).rev().find_map(|side| Difference::definition_place(&sides[side], find(side)?));
                let cause = self.definition_change(sides, find(0), find(1), place.clone())?;
                Some(format!("`{path}` ({}): {cause}", place.unwrap_or_else(|| "outside the tree".to_string())))
            })
            .collect()
    }
}

/// The input of [`Difference::new`].
pub(super) struct Context<'c, 'a> {
    pub(super) sides: &'c [Side<'a>; 2],
    pub(super) files: &'c [Virtual; 2],
    pub(super) changed: &'c Changed,
    pub(super) nodes: [NodeSet; 2],
}

impl Context<'_, '_> {
    /// The plain text of the outermost nodes of a side, one line for each region.
    fn text(&self, side: usize) -> String {
        self.nodes[side]
            .iter()
            .filter_map(|(region, marks)| {
                let placed = self.files[side].placed.iter().find(|placed| placed.region == *region)?;
                let ranges: Vec<(usize, usize)> = marks.iter().filter_map(|mark| placed.marked.ranges.get(mark).copied()).collect();
                let outer: Vec<&str> = ranges
                    .iter()
                    .filter(|(from, to)| !ranges.iter().any(|(start, end)| start <= from && to <= end && (start, end) != (from, to)))
                    .filter_map(|(from, to)| placed.marked.plain.get(*from..*to))
                    .collect();
                Some(outer.join(" … "))
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// The rows of the nodes of a side, with the plain text of each node.
    fn rows(&self, side: usize) -> Vec<(semilla_core::macros::Row, String)> {
        self.nodes[side]
            .iter()
            .filter_map(|(region, marks)| Some((self.files[side].placed.iter().find(|placed| placed.region == *region)?, marks)))
            .flat_map(|(placed, marks)| {
                marks.iter().filter_map(|mark| {
                    let row = placed.rows.get(mark.checked_sub(placed.first)?)?.clone();
                    Some((row, placed.marked.node_text(*mark)?.to_string()))
                })
            })
            .collect()
    }

    /// The origin of each node with a span of the source on a side.
    fn origins(&self, side: usize) -> Vec<Origin> {
        let found = &self.sides[side];
        self.rows(side)
            .into_iter()
            .filter(|(row, _)| row.relation() == "a")
            .filter_map(|(row, text)| {
                let (file_index, start, end) = row.place()?;
                let file = found.record.file((file_index, start, end))?;
                let source = found.tree.rust_files.get(file)?;
                let copy = semilla_syntax::marked::same_tokens(&text, source.get(start..end)?);
                Some(Origin {
                    side,
                    place: format!("{file}:{}", Lines::pos(source, start).0),
                    copy,
                    changed: copy && self.changed.overlaps(side, file, (start, end)),
                })
            })
            .collect()
    }

    /// [R119-5] The source range of each node of a side that comes from the source: a copy of a
    /// source range, or a node of a macro definition.
    fn sources(&self, side: usize) -> Vec<Source> {
        let found = &self.sides[side];
        self.rows(side)
            .into_iter()
            .filter_map(|(row, text)| {
                let (file_index, start, end) = row.place()?;
                let file = found.record.file((file_index, start, end))?;
                let source = found.tree.rust_files.get(file)?;
                let kept = match row.relation() {
                    "a" => semilla_syntax::marked::same_tokens(&text, source.get(start..end)?),
                    relation => relation == "d",
                };
                let target = row
                    .target()
                    .and_then(|target| usize::try_from(target).ok())
                    .and_then(|target| found.record.index.n.get(target))
                    .map(|named| named.p.clone());
                kept.then(|| Source {
                    side,
                    file: file.to_string(),
                    range: (start, end),
                    target,
                })
            })
            .collect()
    }

    /// [R119-17] True when each node of the two sides is a copy of a changed source range, and
    /// the difference has a node.
    fn copies(&self) -> bool {
        let rows: Vec<(usize, semilla_core::macros::Row, String)> = [0, 1]
            .into_iter()
            .flat_map(|side| self.rows(side).into_iter().map(move |(row, text)| (side, row, text)))
            .collect();
        !rows.is_empty() && rows.iter().all(|(side, row, text)| self.changed_copy(*side, row, text))
    }

    /// [R119-17] True for a node that is a copy of a changed source range: the relation `a`,
    /// the tokens of the source at its place, and a place that overlaps a changed range.
    fn changed_copy(&self, side: usize, row: &semilla_core::macros::Row, text: &str) -> bool {
        let found = &self.sides[side];
        let Some((file_index, start, end)) = row.place().filter(|_| row.relation() == "a") else {
            return false;
        };
        let Some(file) = found.record.file((file_index, start, end)) else {
            return false;
        };
        found
            .tree
            .rust_files
            .get(file)
            .and_then(|source| source.get(start..end))
            .is_some_and(|source| semilla_syntax::marked::same_tokens(text, source) && self.changed.overlaps(side, file, (start, end)))
    }

    /// [R119-22] True when the difference has a node that is no copy of a source range (the
    /// relation `a` with equal tokens): the macro makes it.
    fn made(&self, origins: &[Origin]) -> bool {
        let nodes: usize = self.nodes.iter().flatten().map(|(_, marks)| marks.len()).sum();
        nodes > origins.iter().filter(|origin| origin.copy).count()
    }

    /// [R119-13] The file of each node of a side whose span has the relation `x` (a span outside
    /// the source and the definition: a file that the expansion reads).
    fn reads(&self, side: usize) -> Vec<String> {
        let record = &self.sides[side].record;
        self.rows(side)
            .into_iter()
            .filter(|(row, _)| row.relation() == "x")
            .filter_map(|(row, _)| record.file(row.place()?).map(str::to_string))
            .collect()
    }

    /// [R119-30] The changed source ranges of the input of the macro that makes each node of a
    /// side that is no copy (the relation `a` with equal tokens): the innermost expansion of the
    /// chain of the node (the expansion of its context, else of its region) whose call site is
    /// in a file of the tree. A pass of the compiler has no input (R119-23), and a call site in
    /// the definition of an outer macro is no source text.
    fn made_inputs(&self, side: usize) -> Vec<Source> {
        let found = &self.sides[side];
        let made: BTreeSet<usize> = self.nodes[side]
            .iter()
            .filter_map(|(region, marks)| Some((region, marks, self.files[side].placed.iter().find(|placed| placed.region == *region)?)))
            .flat_map(|(region, marks, placed)| {
                let own = found.record.index.r[*region].x;
                marks.iter().filter_map(move |mark| {
                    let row = mark.checked_sub(placed.first).and_then(|at| placed.rows.get(at));
                    let copy = row.is_some_and(|row| {
                        placed
                            .marked
                            .node_text(*mark)
                            .is_some_and(|text| row.relation() == "a" && self.copy_of(side, row, text))
                    });
                    (!copy).then(|| row.and_then(semilla_core::macros::Row::context).unwrap_or(own))
                })
            })
            .collect();
        made.into_iter()
            .filter_map(|expansion| {
                found.record.chain(expansion).into_iter().rev().find(|at| {
                    found.record.expansion(*at).is_some_and(|inner| {
                        inner.k != "pass"
                            && inner
                                .c
                                .and_then(|place| found.record.file(place))
                                .is_some_and(|file| found.tree.rust_files.contains_key(file))
                    })
                })
            })
            .collect::<BTreeSet<usize>>()
            .into_iter()
            .flat_map(|expansion| Difference::input_ranges(self, side, expansion))
            .collect()
    }

    /// True for a node of the relation `a` whose tokens are the tokens of the source at its place.
    fn copy_of(&self, side: usize, row: &semilla_core::macros::Row, text: &str) -> bool {
        let found = &self.sides[side];
        row.place()
            .and_then(|place| Some((found.record.file(place)?, place)))
            .and_then(|(file, place)| found.tree.rust_files.get(file)?.get(place.1..place.2))
            .is_some_and(|source| semilla_syntax::marked::same_tokens(text, source))
    }

    /// The expansions of the chains of the nodes of a side, from the outside to the inside.
    fn chain(&self, side: usize) -> Vec<usize> {
        let record = &self.sides[side].record;
        let regions = self.nodes[side].iter().map(|(region, _)| record.index.r[*region].x);
        let contexts = self.rows(side).into_iter().filter_map(|(row, _)| row.context());
        let mut seen = BTreeSet::new();
        regions
            .chain(contexts)
            .flat_map(|expansion| record.chain(expansion))
            .filter(|expansion| seen.insert(*expansion))
            .collect()
    }
}

impl Difference {
    pub(super) fn new(context: &Context<'_, '_>) -> Difference {
        let chains = [0, 1].map(|side| context.chain(side));
        let origins: Vec<Origin> = [0, 1].into_iter().flat_map(|side| context.origins(side)).collect();
        let chain = Self::chain_texts(context, &chains);
        let definitions = Self::definitions(context, &chains);
        let input_at = Self::inputs(context, &chains);
        let inputs: Vec<String> = input_at
            .iter()
            .filter_map(|source| {
                let text = context.sides[source.side].tree.rust_files.get(&source.file)?;
                Some(format!("{}:{}", source.file, Lines::pos(text, source.range.0).0))
            })
            .collect::<BTreeSet<String>>()
            .into_iter()
            .collect();
        let made = context.made(&origins);
        let class = if origins.iter().any(|origin| origin.changed) {
            Class::FromEdit
        } else if !definitions.is_empty() {
            Class::ChangedDefinition
        } else if !inputs.is_empty() {
            Class::Follows
        } else {
            Class::NoCause
        };
        Difference {
            texts: [context.text(0), context.text(1)],
            origins,
            chain,
            definitions,
            inputs,
            made_at: [0, 1].into_iter().flat_map(|side| context.made_inputs(side)).collect(),
            class,
            sources: [0, 1].into_iter().flat_map(|side| context.sources(side)).collect(),
            reads: [0, 1].into_iter().flat_map(|side| context.reads(side)).collect(),
            copies: context.copies(),
            made,
            at: None,
            call: 0,
        }
    }

    /// [R119-31] True when the printed texts of the two sides have the same tokens (the lexer of
    /// the parser library) except number literals at the same index: a place that the compiler
    /// writes into the code (a line, a column) prints as a number, so the move of the call can
    /// explain the difference. Equal texts give true. Each other changed token comes from an
    /// edit.
    pub(crate) fn numbers_only(&self) -> bool {
        use semilla_syntax::rs::{self, AstNode, Edition, SyntaxElement, SyntaxKind};
        let tokens = |text: &str| -> Vec<(SyntaxKind, String)> {
            rs::parse_checked(text, Edition::CURRENT)
                .0
                .syntax()
                .descendants_with_tokens()
                .filter_map(SyntaxElement::into_token)
                .filter(|token| !token.kind().is_trivia())
                .map(|token| (token.kind(), token.text().to_string()))
                .collect()
        };
        let [old, new] = [0, 1].map(|side| tokens(&self.texts[side]));
        old.len() == new.len()
            && old
                .iter()
                .zip(&new)
                .all(|(one, other)| one == other || (one.0 == SyntaxKind::INT_NUMBER && other.0 == SyntaxKind::INT_NUMBER))
    }

    /// The side that has a chain (the new version first), with its record.
    fn main_side<'r>(context: &'r Context<'_, '_>, chains: &[Vec<usize>; 2]) -> (usize, &'r MacroRecord) {
        let side = usize::from(!chains[1].is_empty());
        (side, &context.sides[side].record)
    }

    /// The words of one step of a chain: the macro as the source writes it, and the place of its
    /// definition (`FILE:LINE` in the tree, else its crate).
    fn chain_texts(context: &Context<'_, '_>, chains: &[Vec<usize>; 2]) -> Vec<String> {
        let (side, record) = Self::main_side(context, chains);
        chains[side]
            .iter()
            .filter_map(|expansion| record.expansion(*expansion))
            .map(|expansion| {
                let call = match expansion.k.as_str() {
                    "bang" => format!("{}!", expansion.n),
                    "derive" => format!("#[derive({})]", expansion.n),
                    "attr" => format!("#[{}]", expansion.n),
                    _ => format!("{} {}", expansion.k, expansion.n),
                };
                let at = expansion
                    .d
                    .and_then(|index| record.index.d.get(index))
                    .map(|definition| Self::place(context, side, definition).unwrap_or_else(|| format!("crate `{}`", definition.c)));
                at.map_or(call.clone(), |at| format!("{call} ({at})"))
            })
            .collect()
    }

    /// The place of a definition in the tree of a side, as `FILE:LINE`.
    fn place(context: &Context<'_, '_>, side: usize, definition: &Definition) -> Option<String> {
        Self::definition_place(&context.sides[side], definition)
    }

    /// The place of a definition in the tree of a side, as `FILE:LINE`.
    fn definition_place(found: &Side<'_>, definition: &Definition) -> Option<String> {
        let place = definition.s?;
        let file = found.record.file(place)?;
        Some(format!("{file}:{}", Lines::pos(found.tree.rust_files.get(file)?, place.1).0))
    }

    /// Each definition of the chains that is not equal in the two versions, with its cause.
    fn definitions(context: &Context<'_, '_>, chains: &[Vec<usize>; 2]) -> Vec<String> {
        let definition = |side: usize, expansion: usize| {
            let record = &context.sides[side].record;
            record.expansion(expansion)?.d.and_then(|index| record.index.d.get(index))
        };
        let paths: BTreeSet<&str> = [0, 1]
            .into_iter()
            .flat_map(|side| chains[side].iter().filter_map(move |expansion| definition(side, *expansion)))
            .map(|found| found.p.as_str())
            .collect();
        paths
            .into_iter()
            .filter_map(|path| {
                let find = |side: usize| context.sides[side].record.index.d.iter().find(|found| found.p == path);
                let place = find(1).and_then(|found| Self::place(context, 1, found));
                let cause = context.changed.definition_change(context.sides, find(0), find(1), place)?;
                Some(format!("`{path}`: {cause}"))
            })
            .collect()
    }

    /// Each changed source range of the input of an expansion of the chains: the call site, and
    /// for an attribute or a derive the item of pass A that holds the call site. [R119-23] A pass
    /// of the compiler over the syntax tree (the kind `pass` of the record, such as the test
    /// harness) has no call that the source writes, so it has no input: its nodes come from the
    /// inner expansions of its chain.
    fn inputs(context: &Context<'_, '_>, chains: &[Vec<usize>; 2]) -> Vec<Source> {
        [0, 1]
            .into_iter()
            .flat_map(|side| {
                let found = &context.sides[side];
                chains[side]
                    .iter()
                    .filter(|expansion| found.record.expansion(**expansion).is_some_and(|inner| inner.k != "pass"))
                    .flat_map(|expansion| Self::input_ranges(context, side, *expansion))
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    /// The changed source ranges of the input of one expansion of a side: the call site, and for
    /// an attribute or a derive the item of pass A that holds the call site.
    fn input_ranges(context: &Context<'_, '_>, side: usize, expansion: usize) -> Vec<Source> {
        let found = &context.sides[side];
        let Some((expansion, place)) = found.record.expansion(expansion).and_then(|inner| Some((inner, inner.c?))) else {
            return Vec::new();
        };
        let Some(file) = found.record.file(place) else {
            return Vec::new();
        };
        let item = matches!(expansion.k.as_str(), "attr" | "derive")
            .then(|| found.item(file, place.1, place.2).and_then(|item| Lines::item(found.tree, item)))
            .flatten();
        [Some((place.1, place.2)), item]
            .into_iter()
            .flatten()
            .filter(|range| context.changed.overlaps(side, file, *range))
            .map(|range| Source {
                side,
                file: file.to_string(),
                range,
                target: None,
            })
            .collect()
    }
}
