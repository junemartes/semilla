//! The claim checkers.
//!
//! Each checker selects the edits that its claim explains, and checks their shape. Three methods
//! exist (design section 8.5):
//! - **Predict:** the claim gives the expected result (renames). The diff applies it first.
//! - **Match the shape:** the edit at the anchor must have the shape of the claim.
//! - **Mask:** a free claim explains all edits inside its block-free subtree.
//!
//! The class of a claim comes from the rule table, or from the MIR when the table says
//! "computed". A neutral claim needs a body proof.

use std::collections::{BTreeMap, BTreeSet};

use semilla_core::ops::{self, OpKind, OpLevel};
use semilla_core::report::Effect;
use semilla_core::{Anchor, Category, Claim, ClaimStatus, Segment, Step};
use semilla_syntax::{Renames, Resolved, Workspace};

use crate::{BodyComparison, BodyStatus, ExprOracle};

mod property;

use property::check_property;

/// The data that all checkers share.
pub struct Context<'a, E: ExprOracle + ?Sized> {
    pub step: &'a Step,
    pub before: &'a Workspace,
    pub after: &'a Workspace,
    pub bodies: &'a BodyIndex,
    pub exprs: &'a E,
    pub renames: &'a Renames,
    /// The local calls of each item after the step (from the syntax), for the property claims.
    pub calls: &'a BTreeMap<String, BTreeSet<String>>,
    /// The MIR facts of each item after the step, or `None` before phase 2.
    pub facts: Option<&'a BTreeMap<String, crate::ItemFacts>>,
}

/// The result of one checker.
#[derive(Clone, Debug)]
pub struct Outcome {
    pub status: ClaimStatus,
    pub category: Option<Category>,
    pub effect: Option<Effect>,
    pub witness: Option<String>,
    pub hint: Option<String>,
    pub before: Option<String>,
    pub after: Option<String>,
    /// True if the claim is valid without an edit (a rename that the diff applied first).
    pub self_evident: bool,
    /// For a refuted `calls-only` claim: the complete list of `calls` that makes the claim true.
    pub complete_calls: Vec<String>,
}

impl Outcome {
    fn new(status: ClaimStatus) -> Outcome {
        Outcome {
            status,
            category: None,
            effect: None,
            witness: None,
            hint: None,
            before: None,
            after: None,
            self_evident: false,
            complete_calls: Vec::new(),
        }
    }

    fn malformed(reason: impl Into<String>) -> Outcome {
        Outcome::new(ClaimStatus::Malformed { reason: reason.into() })
    }

    fn verified(proof: &str) -> Outcome {
        Outcome::new(ClaimStatus::Verified { proof: proof.to_string() })
    }

    fn refuted(reason: impl Into<String>) -> Outcome {
        Outcome::new(ClaimStatus::Refuted { reason: reason.into() })
    }
}

/// Finds the MIR bodies of each item.
pub struct BodyIndex {
    /// The item path → the statuses of its bodies (the function and its closures).
    by_item: BTreeMap<String, Vec<BodyStatus>>,
    /// The MIR name → the item path.
    items: BTreeMap<String, String>,
    /// The MIR name and the place → the item path. Two definitions of one name under `cfg`
    /// (twins) have one MIR name at two places, and each has its own item (batch 7b, part 4).
    places: BTreeMap<(String, Option<(String, usize)>), String>,
    /// The MIR name → its status. With twins: a status that is not equal wins.
    statuses: BTreeMap<String, BodyStatus>,
    /// The item path and the MIR name → the uses of the build configuration in the changed
    /// bodies.
    config: BTreeMap<String, std::collections::BTreeSet<String>>,
    /// The item path and the MIR name → the configurations in which a body is not equal, if
    /// the body is equal in a different checked configuration (batch 5s, A5).
    differs_in: BTreeMap<String, std::collections::BTreeSet<String>>,
    /// The item path and the MIR name → the configurations in which each body that is not
    /// equal has a proof (batch 5u, part A). The set is empty if one body has no proof in each
    /// configuration.
    equal_in: BTreeMap<String, std::collections::BTreeSet<String>>,
    /// The item path and the MIR name → the causes of a removed proof (batch 5u).
    stopped: BTreeMap<String, Vec<String>>,
    pub available: bool,
}

impl BodyIndex {
    pub fn new(bodies: &[BodyComparison], after: &Workspace, before: &Workspace) -> BodyIndex {
        // [R89.3-1] The line starts of each file, one time for each file of each tree: the place
        // of each body is a search in the table, not a scan of the text before it.
        let mut lines = [LineTables::default(), LineTables::default()];
        let mut index = BodyIndex {
            by_item: BTreeMap::new(),
            items: BTreeMap::new(),
            places: BTreeMap::new(),
            statuses: BTreeMap::new(),
            config: BTreeMap::new(),
            differs_in: BTreeMap::new(),
            equal_in: BTreeMap::new(),
            stopped: BTreeMap::new(),
            available: !bodies.is_empty(),
        };
        for body in bodies {
            let twin_differs = index
                .statuses
                .get(&body.name)
                .is_some_and(|status| !matches!(status, BodyStatus::Equal { .. }));
            if !(twin_differs && matches!(body.status, BodyStatus::Equal { .. })) {
                index.statuses.insert(body.name.clone(), body.status.clone());
            }
            // A body that exists only before has its span in the "before" tree.
            // The span is a place in the tree of the body. In the other tree, only the name
            // can find the item (batch 6b, part 2): a line of a body from a macro in the new
            // tree can be a line of a different function in the old tree.
            let other = |workspace: &Workspace| find_item_by(&body.name, None, workspace);
            let [lines_after, lines_before] = &mut lines;
            let item = if body.status == BodyStatus::BeforeOnly {
                find_item(body, before, lines_before).or_else(|| other(after))
            } else {
                find_item(body, after, lines_after).or_else(|| other(before))
            };
            // The rules of the build configuration change no status (design 35). A body with a
            // cause in `stopped` is a body with a text edit: its uses go to the notes.
            let stopped = !body.stopped.is_empty();
            let uses_config = !body.config.is_empty() && (stopped || !matches!(body.status, BodyStatus::Equal { .. }));
            // R70.2-1 (c): the uses of the note come from the name record of the tree of the
            // body. A use that resolves to a definition that the configuration builds gives no
            // note. The status of the body does not change (the stop of a proof stays).
            let trees = if body.status == BodyStatus::BeforeOnly {
                [before, after]
            } else {
                [after, before]
            };
            let filter = |list: &[String]| -> Vec<String> {
                list.iter()
                    .filter_map(|entry| match &item {
                        Some(item) => crate::records::cfg_use(trees, item, entry),
                        None => Some(entry.clone()),
                    })
                    .collect()
            };
            let config = filter(&body.config);
            let stopped_uses = filter(&body.stopped);
            if uses_config {
                index.config.entry(body.name.clone()).or_default().extend(config.iter().cloned());
            }
            if !matches!(body.status, BodyStatus::Equal { .. }) {
                // The intersection: a configuration has a proof only if each body has one.
                let equal: std::collections::BTreeSet<String> = body.equal_in.iter().cloned().collect();
                for key in std::iter::once(&body.name).chain(item.iter()) {
                    match index.equal_in.get_mut(key) {
                        Some(old) => old.retain(|config| equal.contains(config)),
                        None => {
                            index.equal_in.insert(key.clone(), equal.clone());
                        }
                    }
                }
            }
            if stopped {
                for key in std::iter::once(&body.name).chain(item.iter()) {
                    let list = index.stopped.entry(key.clone()).or_default();
                    list.extend(stopped_uses.iter().filter(|text| !list.contains(text)).cloned().collect::<Vec<_>>());
                }
            }
            if !body.differs_in.is_empty() {
                index
                    .differs_in
                    .entry(body.name.clone())
                    .or_default()
                    .extend(body.differs_in.iter().cloned());
                if let Some(item) = &item {
                    index.differs_in.entry(item.clone()).or_default().extend(body.differs_in.iter().cloned());
                }
            }
            if let Some(item) = item {
                if uses_config {
                    index.config.entry(item.clone()).or_default().extend(config.iter().cloned());
                }
                index.items.insert(body.name.clone(), item.clone());
                index.places.insert((body.name.clone(), body.span.clone()), item.clone());
                index.by_item.entry(item).or_default().push(body.status.clone());
            }
        }
        index
    }

    /// The uses of the build configuration in the changed bodies of an item (or a MIR name):
    /// the text of each macro call. Empty for a body that is equal on the two sides.
    #[must_use]
    pub fn config(&self, name: &str) -> Vec<String> {
        self.config.get(name).into_iter().flatten().cloned().collect()
    }

    /// The configurations in which a body of an item (or a MIR name) is not equal, if the body
    /// is equal in a different checked configuration.
    #[must_use]
    pub fn differs_in(&self, name: &str) -> Vec<String> {
        self.differs_in.get(name).into_iter().flatten().cloned().collect()
    }

    /// The configurations in which each body of an item (or a MIR name) that is not equal has
    /// a proof. `None`: the item has no body that is not equal.
    #[must_use]
    pub fn equal_in(&self, name: &str) -> Option<&std::collections::BTreeSet<String>> {
        self.equal_in.get(name)
    }

    /// The causes of a removed proof of a body of an item (or a MIR name) (batch 5u).
    pub fn stopped(&self, name: &str) -> &[String] {
        self.stopped.get(name).map_or(&[][..], Vec::as_slice)
    }

    /// Each changed body that reads the build configuration (the item path and the MIR name
    /// can be in the list for one body).
    pub fn config_names(&self) -> impl Iterator<Item = &String> {
        self.config.keys()
    }

    /// The MIR names of the compared bodies.
    pub fn names(&self) -> impl Iterator<Item = &String> {
        self.statuses.keys()
    }

    /// True if the body of an item (or a MIR name) differs in the step.
    #[must_use]
    pub fn changed(&self, name: &str) -> bool {
        let item = self.status(name).is_some_and(|status| !matches!(status, BodyStatus::Equal { .. }));
        item || self.statuses.get(name).is_some_and(|status| !matches!(status, BodyStatus::Equal { .. }))
    }

    /// The names to show for an affected item (batch 5x, part E). A nested function is its own
    /// body: it has no source item, so its MIR body belongs to the function around it. The
    /// result has the name of each nested function with a changed body, and the item itself
    /// only if a body of its own (the function, a closure) changed.
    #[must_use]
    pub fn shown_bodies(&self, item: &str) -> Vec<String> {
        let mut own = false;
        let mut nested = std::collections::BTreeSet::new();
        for (name, _) in self.items.iter().filter(|(_, of)| of.as_str() == item) {
            if self.statuses.get(name).is_none_or(|status| matches!(status, BodyStatus::Equal { .. })) {
                continue;
            }
            let base = name.split("::{").next().unwrap_or(name);
            match base.strip_prefix(item).filter(|rest| rest.starts_with("::")) {
                Some(_) => {
                    nested.insert(base.to_string());
                }
                None => own = true,
            }
        }
        if nested.is_empty() {
            return vec![item.to_string()];
        }
        own.then(|| item.to_string()).into_iter().chain(nested).collect()
    }

    /// The item path of a MIR name.
    #[must_use]
    pub fn item_of_name(&self, name: &str) -> Option<String> {
        self.items.get(name).cloned()
    }

    #[must_use]
    pub fn item_of(&self, body: &BodyComparison) -> Option<String> {
        self.places
            .get(&(body.name.clone(), body.span.clone()))
            .or_else(|| self.items.get(&body.name))
            .cloned()
    }

    /// True if at least one MIR body belongs to the item: a checked configuration compiles it.
    #[must_use]
    pub fn has_body(&self, item: &str) -> bool {
        self.by_item.contains_key(item)
    }

    /// The combined status of all bodies of an item: equal only if all are equal.
    #[must_use]
    pub fn status(&self, item: &str) -> Option<BodyStatus> {
        let statuses = self.by_item.get(item)?;
        let mut cfg_changed = false;
        let mut different = false;
        let mut level = "n0".to_string();
        let mut proof = Vec::new();
        for status in statuses {
            match status {
                BodyStatus::Equal { level: found, proof: rules } => {
                    if found > &level {
                        level.clone_from(found);
                    }
                    proof.extend(rules.iter().cloned());
                }
                BodyStatus::Different { cfg_changed: changed } => {
                    different = true;
                    cfg_changed |= changed;
                }
                BodyStatus::BeforeOnly | BodyStatus::AfterOnly => different = true,
            }
        }
        Some(if different {
            BodyStatus::Different { cfg_changed }
        } else {
            BodyStatus::Equal { level, proof }
        })
    }
}

/// Finds the syntax item of a MIR body: by the byte range first (design 40.2), then by the
/// line of the span, then by the name.
fn find_item(body: &BodyComparison, workspace: &Workspace, lines: &mut LineTables) -> Option<String> {
    if let (Some((file, _)), Some(range)) = (&body.span, body.range)
        && !crate::is_test_harness_main(&body.name)
        && let Some(item) = find_item_in(file, range, workspace, lines)
    {
        return Some(item);
    }
    find_item_by(&body.name, body.span.as_ref(), workspace)
}

/// Finds the smallest function item of a file that contains a byte range of the file as
/// written (design 40.2). `None` if the workspace does not have the file, or no function
/// contains the range.
pub fn find_item_by_range(file: &str, range: (usize, usize), workspace: &Workspace) -> Option<String> {
    find_item_in(file, range, workspace, &mut LineTables::default())
}

/// The byte offset of the start of each line of the files of one workspace, made at the first
/// use of each file (R89.3-1).
#[derive(Default)]
pub(crate) struct LineTables(std::collections::HashMap<String, Vec<usize>>);

impl LineTables {
    /// The line (from 1) and the column (in characters) of a byte offset of a text: the result
    /// of a count of the line ends before the offset. `None` if the offset is not a character
    /// boundary of the text.
    pub(crate) fn place(&mut self, file: &str, text: &str, offset: usize) -> Option<(usize, usize)> {
        text.get(..offset)?;
        let starts = self
            .0
            .entry(file.to_string())
            .or_insert_with(|| std::iter::once(0).chain(text.match_indices('\n').map(|(at, _)| at + 1)).collect());
        // The count of the line starts at or before the offset is the line.
        let line = starts.partition_point(|start| *start <= offset);
        let start = starts[line - 1];
        Some((line, text[start..offset].chars().count()))
    }
}

/// [`find_item_by_range`] with the line tables of the workspace.
fn find_item_in(file: &str, range: (usize, usize), workspace: &Workspace, lines: &mut LineTables) -> Option<String> {
    let text = workspace.rust_files.get(file)?;
    let (start, end) = (lines.place(file, text, range.0)?, lines.place(file, text, range.1)?);
    let inside = |item: &&semilla_syntax::Item| {
        item.kind == semilla_syntax::ItemKind::Fn
            && item.file == file
            && (item.line_start, item.col_start) <= start
            && end <= (item.line_end, item.col_end)
    };
    let found: Vec<&semilla_syntax::Item> = match workspace.body_items() {
        Some(index) => index
            .by_file
            .get(file)
            .into_iter()
            .flatten()
            .filter_map(|body| workspace.items.get(&body.path))
            .filter(inside)
            .collect(),
        None => workspace.items.values().filter(inside).collect(),
    };
    // The smallest item: the last start, then the first end, then the first path.
    found
        .into_iter()
        .max_by(|a, b| {
            (a.line_start, a.col_start)
                .cmp(&(b.line_start, b.col_start))
                .then((b.line_end, b.col_end).cmp(&(a.line_end, a.col_end)))
                .then(b.path.cmp(&a.path))
        })
        .map(|item| item.path.clone())
}

/// Finds the syntax item of a MIR body name and span.
pub fn find_item_by(name: &str, span: Option<&(String, usize)>, workspace: &Workspace) -> Option<String> {
    // The `main` function of the test harness has no source item.
    if crate::is_test_harness_main(name) {
        return None;
    }
    // Design 37.20: a large step asks this question two million times, and most questions are
    // equal. The workspace keeps each answer, and its index gives the items of the file of the
    // span. The answer is the answer of the full search: the smallest item at the line, and of
    // two equal items the first path.
    if let Some(index) = workspace.body_items() {
        let known = |found: &semilla_syntax::load::FoundItems| {
            found
                .get(name)
                .and_then(|spans| spans.iter().find(|(at, _)| at.as_ref() == span).map(|(_, item)| item.clone()))
        };
        if let Some(item) = known(&index.found.lock().unwrap_or_else(std::sync::PoisonError::into_inner)) {
            return item;
        }
        let item = find_indexed(name, span, workspace, &index.by_file);
        index
            .found
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .entry(name.to_string())
            .or_default()
            .push((span.cloned(), item.clone()));
        return item;
    }
    find_scan(name, span, workspace)
}

/// [`find_item_by`] with a read of each item of the workspace. This is the rule; the index must
/// give the same answer.
pub(crate) fn find_scan(name: &str, span: Option<&(String, usize)>, workspace: &Workspace) -> Option<String> {
    // The file of the span itself wins over a file that only ends with it (R61.14-2).
    let exact = span.is_some_and(|(file, _)| {
        workspace.items.values().any(|item| {
            item.file == *file
                && matches!(
                    item.kind,
                    semilla_syntax::ItemKind::Fn | semilla_syntax::ItemKind::Const | semilla_syntax::ItemKind::Static
                )
        })
    });
    let same_file = |file: &str, item_file: &str| {
        if exact {
            item_file == file
        } else {
            file.ends_with(item_file) || item_file.ends_with(file)
        }
    };
    if let Some((file, line)) = span {
        let found = workspace
            .items
            .values()
            .filter(|item| {
                item.kind == semilla_syntax::ItemKind::Fn && same_file(file, &item.file) && item.line_start <= *line && *line <= item.line_end
            })
            .min_by_key(|item| item.line_end - item.line_start);
        if let Some(item) = found {
            return Some(item.path.clone());
        }
    }
    let name = name.split("::{").next().unwrap_or(name);
    if workspace.items.contains_key(name) {
        return Some(name.to_string());
    }
    // A constant or a static of a target that is not the library (batch 5n, A4). The MIR name
    // starts with the crate name of the target (`hex::DATA` for `benches/hex.rs`), and the item
    // path starts with the package and the target (`hex::hex::DATA`). The span and the last
    // name of the body find the item.
    let (file, line) = span?;
    let short = name.rsplit("::").next()?;
    let found = workspace.items.values().filter(|item| {
        matches!(item.kind, semilla_syntax::ItemKind::Const | semilla_syntax::ItemKind::Static)
            && same_file(file, &item.file)
            && item.line_start <= *line
            && *line <= item.line_end
            && item.path.rsplit("::").next() == Some(short)
    });
    found.min_by_key(|item| item.line_end - item.line_start).map(|item| item.path.clone())
}

/// [`find_item_by`] with the index of the workspace ([`Workspace::body_items`]).
pub(crate) fn find_indexed(
    name: &str,
    span: Option<&(String, usize)>,
    workspace: &Workspace,
    index: &BTreeMap<String, Vec<semilla_syntax::BodyItem>>,
) -> Option<String> {
    use semilla_syntax::{BodyItem, ItemKind};
    // The items at the line of the span, in each file that the file of the span can be.
    // The file of the span itself wins: `lexer-core/tests/lib.rs` also ends with the file
    // `tests/lib.rs` of a different package (R61.14-2).
    fn at_line<'a>(index: &'a BTreeMap<String, Vec<BodyItem>>, file: &'a str, line: usize) -> impl Iterator<Item = &'a BodyItem> {
        let exact = index.contains_key(file);
        let files = index.iter().filter(move |(item_file, _)| {
            if exact {
                item_file.as_str() == file
            } else {
                file.ends_with(item_file.as_str()) || item_file.ends_with(file)
            }
        });
        files
            .flat_map(|(_, items)| items)
            .filter(move |item| item.line_start <= line && line <= item.line_end)
    }
    if let Some((file, line)) = span
        && let Some(item) = at_line(index, file, *line)
            .filter(|item| item.kind == ItemKind::Fn)
            .min_by_key(|item| (item.line_end - item.line_start, &item.path))
    {
        return Some(item.path.clone());
    }
    let name = name.split("::{").next().unwrap_or(name);
    if workspace.items.contains_key(name) {
        return Some(name.to_string());
    }
    let (file, line) = span?;
    let short = name.rsplit("::").next()?;
    let found = at_line(index, file, *line)
        .filter(|item| matches!(item.kind, ItemKind::Const | ItemKind::Static) && item.path.rsplit("::").next() == Some(short));
    found
        .min_by_key(|item| (item.line_end - item.line_start, &item.path))
        .map(|item| item.path.clone())
}

/// Adds the `impl` blocks of each moved type to the rename map (batch 5x, part B): a block of
/// the old module with the moved type as its self type, when the block is not in the old module
/// after the step and a block with the same name is in the new module. The methods of a trait
/// impl follow their block. The diff then compares each block with its moved block, and an
/// edit in a block stays an edit.
pub fn moved_impls(step: &Step, before: &Workspace, after: &Workspace, renames: &mut Renames) {
    use semilla_syntax::ItemKind;
    for claim in step.claims.iter().filter(|claim| claim.op == "move-item") {
        let Some((at, to)) = claim.at.as_ref().zip(claim.arg_str("to")) else {
            continue;
        };
        let new_path = full_path(&at.item, to);
        let (old_module, new_module, name) = (parent(&at.item), parent(&new_path), last_segment(&at.item));
        let is_type = before
            .items
            .get(&at.item)
            .is_some_and(|item| matches!(item.kind, ItemKind::Struct | ItemKind::Enum | ItemKind::Type));
        if !is_type || old_module == new_module || name != last_segment(&new_path) {
            continue;
        }
        let start = format!("{old_module}::impl ");
        let blocks: Vec<(String, String)> = before
            .items
            .values()
            .filter(|item| item.kind == ItemKind::Impl)
            .filter_map(|item| {
                let tail = item.path.strip_prefix(&start)?;
                // The owner of the block: `Name`, or `<Name as Trait>`. A twin has a suffix `#N`.
                let owner = tail
                    .rsplit_once('#')
                    .filter(|(_, number)| !number.is_empty() && number.chars().all(|c| c.is_ascii_digit()))
                    .map_or(tail, |(owner, _)| owner);
                let own = owner == name
                    || owner
                        .strip_prefix('<')
                        .and_then(|rest| rest.strip_prefix(name))
                        .is_some_and(|rest| rest.starts_with(" as "));
                let moved = format!("{new_module}::impl {tail}");
                (own && !after.items.contains_key(&item.path) && after.items.get(&moved).is_some_and(|found| found.kind == ItemKind::Impl))
                    .then(|| (owner.to_string(), tail.to_string()))
            })
            .collect();
        for (owner, tail) in blocks {
            renames
                .items
                .entry(format!("{start}{tail}"))
                .or_insert_with(|| format!("{new_module}::impl {tail}"));
            if owner.starts_with('<') {
                let methods = format!("{old_module}::{owner}::");
                for path in before.items.keys().filter(|path| path.starts_with(&methods)) {
                    renames
                        .items
                        .entry(path.clone())
                        .or_insert_with(|| format!("{new_module}::{}", &path[old_module.len() + 2..]));
                }
            }
        }
    }
}

/// Builds the renames of a step from its identity claims.
///
/// # Panics
/// Does not panic: the guard of the `rewrite-item` arm makes sure that the claim has the argument `new`.
pub fn renames(step: &Step, before: &Workspace) -> Renames {
    let mut renames = Renames::default();
    for claim in &step.claims {
        let Some(at) = &claim.at else { continue };
        match claim.op.as_str() {
            "rename" | "move-item" => {
                let Some(to) = claim.arg_str("to") else { continue };
                let new_path = full_path(&at.item, to);
                let old_name = last_segment(&at.item);
                let new_name = last_segment(&new_path);
                renames.items.insert(at.item.clone(), new_path.clone());
                // A field: the uses follow at the field positions only (not a local variable).
                if before
                    .items
                    .get(&at.item)
                    .is_some_and(|item| item.kind == semilla_syntax::ItemKind::Field)
                {
                    if old_name != new_name {
                        renames.fields.push((old_name.to_string(), new_name.to_string()));
                    }
                    continue;
                }
                // A trait method: the methods of the impls of the trait follow. The MIR names of
                // the impl methods are `<Type as crate::Trait>::method`, so the map also has the
                // key `crate::Trait>::method` for the body compare.
                let owner = parent(&at.item);
                if claim.op == "rename"
                    && before.items.get(owner).is_some_and(|item| item.kind == semilla_syntax::ItemKind::Trait)
                    && owner == parent(&new_path)
                {
                    let trait_name = last_segment(owner);
                    for path in before.items.keys().filter(|path| impl_method_of(path, trait_name, old_name)) {
                        renames
                            .items
                            .insert(path.clone(), format!("{}{new_name}", &path[..path.len() - old_name.len()]));
                    }
                    renames.items.insert(format!("{owner}>::{old_name}"), format!("{owner}>::{new_name}"));
                }
                // The methods, the fields, and the variants of a renamed type follow the type.
                for path in before.items.keys().filter(|path| is_child(path, &at.item)) {
                    renames.items.insert(path.clone(), format!("{new_path}{}", &path[at.item.len()..]));
                }
                if old_name != new_name {
                    renames.idents.push((None, old_name.to_string(), new_name.to_string()));
                }
            }
            // A rewrite under a new path: the references follow the new path, like a rename.
            "rewrite-item" if claim.arg_str("new").is_some() => {
                let new_path = full_path(&at.item, claim.arg_str("new").unwrap());
                if new_path != at.item {
                    renames.items.insert(at.item.clone(), new_path.clone());
                    let (old_name, new_name) = (last_segment(&at.item), last_segment(&new_path));
                    if old_name != new_name {
                        renames.idents.push((None, old_name.to_string(), new_name.to_string()));
                    }
                }
            }
            "rename-local" => {
                let Some(to) = claim.arg_str("to") else { continue };
                // Design 52.2: the map of a local needs a sure binding.
                let sure = |old: &String| {
                    before
                        .items
                        .get(&at.item)
                        .is_some_and(|item| crate::sites::sure_binding(before, item, old))
                };
                if let Some(old) = rename_local_from(before, claim, at).filter(sure) {
                    renames.idents.push((Some(at.item.clone()), old, to.to_string()));
                }
            }
            _ => {}
        }
    }
    renames
}

/// The new items that a claim declares (they can exist on the "after" side only).
#[must_use]
pub fn declared_new_items(claim: &Claim) -> Vec<String> {
    match claim.op.as_str() {
        "extract-function" => claim
            .arg_str("new")
            .map_or_default(|new| vec![full_path(claim.at.as_ref().map_or("", |a| a.item.as_str()), new)]),
        "add-item" => claim.at.iter().map(|at| at.item.clone()).collect(),
        _ => Vec::new(),
    }
}

/// True if `path` is the method `method` of an impl of a trait with the last name `trait_name`:
/// `module::<Type as path::Trait>::method`.
fn impl_method_of(path: &str, trait_name: &str, method: &str) -> bool {
    let Some(owner) = path.strip_suffix(method).and_then(|rest| rest.strip_suffix(">::")) else {
        return false;
    };
    owner
        .rsplit_once(" as ")
        .is_some_and(|(_, tr)| last_segment(tr.split('<').next().unwrap_or(tr)) == trait_name)
}

/// `to` can be a full path, or a new last segment for the same parent. For a field
/// (`shop::Account.balance`), a last name replaces the field name.
fn full_path(item: &str, to: &str) -> String {
    if to.contains("::") || to.contains('.') {
        to.to_string()
    } else if let Some((owner, _)) = item.rsplit_once('.').filter(|(_, field)| !field.contains("::")) {
        format!("{owner}.{to}")
    } else {
        match item.rsplit_once("::") {
            Some((parent, _)) => format!("{parent}::{to}"),
            None => to.to_string(),
        }
    }
}

/// True if the text can declare an item with the name: the word is after a keyword of an item
/// (`fn NAME`, `struct NAME`, …).
fn declares(text: &str, word: &str) -> bool {
    let name = |c: char| c.is_alphanumeric() || c == '_';
    text.match_indices(word).any(|(at, _)| {
        let before = text[..at].trim_end();
        let whole = before.len() < at && !text[at + word.len()..].chars().next().is_some_and(name);
        let keyword = before.rsplit(|c: char| !name(c)).next().unwrap_or("");
        whole
            && matches!(
                keyword,
                "fn" | "struct" | "enum" | "union" | "const" | "static" | "type" | "mod" | "trait"
            )
    })
}

/// A path with no twin number: `a::b#0::c` gives `a::b::c`. The name of a compiled body has no
/// twin number.
pub(crate) fn no_twin_numbers(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    let mut rest = path;
    while let Some(at) = rest.find('#') {
        let digits = rest[at + 1..].chars().take_while(char::is_ascii_digit).count();
        let after = &rest[at + 1 + digits..];
        out.push_str(&rest[..at]);
        if digits == 0 || !(after.is_empty() || after.starts_with("::") || after.starts_with('.')) {
            out.push_str(&rest[at..at + 1 + digits]);
        }
        rest = after;
    }
    out.push_str(rest);
    out
}

/// The rename map for the compare of the bodies (design 37.4). A path of a twin has a number
/// (`bs58::encode#0::max_encoded_len`: a module and a function have the name `encode`). The name
/// of the compiled body has no number, so the key did not match. A key with a number gets the
/// name with no number if no other item of its tree can have this name. Else the key stays as
/// it is, it matches no body, and the compare result stays `code different`.
pub fn body_renames(renames: &BTreeMap<String, String>, before: &Workspace, after: &Workspace) -> BTreeMap<String, String> {
    body_renames_read(renames, before, after, [None, None])
}

/// [`body_renames`] with the files that a checked unit of each tree reads (design 38.10). An
/// item in a file that no checked unit reads gives no compiled body: it does not take the
/// name of a twin (`sys#1::f` in `sys/windows.rs` does not take `sys::f` from `sys#0::f`).
/// `None`: the files are not known, so each item can give a body.
pub fn body_renames_read(
    renames: &BTreeMap<String, String>,
    before: &Workspace,
    after: &Workspace,
    read: [Option<&BTreeSet<String>>; 2],
) -> BTreeMap<String, String> {
    // The name of a compiled body has the crate name of its target, not the target form of
    // the item path (design 56.1). [R110.6-2] A method of an inherent `impl` block in a module
    // that is not the module of its self type has the name of the block in the compiled code.
    let (old_paths, new_paths) = (crate::identity::OwnPaths::new(before), crate::identity::OwnPaths::new(after));
    let compiled_names = |map: BTreeMap<String, String>| -> BTreeMap<String, String> {
        map.into_iter()
            .map(|(old, new)| {
                (
                    semilla_syntax::load::compiled_path(&old_paths.compiled(&old)),
                    semilla_syntax::load::compiled_path(&new_paths.compiled(&new)),
                )
            })
            .collect()
    };
    if !renames.iter().any(|(old, new)| old.contains('#') || new.contains('#')) {
        return compiled_names(renames.clone());
    }
    // True if only the item `path` of the tree can give a body with the name `plain`.
    let unique = |workspace: &Workspace, path: &str, plain: &str| -> bool {
        let read = if std::ptr::eq(workspace, before) { read[0] } else { read[1] };
        workspace
            .items
            .iter()
            .filter(|(other, _)| other.as_str() != path && !is_child(other, path) && !is_child(path, other))
            .filter(|(_, item)| read.is_none_or(|files| files.contains(&item.file)))
            // A module or a type gives no body of its own path (R128-15): its items have their
            // own entries.
            .filter(|(_, item)| !item.kind.is_type_space())
            .all(|(other, item)| {
                if !other.contains('#') {
                    // An item with no number: a different path, and its name is its path.
                    return other != plain && !is_child(other, plain);
                }
                let name = no_twin_numbers(other);
                if name == plain || is_child(&name, plain) {
                    return false;
                }
                // A twin with the name of a parent (the function `encode` for the module `encode`):
                // an item in its body has a name below it, and the loader does not list such an
                // item. The text of the twin must not declare the next name.
                match plain.strip_prefix(name.as_str()).and_then(|rest| rest.strip_prefix("::")) {
                    Some(rest) => {
                        let next = rest.split("::").next().unwrap_or(rest);
                        !declares(&item.source, next)
                    }
                    None => true,
                }
            })
    };
    let mut out: BTreeMap<String, String> = BTreeMap::new();
    let mut taken: BTreeMap<String, usize> = BTreeMap::new();
    let plain: Vec<(String, String)> = renames.iter().map(|(old, new)| (no_twin_numbers(old), no_twin_numbers(new))).collect();
    // A rename of an item in a file that no checked unit reads gives no body (design 38.10).
    let compiled = |old: &str| read[0].is_none_or(|files| before.items.get(old).is_none_or(|item| files.contains(&item.file)));
    for ((old, _), (key, _)) in plain.iter().zip(renames) {
        if compiled(key) {
            *taken.entry(old.clone()).or_default() += 1;
        }
    }
    for ((old, new), (plain_old, plain_new)) in renames.iter().zip(&plain) {
        let numbered = old.contains('#') || new.contains('#');
        if numbered && compiled(old) && taken.get(plain_old) == Some(&1) && unique(before, old, plain_old) && unique(after, new, plain_new) {
            out.insert(plain_old.clone(), plain_new.clone());
        } else {
            out.insert(old.clone(), new.clone());
        }
    }
    compiled_names(out)
}

/// True if `path` is a child of `parent`: a method or a variant (`parent::x`) or a field
/// (`parent.x`).
#[must_use]
pub fn is_child(path: &str, parent: &str) -> bool {
    path.strip_prefix(parent)
        .is_some_and(|rest| rest.starts_with("::") || rest.starts_with('.'))
}

pub(crate) fn last_segment(path: &str) -> &str {
    let last = path.rsplit("::").next().unwrap_or(path);
    last.rsplit_once('.').map_or(last, |(_, field)| field)
}

/// The parent path (the module of an item), or the empty text.
fn parent(path: &str) -> &str {
    path.rsplit_once("::").map_or("", |(parent, _)| parent)
}

/// The variable name of a `let` statement (without `mut` and a type).
fn local_name(workspace: &Workspace, at: &Anchor) -> Option<String> {
    let node = semilla_syntax::resolve_node(workspace, at)?;
    let pattern = if node.kind == "let" { node.child("pat")? } else { node };
    pattern
        .text
        .split(' ')
        .find(|token| *token != "mut" && *token != "ref" && token.chars().next().is_some_and(|c| c.is_alphabetic() || c == '_'))
        .map(str::to_string)
}

/// The old name of a `rename-local` claim: the variable of the `let` at the anchor, or `from`
/// (a parameter, or a `let` or `for` variable of the item at the anchor).
fn rename_local_from(workspace: &Workspace, claim: &Claim, at: &Anchor) -> Option<String> {
    let Some(from) = claim.arg_str("from") else {
        return local_name(workspace, at);
    };
    let item = workspace.items.get(&at.item)?;
    is_binding(item, from).then(|| from.to_string())
}

/// True if `name` is a parameter, or a `let` or `for` variable, of the item.
#[must_use]
pub fn is_binding(item: &semilla_syntax::Item, name: &str) -> bool {
    let signature = crate::hints::words(&item.signature);
    let parameter = signature.windows(2).any(|pair| pair[0] == name && pair[1] == ":")
        || signature.windows(3).any(|t| t[0] == "mut" && t[1] == name && t[2] == ":");
    let tokens = crate::hints::words(&item.text);
    let local = tokens
        .windows(3)
        .any(|t| (t[0] == "let" || t[0] == "for") && (t[1] == name || (t[1] == "mut" && t[2] == name)));
    parameter || local
}

/// Checks one claim.
#[must_use]
pub fn check(context: &Context<'_, impl ExprOracle + ?Sized>, claim: &Claim) -> Outcome {
    if let Some(message) = ops::retired(&claim.op) {
        return Outcome::malformed(message);
    }
    let Some(info) = ops::op(&claim.op) else {
        return Outcome::malformed(format!("unknown operation `{}`", claim.op));
    };
    if let Some(missing) = info.args.iter().find(|arg| !claim.args.contains_key(**arg)) {
        return Outcome::malformed(format!("`{}` needs the argument `{missing}`", claim.op));
    }
    if let Some(message) = claim.args.keys().find_map(|key| ops::retired_arg(key)) {
        return Outcome::malformed(message);
    }
    // Each argument has a check. An argument that the op does not declare is an error.
    let optional = ops::optional_args(&claim.op);
    if let Some(unknown) = claim
        .args
        .keys()
        .find(|key| !info.args.contains(&key.as_str()) && !optional.contains(&key.as_str()))
    {
        return Outcome::malformed(format!("`{}` has no argument `{unknown}`", claim.op));
    }
    // `rewrite-pattern` without an anchor applies to the whole workspace.
    if info.level != OpLevel::File && claim.at.is_none() && claim.op != "rewrite-pattern" {
        return Outcome::malformed(format!("`{}` needs an anchor (`at`)", claim.op));
    }

    if info.kind == OpKind::Property {
        let mut outcome = check_property(context, claim);
        outcome.self_evident = true;
        outcome.category = None;
        return outcome;
    }

    let mut outcome = match claim.op.as_str() {
        "rewrite-item" => check_rewrite(context, claim),
        "rename" | "move-item" => check_rename(context, claim),
        // The step has no edit: an op that explains the edits at its anchor explains nothing.
        "add-item" | "remove-item" | "change-signature" | "edit-doc" | "swap-operands" => Outcome::new(ClaimStatus::Empty),
        "extract-function" | "inline-function" => check_across(claim),
        // The compound ops first: `add-arm`, `add-else`, and `add-else-if` are not new statements.
        "remove-if" => check_remove_if(context, claim),
        "add-else" | "add-else-if" | "remove-else" | "add-arm" | "remove-arm" | "move-arm" | "change-loop-kind" | "delete-statement" => {
            check_node(context, claim, "statement")
        }
        name if name.starts_with("add-") && info.level == OpLevel::Statement => check_add_statement(context, claim),
        "move-statement" => check_move_statement(claim),
        "wrap-statements" | "unwrap-statements" => check_wrap(claim),
        "rename-local" => check_rename_local(context, claim),
        "extract-variable"
        | "inline-variable"
        | "change-mutability"
        | "change-type-annotation"
        | "invert-if"
        | "swap-branches"
        | "if-to-match"
        | "match-to-if"
        | "guard-clause"
        | "reorder-statements"
        | "question-mark"
        | "change-literal"
        | "change-path"
        | "change-operator"
        | "negate"
        | "wrap-expression"
        | "chain-method"
        | "add-clone"
        | "unwrap-expression"
        | "add-alternative"
        | "remove-alternative" => check_node(context, claim, "node"),
        "change-condition" => check_condition(claim),
        "add-argument" | "remove-argument" => check_argument(context, claim),
        "rewrite-pattern" => crate::pattern::check(claim),
        "replace-expression" | "replace-pattern" | "replace-type" => check_free(context, claim),
        "replace-macro-input" => check_macro_input(context, claim),
        other => Outcome::malformed(format!("the verifier has no checker for `{other}`")),
    };

    if outcome.category.is_none() {
        // Design 42: each op that is not a property has a fixed category.
        outcome.category = info.category;
    }
    outcome
}

fn check_rename(context: &Context<'_, impl ExprOracle + ?Sized>, claim: &Claim) -> Outcome {
    let at = claim.at.as_ref().unwrap();
    let to = full_path(&at.item, claim.arg_str("to").unwrap());
    if !context.before.items.contains_key(&at.item) {
        return Outcome::malformed(format!("`{}` does not exist before the step", at.item));
    }
    if !context.after.items.contains_key(&to) {
        return Outcome::malformed(format!("`{to}` does not exist after the step"));
    }
    // The compare of the step applies the rename map first: the claim explains no edit of its own.
    let mut outcome = Outcome::verified("N1");
    outcome.self_evident = true;
    outcome.before = Some(at.item.clone());
    outcome.after = Some(to.clone());
    // The compare of the whole workspace decides the result (design 35). The step check makes it.
    outcome.category = Some(Category::Rename);
    outcome
}

fn check_rename_local(context: &Context<'_, impl ExprOracle + ?Sized>, claim: &Claim) -> Outcome {
    let at = claim.at.as_ref().unwrap();
    let Some(old) = rename_local_from(context.before, claim, at) else {
        if let Some(from) = claim.arg_str("from") {
            return Outcome::malformed(format!("`{from}` is not a parameter or a `let` or `for` variable of `{}`", at.item));
        }
        return Outcome::malformed("the anchor is not a `let` statement (use `from` with the function as the anchor for a parameter)");
    };
    let to = claim.arg_str("to").unwrap();
    // Design 52.2: a rename of a local needs a sure binding on the two sides.
    let new_item = context.renames.items.get(&at.item).unwrap_or(&at.item);
    let sure = |workspace: &Workspace, item: &str, name: &str| {
        workspace
            .items
            .get(item)
            .is_none_or(|item| crate::sites::sure_binding(workspace, item, name))
    };
    if let Some(name) = [(context.before, &at.item, old.as_str()), (context.after, new_item, to)]
        .into_iter()
        .find(|(workspace, item, name)| !sure(workspace, item, name))
        .map(|found| found.2)
    {
        return Outcome::malformed(format!(
            "`{name}` is not a sure binding in `{}`: the name can be a use of a constant, a static, a variant, or a struct",
            at.item
        ));
    }
    let before = context.before.items.get(&at.item).map_or_default(|item| item.text.clone());
    if context.renames.apply(&at.item, &before) == before {
        return Outcome::new(ClaimStatus::Empty);
    }
    let mut outcome = Outcome::verified("N0");
    outcome.self_evident = true;
    outcome.before = Some(old);
    outcome.after = Some(to.to_string());
    outcome
}

/// `extract-function` and `inline-function`: an item appears (or goes), and a region of the
/// function changes. The step has no edit, so the claim explains nothing.
fn check_across(claim: &Claim) -> Outcome {
    let at = claim.at.as_ref().unwrap();
    if claim.op == "extract-function" {
        let new = full_path(&at.item, claim.arg_str("new").unwrap());
        return Outcome::malformed(format!("the new function `{new}` does not exist after the step"));
    }
    Outcome::new(ClaimStatus::Empty)
}

/// Splits a statement anchor into its block path and its statement index.
fn split_statement(at: &Anchor) -> Option<(Vec<Segment>, usize)> {
    match at.path.last()? {
        Segment::Stmt(index) => Some((at.path[..at.path.len() - 1].to_vec(), *index)),
        _ => None,
    }
}

/// `add-*` statement ops: one inserted statement at the anchor (an "after" anchor).
fn check_add_statement(context: &Context<'_, impl ExprOracle + ?Sized>, claim: &Claim) -> Outcome {
    let at = claim.at.as_ref().unwrap();
    match semilla_syntax::resolve_node(context.after, at) {
        Some(_) => Outcome::new(ClaimStatus::Empty),
        None => Outcome::malformed(format!("no statement at `{at}` after the step (`add-*` anchors use the new numbering)")),
    }
}

/// `remove-if keep=then|else`: the `if` goes, and the statements of the named branch take its
/// place in the block. The verifier compares the block after the step with the block before, with
/// the `if` replaced by the kept branch.
fn check_remove_if(context: &Context<'_, impl ExprOracle + ?Sized>, claim: &Claim) -> Outcome {
    let at = claim.at.as_ref().unwrap();
    let keep = claim.arg_str("keep").unwrap_or("");
    if keep != "then" && keep != "else" {
        return Outcome::malformed(format!("`keep` must be `then` or `else`, not `{keep}`"));
    }
    let Some((parent, index)) = split_statement(at) else {
        // An `if` expression (`let x = if c { a } else { b };`): the node after the step is the
        // expression of the kept branch.
        let Some(node) = semilla_syntax::resolve_node(context.before, at).filter(|node| node.kind == "if") else {
            return Outcome::malformed(format!("no `if` at `{at}` before the step"));
        };
        let Some(kept) = node.child(keep).filter(|branch| branch.kind == "block" && branch.children.len() == 1) else {
            return Outcome::refuted(format!("the `if` has no `{keep}` block with one expression"));
        };
        let after_anchor = Anchor {
            item: context.renames.items.get(&at.item).cloned().unwrap_or_else(|| at.item.clone()),
            path: at.path.clone(),
        };
        let actual = semilla_syntax::resolve_node(context.after, &after_anchor).map(|n| n.text.clone());
        if actual != Some(context.renames.apply(&at.item, &kept.children[0].text)) {
            return Outcome::refuted(format!("the expression after the step is not the `{keep}` branch"));
        }
        return Outcome::new(ClaimStatus::Empty);
    };
    let Some(node) = semilla_syntax::resolve_node(context.before, at).filter(|node| node.kind == "if") else {
        return Outcome::malformed(format!("no `if` statement at `{at}` before the step"));
    };
    let Some(branch) = node.child(keep).filter(|branch| branch.kind == "block") else {
        return Outcome::refuted(format!("the `if` has no plain `{keep}` block"));
    };
    let block_anchor = Anchor {
        item: at.item.clone(),
        path: parent.clone(),
    };
    let after_item = context.renames.items.get(&at.item).cloned().unwrap_or_else(|| at.item.clone());
    let (Some(old_block), Some(new_block)) = (
        semilla_syntax::resolve_node(context.before, &block_anchor),
        semilla_syntax::resolve_node(
            context.after,
            &Anchor {
                item: after_item,
                path: parent,
            },
        ),
    ) else {
        return Outcome::malformed(format!("no block around `{at}`"));
    };
    let apply = |text: &str| context.renames.apply(&at.item, text);
    let mut expected: Vec<String> = Vec::new();
    for (position, child) in old_block.children.iter().enumerate() {
        if position == index {
            expected.extend(branch.children.iter().map(|c| apply(&c.text)));
        } else {
            expected.push(apply(&child.text));
        }
    }
    let actual: Vec<String> = new_block.children.iter().map(|c| c.text.clone()).collect();
    if expected != actual {
        return Outcome::refuted(format!(
            "the block after the step is not the block with the `{keep}` branch in place of the `if`"
        ));
    }
    Outcome::new(ClaimStatus::Empty)
}

/// An op on a statement or an expression: the step has no edit, so the claim explains nothing.
/// A claim whose anchor has no node before the step is malformed.
fn check_node(context: &Context<'_, impl ExprOracle + ?Sized>, claim: &Claim, what: &str) -> Outcome {
    let at = claim.at.as_ref().unwrap();
    match semilla_syntax::resolve_node(context.before, at) {
        Some(_) => Outcome::new(ClaimStatus::Empty),
        None => Outcome::malformed(format!("no {what} at `{at}` before the step")),
    }
}

fn check_move_statement(claim: &Claim) -> Outcome {
    let to: Option<Anchor> = claim.arg_str("to").and_then(|to| to.parse().ok());
    match to {
        Some(_) => Outcome::new(ClaimStatus::Empty),
        None => Outcome::malformed("`to` is not an anchor"),
    }
}

/// `wrap-statements`: `count` statements go into a new compound statement. `unwrap-statements`:
/// the reverse.
fn check_wrap(claim: &Claim) -> Outcome {
    let at = claim.at.as_ref().unwrap();
    match split_statement(at) {
        Some(_) => Outcome::new(ClaimStatus::Empty),
        None => Outcome::malformed("the anchor is not a statement"),
    }
}

fn check_condition(claim: &Claim) -> Outcome {
    let at = claim.at.as_ref().unwrap();
    let is_condition = at
        .path
        .iter()
        .any(|segment| matches!(segment, Segment::Role(role) if role == "cond" || role.as_bytes().ends_with(b".guard")));
    if !is_condition {
        return Outcome::malformed("`change-condition` needs an anchor on a condition (`cond` or a guard)");
    }
    Outcome::new(ClaimStatus::Empty)
}

/// For the tests: [`with_const_values`].
#[doc(hidden)]
pub fn const_values_for_tests(workspace: &Workspace, text: &str) -> String {
    with_const_values(workspace, text)
}

/// Replaces each name of a const with a literal value (`DAILY_LIMIT` → `50_000`) in a token text.
fn with_const_values(workspace: &Workspace, text: &str) -> String {
    let values: BTreeMap<String, String> = workspace
        .items
        .values()
        .filter(|item| item.kind == semilla_syntax::ItemKind::Const)
        .filter_map(|item| {
            use semilla_syntax::rs::ast::{self, HasName};
            let Some(ast::Item::Const(item_const)) = semilla_syntax::rs::parse_item(&item.text) else {
                return None;
            };
            let value = item_const.body()?;
            matches!(value, ast::Expr::Literal(_))
                .then(|| Some((item_const.name()?.text().to_string(), semilla_syntax::rs::compare(&value))))
                .flatten()
        })
        .collect();
    if values.is_empty() {
        return text.to_string();
    }
    text.split(' ')
        .map(|word| values.get(word).cloned().unwrap_or_else(|| word.to_string()))
        .collect::<Vec<_>>()
        .join(" ")
}

fn check_argument(context: &Context<'_, impl ExprOracle + ?Sized>, claim: &Claim) -> Outcome {
    let at = claim.at.as_ref().unwrap();
    match semilla_syntax::resolve_node(context.before, at).filter(|n| matches!(n.kind, "call" | "method_call")) {
        Some(_) => Outcome::new(ClaimStatus::Empty),
        None => Outcome::malformed("the anchor is not a call"),
    }
}

/// Free edits: the edits inside a block-free subtree, with the tightness rule.
fn check_free(context: &Context<'_, impl ExprOracle + ?Sized>, claim: &Claim) -> Outcome {
    let at = claim.at.as_ref().unwrap();
    let Some(node) = semilla_syntax::resolve_node(context.before, at) else {
        return Outcome::malformed(format!("no node at `{at}` before the step"));
    };
    if node.stmt || node.kind == "block" || matches!(semilla_syntax::resolve(context.before, at), Some(Resolved::Item(_))) {
        return Outcome::malformed("a free edit must be on an expression, a pattern, or a type, not on a statement or a block");
    }
    Outcome::new(ClaimStatus::Empty)
}

/// `replace-macro-input`: the edits inside one macro call. The input of a macro is a token tree,
/// so this is the only free edit that can be on a statement: a macro call statement.
fn check_macro_input(context: &Context<'_, impl ExprOracle + ?Sized>, claim: &Claim) -> Outcome {
    let at = claim.at.as_ref().unwrap();
    let Some(node) = semilla_syntax::resolve_node(context.before, at) else {
        return Outcome::malformed(format!("no node at `{at}` before the step"));
    };
    if node.kind != "macro" {
        return Outcome::malformed(format!("`replace-macro-input` needs a macro call, not a `{}`", node.kind));
    }
    Outcome::new(ClaimStatus::Empty)
}

/// `rewrite-item`: a free edit of a whole item, with an optional new path. It explains every edit
/// of the item. The reviewer sees the old and the new item side by side.
fn check_rewrite(context: &Context<'_, impl ExprOracle + ?Sized>, claim: &Claim) -> Outcome {
    let at = claim.at.as_ref().unwrap();
    let new = claim.arg_str("new").map_or_else(|| at.item.clone(), |new| full_path(&at.item, new));
    if !context.before.items.contains_key(&at.item) {
        return Outcome::malformed(format!(
            "no item `{}` before the step{}",
            at.item,
            crate::name_hint(&at.item, context.before)
        ));
    }
    if !context.after.items.contains_key(&new) {
        return Outcome::malformed(format!("no item `{new}` after the step; `new` names the path after the rewrite"));
    }
    if claim.arg_str("note").is_none_or(|note| note.trim().len() < 10) {
        return Outcome::malformed("`rewrite-item` needs a `note` that says why the item is rewritten as a whole");
    }
    let mut outcome = Outcome::new(ClaimStatus::Empty);
    // With `new`, the name map pairs the old and the new item. Equal text means a pure move or
    // rename, which is an identity claim, not a rewrite.
    if new != at.item {
        outcome.hint = Some(format!(
            "`{}` has the same text at `{new}`: this is a move or a rename, not a rewrite. Remove the claim. Semilla derives the move or the rename.",
            at.item
        ));
    }
    outcome
}

/// An item and the local items that it calls, directly or indirectly (from the syntax calls).
#[must_use]
pub fn reach(calls: &BTreeMap<String, BTreeSet<String>>, item: &str) -> BTreeSet<String> {
    let mut seen = BTreeSet::from([item.to_string()]);
    let mut todo = vec![item.to_string()];
    while let Some(current) = todo.pop() {
        for next in calls.get(&current).into_iter().flatten() {
            if !next.starts_with("ext::") && seen.insert(next.clone()) {
                todo.push(next.clone());
            }
        }
    }
    seen
}

/// The explicit panic sites of one item: `unwrap`, `expect`, the panic macros, and indexing.
#[must_use]
pub fn item_panic_sites(item: &semilla_syntax::Item) -> Vec<String> {
    let mut sites = Vec::new();
    let Some(body) = &item.body else { return sites };
    let mut path = Vec::new();
    body.walk(&mut path, &mut |roles, node| {
        let attr = node.attr.as_deref().unwrap_or("");
        let site = match node.kind {
            "method_call" => matches!(attr, "unwrap" | "expect"),
            "macro" => semilla_core::names::panics(attr),
            "index" => true,
            _ => false,
        };
        if site {
            sites.push(format!("{}/{}", item.path, roles.join("/")));
        }
    });
    sites
}

/// The index sites of one item (`a[i]`): a part of [`item_panic_sites`] with its own name in
/// the text of `no-panic`.
fn item_index_sites(item: &semilla_syntax::Item) -> Vec<String> {
    let mut sites = Vec::new();
    let Some(body) = &item.body else { return sites };
    let mut path = Vec::new();
    body.walk(&mut path, &mut |roles, node| {
        if node.kind == "index" {
            sites.push(format!("{}/{}", item.path, roles.join("/")));
        }
    });
    sites
}

/// The answer of [`live_call`].
enum LiveCall {
    /// A block that the test can reach has a call path to the function.
    Found,
    /// The MIR has a call path, but not through the reachable blocks.
    Dead,
    /// The MIR has no call path.
    None,
    /// The MIR has no body of the test.
    NoTest,
}

/// Finds a call path from the test item `test` to the item `target` in the MIR (batch 5f, A2).
///
/// The walk starts at the body of the test in each target that has it. It follows the live
/// callees of each body: the calls in the blocks that the start block reaches after the constant
/// conditions fold. The driver puts the calls of a closure in the body that makes the closure.
/// A callee that is not in the same target is a function of another crate of the workspace.
fn live_call(facts: &BTreeMap<String, crate::ItemFacts>, test: &str, target: &str) -> LiveCall {
    // The body of an item: a body with no other body of the item above it (a nested function
    // has its own calls).
    let top = |item: &str, name: &str| {
        facts
            .get(item)
            .is_some_and(|f| !f.live.iter().any(|(other, _, _)| name.starts_with(&format!("{other}::"))))
    };
    let mut bodies: BTreeMap<(&str, &str), Vec<&[String]>> = BTreeMap::new();
    let mut items: BTreeMap<&str, &str> = BTreeMap::new();
    let mut targets: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for (item, found) in facts {
        for (name, target, live) in &found.live {
            bodies.entry((target.as_str(), name.as_str())).or_default().push(live.as_slice());
            targets.entry(name.as_str()).or_default().insert(target.as_str());
            if top(item, name) {
                items.insert(name.as_str(), item.as_str());
            }
        }
    }
    let Some(start) = facts.get(test) else { return LiveCall::NoTest };
    let mut todo: Vec<(&str, &str)> = start
        .live
        .iter()
        .filter(|(name, _, _)| top(test, name))
        .map(|(name, target, _)| (target.as_str(), name.as_str()))
        .collect();
    if todo.is_empty() {
        return LiveCall::NoTest;
    }
    let mut seen: BTreeSet<(&str, &str)> = BTreeSet::new();
    while let Some(at) = todo.pop() {
        if !seen.insert(at) {
            continue;
        }
        for callee in bodies.get(&at).into_iter().flatten().flat_map(|live| live.iter()) {
            if callee == target || items.get(callee.as_str()) == Some(&target) {
                return LiveCall::Found;
            }
            if bodies.contains_key(&(at.0, callee.as_str())) {
                todo.push((at.0, callee.as_str()));
            } else {
                todo.extend(targets.get(callee.as_str()).into_iter().flatten().map(|other| (*other, callee.as_str())));
            }
        }
    }
    // The call graph of the MIR with each call, also the calls in code that cannot run.
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    let mut todo = vec![test];
    while let Some(item) = todo.pop() {
        if !seen.insert(item) {
            continue;
        }
        if item == target {
            return LiveCall::Dead;
        }
        todo.extend(facts.get(item).into_iter().flat_map(|f| f.callees.iter().map(String::as_str)));
    }
    LiveCall::None
}

/// The end lists of each body pair.
type EndsOf<'a> = BTreeMap<(&'a str, &'a str), Vec<&'a BTreeMap<String, Vec<String>>>>;

/// True if each run of the test item `test` that gets to its end calls the item `target`
/// (batch 5w, part C). The driver gives the sure callees of each body: the calls on each path
/// from the start of the body to a normal return. The same rule holds at each level: the test
/// has a sure call to a local function, and that function has a sure call to the target.
///
/// A body name can exist in more than one target. A callee is sure only if each body with the
/// name has the call.
///
/// Batch 5y, A4: with `rule`, an end of the process that is not a panic is an end of the test
/// too (`std::process::exit`, a call with no return that is not panic code, a function that
/// can get to such a call). No such end can run before the sure call, at each level. With
/// `rule` true (a `#[should_panic]` test), a panic is an end too: no call and no assert can
/// run before the sure call. `cause` gets the first cause that stops a sure call.
fn sure_call(facts: &BTreeMap<String, crate::ItemFacts>, test: &str, target: &str, rule: Option<bool>, cause: &mut Option<String>) -> bool {
    let mut walk = Walk::new(facts, target, rule);
    let Some(start) = facts.get(test) else { return false };
    let starts: Vec<(&str, &str)> = start
        .sure
        .iter()
        .filter(|(name, _, _)| is_top(facts, test, name))
        .map(|(name, target, _)| (target.as_str(), name.as_str()))
        .collect();
    let sure = !starts.is_empty() && starts.into_iter().all(|at| walk.sure(at));
    *cause = walk.cause;
    sure
}

type Ends = BTreeMap<String, Vec<String>>;

/// True if the body `name` of the item `item` is not a body inside a different sure body of
/// the item.
fn is_top(facts: &BTreeMap<String, crate::ItemFacts>, item: &str, name: &str) -> bool {
    facts
        .get(item)
        .is_some_and(|f| !f.sure.iter().any(|(other, _, _)| name.starts_with(&format!("{other}::"))))
}

// The first end of the process that the function `name` can get to: the call and the
// function that has it.
fn can_end<'a>(named: &BTreeMap<&'a str, Vec<&'a Ends>>, name: &'a str, seen: &mut BTreeSet<&'a str>) -> Option<(String, String)> {
    if !seen.insert(name) {
        return None;
    }
    let maps = named.get(name)?;
    if let Some(end) = maps.iter().find_map(|map| map.get("ends").and_then(|list| list.first())) {
        return Some((end.clone(), name.to_string()));
    }
    maps.iter()
        .flat_map(|map| map.get("calls").into_iter().flatten())
        .find_map(|callee| can_end(named, callee, seen))
}
/// The walk of the sure calls from a test to its target.
struct Walk<'a> {
    bodies: BTreeMap<(&'a str, &'a str), Vec<&'a [String]>>,
    items: BTreeMap<&'a str, &'a str>,
    targets: BTreeMap<&'a str, BTreeSet<&'a str>>,
    target: &'a str,
    open: BTreeSet<(&'a str, &'a str)>,
    rule: Option<bool>,
    ends: EndsOf<'a>,
    named: BTreeMap<&'a str, Vec<&'a BTreeMap<String, Vec<String>>>>,
    cause: Option<String>,
}
impl<'a> Walk<'a> {
    /// The walk with the indexes of the sure call lists of `facts`.
    fn new(facts: &'a BTreeMap<String, crate::ItemFacts>, target: &'a str, rule: Option<bool>) -> Self {
        let mut ends: BTreeMap<(&str, &str), Vec<&Ends>> = BTreeMap::new();
        let mut named: BTreeMap<&str, Vec<&Ends>> = BTreeMap::new();
        for found in facts.values() {
            for ((name, target, _), map) in found.sure.iter().zip(&found.ends) {
                ends.entry((target.as_str(), name.as_str())).or_default().push(map);
                named.entry(name.as_str()).or_default().push(map);
            }
        }
        let mut bodies: BTreeMap<(&str, &str), Vec<&[String]>> = BTreeMap::new();
        let mut items: BTreeMap<&str, &str> = BTreeMap::new();
        let mut targets: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
        for (item, found) in facts {
            for (name, target, sure) in &found.sure {
                bodies.entry((target.as_str(), name.as_str())).or_default().push(sure.as_slice());
                targets.entry(name.as_str()).or_default().insert(target.as_str());
                if is_top(facts, item, name) {
                    items.insert(name.as_str(), item.as_str());
                }
            }
        }
        Walk {
            bodies,
            items,
            targets,
            target,
            open: BTreeSet::new(),
            rule,
            ends,
            named,
            cause: None,
        }
    }

    /// The cause, if the body `at` can end the run before its sure call of `callee`.
    fn early_end(&self, at: (&'a str, &'a str), callee: &'a str) -> Option<String> {
        let panic_end = self.rule?;
        let maps = self.ends.get(&at).cloned().unwrap_or_default();
        for map in &maps {
            for entry in map.get(&format!("before {callee}")).into_iter().flatten() {
                if let Some(end) = entry.strip_prefix("end ") {
                    return Some(format!("the test can end the process before the call: `{end}` in `{}`", at.1));
                }
                if entry != callee
                    && let Some((end, function)) = can_end(&self.named, entry, &mut BTreeSet::new())
                {
                    return Some(format!("the test can end the process before the call: `{end}` in `{function}`"));
                }
            }
        }
        if panic_end
            && (maps.is_empty()
                || !maps
                    .iter()
                    .all(|map| map.get("first").is_some_and(|list| list.iter().any(|name| name == callee))))
        {
            return Some(format!(
                "the test has `#[should_panic]`, and a panic can end the test before the call (`{}` has a call or a check before its call of `{callee}`)",
                at.1
            ));
        }
        None
    }

    fn sure(&mut self, at: (&'a str, &'a str)) -> bool {
        // A cycle of calls gives no proof.
        if !self.open.insert(at) {
            return false;
        }
        let lists = self.bodies.get(&at).cloned().unwrap_or_default();
        let callees: Vec<&'a str> = match lists.split_first() {
            Some((first, rest)) => first
                .iter()
                .filter(|callee| rest.iter().all(|list| list.contains(callee)))
                .map(String::as_str)
                .collect(),
            None => Vec::new(),
        };
        let mut found = false;
        for callee in callees {
            if callee == self.target || self.items.get(callee) == Some(&self.target) {
                found = true;
            } else if self.bodies.contains_key(&(at.0, callee)) {
                found = self.sure((at.0, callee));
            } else {
                // A function of a different target: each body with the name.
                let others: Vec<&'a str> = self.targets.get(callee).into_iter().flatten().copied().collect();
                found = !others.is_empty() && others.into_iter().all(|other| self.sure((other, callee)));
            }
            if found {
                // 5y, A4: the call is sure only if no end of the run is before it.
                match self.early_end(at, callee) {
                    Some(problem) => {
                        self.cause.get_or_insert(problem);
                        found = false;
                    }
                    None => break,
                }
            }
        }
        self.open.remove(&at);
        found
    }
}

/// The paths of a printed function name that `calls-only` compares: the type and the trait of
/// `<T as Trait>::f`, or the path of the function.
fn calls_heads(printed: &str) -> Vec<&str> {
    match printed.strip_prefix('<').and_then(|rest| rest.split_once(" as ")) {
        Some((ty, rest)) => [
            crate::scope::path_tokens(ty).first().copied(),
            crate::scope::path_tokens(rest).first().copied(),
        ]
        .into_iter()
        .flatten()
        .filter(|token| token.contains("::"))
        .collect(),
        None => crate::scope::path_tokens(printed).first().copied().into_iter().collect(),
    }
}

/// True when each compared path of `printed` is below an entry of `calls`.
fn calls_allow(entries: &[String], printed: &str) -> bool {
    let heads = calls_heads(printed);
    !heads.is_empty() && heads.iter().all(|head| entries.iter().any(|entry| crate::scope::has_prefix(head, entry)))
}

/// The module path of a path. A type or a trait loses its name: `std::fs::File` gives `std::fs`.
/// A function also loses its name first: `std::fs::File::open` and `std::fs::write` give
/// `std::fs`. The crate always stays.
fn module_path(path: &str, function: bool) -> String {
    let mut segments: Vec<&str> = path.split("::").collect();
    if function && segments.len() > 1 && segments.last().is_some_and(|last| !last.starts_with(|c: char| c.is_uppercase())) {
        segments.pop();
    }
    while segments.len() > 1 && segments.last().is_some_and(|last| last.starts_with(|c: char| c.is_uppercase())) {
        segments.pop();
    }
    segments.join("::")
}

/// The entries of `calls` that cover one external call: the shortest module path of each
/// compared path. `<std::fs::File as std::io::Write>::write_all` gives `std::fs` and `std::io`.
/// The result is empty when the printed name has no path to compare.
fn calls_entries(printed: &str) -> Vec<String> {
    let trait_form = printed.starts_with('<');
    calls_heads(printed)
        .into_iter()
        .map(|head| {
            // `std::f64::<impl f64>::sqrt`: the path before the impl block is a module.
            let module = !trait_form && printed.strip_prefix(head).is_some_and(|rest| rest.starts_with("::<impl"));
            if module { head.to_string() } else { module_path(head, !trait_form) }
        })
        .collect()
}

/// True for a call to a function of the standard library that panics.
fn is_panic_call(path: &str) -> bool {
    [
        "core::panicking::",
        "std::panicking::",
        "std::rt::panic",
        "std::rt::begin_panic",
        "core::panic::",
        "std::process::abort",
        "core::intrinsics::abort",
    ]
    .iter()
    .any(|prefix| path.starts_with(prefix))
}

#[cfg(test)]
mod tests89 {
    use super::LineTables;

    /// The place of an offset by a scan of the text before it (the rule before R89.3-1).
    fn scan(text: &str, offset: usize) -> Option<(usize, usize)> {
        let before = text.get(..offset)?;
        Some((before.matches('\n').count() + 1, before.rsplit('\n').next().unwrap_or("").chars().count()))
    }

    /// [R89.3-1] The line table gives the place of the scan for each offset of a text, also at
    /// the start of a line, at the end, and after a character of more than one byte.
    // rule+ R89.3-1
    #[test]
    fn the_line_table_gives_the_place_of_the_scan() {
        let text = "fn a() {}\n\n  // é ü\nfn b() -> u8 {\n    1\n}\n";
        let mut tables = LineTables::default();
        for offset in 0..=text.len() {
            assert_eq!(tables.place("src/lib.rs", text, offset), scan(text, offset), "offset {offset}");
        }
    }

    /// [R89.3-1] The negative case: an offset in a character or after the end has no place,
    /// and the table of one file does not serve a different file.
    // rule- R89.3-1
    #[test]
    fn an_offset_that_is_not_a_boundary_has_no_place() {
        let text = "// é\nfn a() {}\n";
        let mut tables = LineTables::default();
        assert_eq!(tables.place("src/lib.rs", text, 4), None);
        assert_eq!(tables.place("src/lib.rs", text, text.len() + 1), None);
        let other = "\n\n\nfn b() {}\n";
        assert_eq!(tables.place("src/other.rs", other, 5), scan(other, 5));
        assert_eq!(tables.place("src/lib.rs", text, 7), scan(text, 7));
    }
}
