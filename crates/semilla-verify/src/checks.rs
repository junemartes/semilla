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
use std::fmt::Write as _;

use semilla_core::ops::{self, OpKind, OpLevel};
use semilla_core::report::Effect;
use semilla_core::{Anchor, Category, Claim, ClaimStatus, Segment, Step};
use semilla_syntax::{Edit, EditKind, Node, Renames, Resolved, Workspace};

use crate::{BodyComparison, BodyStatus, ExprOracle};

/// The data that all checkers share.
pub struct Context<'a> {
    pub step: &'a Step,
    pub before: &'a Workspace,
    pub after: &'a Workspace,
    pub edits: &'a [Edit],
    pub bodies: &'a BodyIndex,
    pub exprs: &'a dyn ExprOracle,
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
    /// The indexes of the edits that the claim explains.
    pub explains: Vec<usize>,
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
            explains: Vec::new(),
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

    fn verified(proof: &str, explains: Vec<usize>) -> Outcome {
        let mut outcome = Outcome::new(ClaimStatus::Verified { proof: proof.to_string() });
        outcome.explains = explains;
        outcome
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

    /// The item paths of the bodies with a cause in `stopped`.
    pub fn stopped_items(&self) -> impl Iterator<Item = &String> {
        self.stopped.keys().filter(|name| self.by_item.contains_key(*name))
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

/// Adds the `impl` blocks of each renamed type or trait to the rename map (design 37.2): a
/// block whose owner has the old name, when the block is not there after the step and one
/// block with the new name is. The members of the block follow it. The diff then compares the
/// two blocks as one impl: a changed header is a declaration edit, and an edit in a member
/// stays an edit. If two blocks or more fit, the function makes no pair and gives a note.
pub fn renamed_impls(step: &Step, before: &Workspace, after: &Workspace, renames: &mut Renames) -> Vec<String> {
    use semilla_syntax::ItemKind;
    let twin = |tail: &str| -> Option<usize> {
        tail.rsplit_once('#')
            .filter(|(_, number)| !number.is_empty() && number.chars().all(|c| c.is_ascii_digit()))
            .map(|(owner, _)| owner.len())
    };
    let mut notes = Vec::new();
    for claim in step.claims.iter().filter(|claim| matches!(claim.op.as_str(), "rename" | "move-item")) {
        let Some((at, to)) = claim.at.as_ref().zip(claim.arg_str("to")) else {
            continue;
        };
        let new_path = full_path(&at.item, to);
        let (old_name, new_name) = (last_segment(&at.item), last_segment(&new_path));
        let is_type = before
            .items
            .get(&at.item)
            .is_some_and(|item| matches!(item.kind, ItemKind::Struct | ItemKind::Enum | ItemKind::Type | ItemKind::Trait));
        if !is_type || old_name == new_name {
            continue;
        }
        let (old_module, new_module) = (parent(&at.item), parent(&new_path));
        let blocks: Vec<&semilla_syntax::Item> = before
            .items
            .values()
            .filter(|item| item.kind == ItemKind::Impl && !renames.items.contains_key(&item.path) && !after.items.contains_key(&item.path))
            .collect();
        for item in blocks {
            let Some((module, tail)) = item.path.rsplit_once("::impl ") else {
                continue;
            };
            let owner = &tail[..twin(tail).unwrap_or(tail.len())];
            let new_owner = replace_word(owner, old_name, new_name);
            if new_owner == owner {
                continue;
            }
            let target_module = if module == old_module { new_module } else { module };
            let target = format!("{target_module}::impl {new_owner}");
            let fits: Vec<&String> = after
                .items
                .iter()
                .filter(|(path, found)| {
                    found.kind == ItemKind::Impl
                        && !before.items.contains_key(*path)
                        && path.strip_prefix(&target).is_some_and(|rest| rest.is_empty() || twin(rest) == Some(0))
                })
                .map(|(path, _)| path)
                .collect();
            if fits.is_empty() {
                continue;
            }
            if fits.len() > 1 || twin(tail).is_some() {
                let note = format!(
                    "Semilla does not pair the impl blocks `impl {owner}` and `impl {new_owner}` of the renamed `{old_name}`: two blocks or more fit. Each block shows as removed or added."
                );
                if !notes.contains(&note) {
                    notes.push(note);
                }
                continue;
            }
            renames.items.insert(item.path.clone(), target.clone());
            let members = format!("{module}::{owner}::");
            for path in before.items.keys().filter(|path| path.starts_with(&members)) {
                renames
                    .items
                    .entry(path.clone())
                    .or_insert_with(|| format!("{target_module}::{new_owner}::{}", &path[members.len()..]));
            }
        }
    }
    notes
}

/// Replaces each whole identifier `old` in `text` with `new`.
fn replace_word(text: &str, old: &str, new: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut word = String::new();
    for c in text.chars().chain([' ']) {
        if c.is_alphanumeric() || c == '_' {
            word.push(c);
        } else {
            out.push_str(if word == old { new } else { &word });
            word.clear();
            out.push(c);
        }
    }
    out.pop();
    out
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
    // the item path (design 56.1).
    let compiled_names = |map: BTreeMap<String, String>| -> BTreeMap<String, String> {
        map.into_iter()
            .map(|(old, new)| (semilla_syntax::load::compiled_path(&old), semilla_syntax::load::compiled_path(&new)))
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
            // A module gives no body: its items have their own entries.
            .filter(|(_, item)| item.kind != semilla_syntax::ItemKind::Mod)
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

/// The path without the twin suffix (`demo::impl Foo#1` gives `demo::impl Foo`).
fn without_twin(path: &str) -> &str {
    match path.rsplit_once('#') {
        Some((base, index)) if !index.is_empty() && index.chars().all(|c| c.is_ascii_digit()) && !base.ends_with("::use") => base,
        _ => path,
    }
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
pub fn check(context: &Context, claim: &Claim) -> Outcome {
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
        "add-item" => check_item_edit(context, claim, EditKind::ItemAdded, true),
        "remove-item" => check_item_edit(context, claim, EditKind::ItemRemoved, false),
        "change-signature" => check_signature(context, claim),
        "edit-doc" => check_attribute(context, claim, &[EditKind::Docs]),
        "extract-function" | "inline-function" => check_across(context, claim),
        // The compound ops first: `add-arm`, `add-else`, and `add-else-if` are not new statements.
        "remove-if" => check_remove_if(context, claim),
        "add-else" | "add-else-if" | "remove-else" | "add-arm" | "remove-arm" | "move-arm" | "change-loop-kind" => check_compound(context, claim),
        name if name.starts_with("add-") && info.level == OpLevel::Statement => check_add_statement(context, claim),
        "delete-statement" => check_statement_edit(context, claim, EditKind::Deleted),
        "move-statement" => check_move_statement(context, claim),
        "wrap-statements" => check_wrap(context, claim, true),
        "unwrap-statements" => check_wrap(context, claim, false),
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
        | "question-mark" => check_neutral_region(context, claim),
        "change-literal" => check_expression(context, claim, |b, a| b.node_before == Some("lit") && a.node_after == Some("lit")),
        "change-path" => check_expression(context, claim, |b, a| b.node_before == Some("path") && a.node_after == Some("path")),
        "change-operator" => check_operator(context, claim),
        "change-condition" => check_condition(context, claim),
        "negate" => check_expression(context, claim, |edit, _| {
            let (old, new) = (edit.text_before.as_deref().unwrap_or(""), edit.text_after.as_deref().unwrap_or(""));
            new.starts_with('!') && strip_paren(new.trim_start_matches('!').trim()) == strip_paren(old)
                || old.starts_with('!') && strip_paren(old.trim_start_matches('!').trim()) == strip_paren(new)
        }),
        "swap-operands" => check_swap(context, claim),
        "wrap-expression" | "chain-method" | "add-clone" => check_wrap_expression(context, claim, true),
        "unwrap-expression" => check_wrap_expression(context, claim, false),
        "add-argument" | "remove-argument" => check_argument(context, claim),
        "rewrite-pattern" => crate::pattern::check(context, claim),
        "replace-expression" | "replace-pattern" | "replace-type" => check_free(context, claim),
        "replace-macro-input" => check_macro_input(context, claim),
        "add-alternative" => check_expression(context, claim, |edit, _| {
            edit.node_before == Some("pattern")
                && alternatives_added(edit.text_before.as_deref().unwrap_or(""), edit.text_after.as_deref().unwrap_or(""))
        }),
        "remove-alternative" => check_expression(context, claim, |edit, _| {
            edit.node_before == Some("pattern")
                && alternatives_added(edit.text_after.as_deref().unwrap_or(""), edit.text_before.as_deref().unwrap_or(""))
        }),
        other => Outcome::malformed(format!("the verifier has no checker for `{other}`")),
    };

    if outcome.category.is_none() {
        // Design 42: each op that is not a property has a fixed category.
        outcome.category = info.category;
    }
    outcome
}

fn texts(context: &Context, indexes: &[usize], mut outcome: Outcome) -> Outcome {
    if let Some(&first) = indexes.first() {
        let edit = &context.edits[first];
        // The source text is for the reviewer; the token text is the fallback.
        outcome.before = edit.source_before.clone().or_else(|| edit.text_before.clone());
        outcome.after = edit.source_after.clone().or_else(|| edit.text_after.clone());
    }
    outcome
}

/// The edits whose "before" anchor (or "after" anchor, when `after` is true) is inside `region`.
fn edits_inside(context: &Context, region: &Anchor, use_after: bool) -> Vec<usize> {
    context
        .edits
        .iter()
        .enumerate()
        .filter(|(_, edit)| {
            let anchor = if use_after {
                edit.after.as_ref().or(edit.before.as_ref())
            } else {
                edit.before.as_ref().or(edit.after.as_ref())
            };
            anchor.is_some_and(|anchor| region.contains(anchor))
        })
        .map(|(index, _)| index)
        .collect()
}

/// The names that the private `use` lines of a module import (batch 6a, B1): the name, the
/// full path of the target, and the glob mark. `None` if a line does not parse.
///
/// - Only a private `use` line with no attribute counts. Each other line keeps its own fact.
/// - `crate`, `self`, and `super` at the start of a path become the full path.
/// - With `renames`, a path of an old item (or a path in it) becomes the path of the new item.
pub(crate) fn module_imports(workspace: &Workspace, module: &str, renames: Option<&Renames>) -> Option<BTreeSet<(String, String, bool)>> {
    let mut out = BTreeSet::new();
    for item in workspace
        .items
        .values()
        .filter(|item| item.kind == semilla_syntax::ItemKind::Use && parent(&item.path) == module && item.vis.is_empty() && item.attrs.is_empty())
    {
        for (name, mut target, glob) in use_line_names(workspace, item)? {
            if let Some(renames) = renames {
                let moved = renames
                    .items
                    .iter()
                    .filter(|(old, new)| old != new)
                    .find(|(old, _)| target == **old || target.strip_prefix(old.as_str()).is_some_and(|tail| tail.starts_with("::")));
                if let Some((old, new)) = moved {
                    target = format!("{new}{}", &target[old.len()..]);
                }
            }
            out.insert((name, target, glob));
        }
    }
    Some(out)
}

/// The names that one `use` line gives (batch 6a, A4 and B1): the name (`*` for a glob), the
/// full path of the target, and the glob mark. `None` if the line does not parse.
///
/// - `crate`, `self`, and `super` at the start of a path become the full path.
/// - A path that starts with an item of the module of the line gets the path of the module.
/// - Each other path stays as it is in the text (a different crate).
pub(crate) fn use_line_names(workspace: &Workspace, item: &semilla_syntax::Item) -> Option<Vec<(String, String, bool)>> {
    let module = parent(&item.path);
    let parsed = semilla_syntax::rs::parse_use(&item.signature).or_else(|| semilla_syntax::rs::parse_use(&item.source))?;
    let mut leaves = Vec::new();
    crate::use_leaves(&parsed.tree, &[], &mut leaves);
    let mut out = Vec::new();
    for (segments, alias, glob) in leaves {
        let mut base: Vec<&str> = Vec::new();
        let mut rest = segments.as_slice();
        match rest.first().map(String::as_str) {
            Some("crate") => {
                base.push(module.split("::").next().unwrap_or(module));
                rest = &rest[1..];
            }
            Some("self" | "super") => {
                base = module.split("::").collect();
                if rest[0] == "self" {
                    rest = &rest[1..];
                }
                while rest.first().is_some_and(|segment| segment == "super") {
                    base.pop()?;
                    rest = &rest[1..];
                }
            }
            Some(first) if !parsed.leading_colon && workspace.items.contains_key(&format!("{module}::{first}")) => {
                base = module.split("::").collect();
            }
            _ => {}
        }
        let target = base.iter().copied().chain(rest.iter().map(String::as_str)).collect::<Vec<_>>().join("::");
        let name = if glob {
            "*".to_string()
        } else {
            alias.unwrap_or_else(|| segments.last().cloned().unwrap_or_default())
        };
        out.push((name, target, glob));
    }
    Some(out)
}

/// The owner of an item path: the path with no last name (`a::T.f` gives `a::T`).
fn owner_path(path: &str) -> &str {
    let owner = &path[..path.len() - last_segment(path).len()];
    owner.strip_suffix("::").or_else(|| owner.strip_suffix('.')).unwrap_or(owner)
}

/// The target of a `use` name after the item map of the step (old path → new path).
fn mapped_target(target: String, renames: Option<&Renames>) -> String {
    let Some(renames) = renames else { return target };
    let moved = renames
        .items
        .iter()
        .filter(|(old, new)| old != new)
        .find(|(old, _)| target == **old || target.strip_prefix(old.as_str()).is_some_and(|tail| tail.starts_with("::")));
    match moved {
        Some((old, new)) => format!("{new}{}", &target[old.len()..]),
        None => target,
    }
}

/// The item that a name gives in the scope of a module: an item of the module, or the target of
/// a private `use` line. With `renames`, the result is the path after the item map of the step.
fn scope_target(workspace: &Workspace, module: &str, name: &str, renames: Option<&Renames>) -> Option<String> {
    let local = format!("{module}::{name}");
    if workspace.items.contains_key(&local) {
        return Some(mapped_target(local, renames));
    }
    module_imports(workspace, module, renames)?
        .into_iter()
        .find(|(import, _, glob)| !glob && import == name)
        .map(|(_, target, _)| target)
}

/// Design 50: the private `use` lines of a module follow the name map of the step. This is true
/// if each name of the module points to the same item after the map:
///
/// - the old imports, after the map, are the new imports, or
/// - an import is gone because its item is now an item of the module, or
/// - an import is new because its item was an item of the module and the map moves it, or
/// - an import is new because an item that the map moves into the module uses the name, and the
///   name gave the same item in the old module of that item, or
/// - an import is gone because an item that the map moves out of the module used the name, and
///   the name gives the same item in the new module of that item.
///
/// A `use` line is a forced edit if each of its names follows the map and the map is the cause
/// of the edit ([`ImportMap::forced`]). A glob import with a difference does not follow the map.
/// A line that does not parse gives `None`.
fn imports_follow_map(context: &Context, module: &str) -> Option<ImportMap> {
    // The module can have a new path after the step (a rename of the module).
    let before_module = context
        .renames
        .items
        .iter()
        .find(|(_, new)| new.as_str() == module)
        .map_or(module, |(old, _)| old.as_str());
    let (old, new) = (
        module_imports(context.before, before_module, Some(context.renames))?,
        module_imports(context.after, module, None)?,
    );
    let uses =
        |workspace: &Workspace, item: &str, name: &str| workspace.items.get(item).is_some_and(|item| path_tokens(&item.source).contains(&name));
    // The items that the map moves to a different module (an item, or an `impl` block that
    // moves with its type), with the old module and the new module.
    let moves: Vec<(&String, &String, &str, &str)> = context
        .renames
        .items
        .iter()
        .filter_map(|(from, to)| {
            let (old_module, new_module) = (
                crate::identity::module_of(from, context.before)?,
                crate::identity::module_of(to, context.after)?,
            );
            (old_module != new_module).then_some((from, to, old_module, new_module))
        })
        .collect();
    let with_item_in = |name: &str, target: &String| {
        moves.iter().any(|(_, to, old_module, new_module)| {
            *new_module == module
                && *old_module != before_module
                && uses(context.after, to, name)
                && scope_target(context.before, old_module, name, Some(context.renames)).as_ref() == Some(target)
        })
    };
    let with_item_out = |name: &str, target: &String| {
        moves.iter().any(|(from, _, old_module, new_module)| {
            *old_module == before_module
                && *new_module != module
                && uses(context.before, from, name)
                && scope_target(context.after, new_module, name, None).as_ref() == Some(target)
        })
    };
    let gone = |(name, target, glob): &(String, String, bool)| {
        !glob && ((*target == format!("{module}::{name}") && context.after.items.contains_key(target)) || with_item_out(name, target))
    };
    let come = |(name, target, glob): &(String, String, bool)| {
        !glob && (context.renames.items.get(&format!("{before_module}::{name}")) == Some(target) || with_item_in(name, target))
    };
    let raw = module_imports(context.before, before_module, None)?;
    let (gone, come): (ImportNames, ImportNames) = (
        old.difference(&new).filter(|entry| gone(entry)).cloned().collect(),
        new.difference(&old).filter(|entry| come(entry)).cloned().collect(),
    );
    // The names of the lines that the map touches. The map touches an old line if it changes a
    // target of the line, or if it explains a name that is gone. It touches a new line if the
    // line has a target that the map gives, or a new name that the map explains.
    let lines = |workspace: &Workspace, module: &str, renames: Option<&Renames>| -> Vec<ImportNames> {
        let items = workspace.items.values().filter(|item| {
            item.kind == semilla_syntax::ItemKind::Use && parent(&item.path) == module && item.vis.is_empty() && item.attrs.is_empty()
        });
        items
            .filter_map(|item| {
                Some(
                    use_line_names(workspace, item)?
                        .into_iter()
                        .map(|(name, target, glob)| (name, mapped_target(target, renames), glob))
                        .collect(),
                )
            })
            .collect()
    };
    let mut map = ImportMap {
        old_names: old
            .iter()
            .filter(|entry| new.contains(*entry) || gone.contains(*entry))
            .cloned()
            .collect(),
        new_names: new
            .iter()
            .filter(|entry| old.contains(*entry) || come.contains(*entry))
            .cloned()
            .collect(),
        raw,
        old,
        gone,
        come,
        old_touched: ImportNames::new(),
        new_touched: ImportNames::new(),
    };
    let old_touched: ImportNames = lines(context.before, before_module, Some(context.renames))
        .into_iter()
        .filter(|line| map.touches_old(line))
        .flatten()
        .collect();
    let new_touched: ImportNames = lines(context.after, module, None)
        .into_iter()
        .filter(|line| map.touches_new(line))
        .flatten()
        .collect();
    (map.old_touched, map.new_touched) = (old_touched, new_touched);
    Some(map)
}

/// The private `use` lines of one module under the name map of the step (design 50).
struct ImportMap {
    /// The old names with no map.
    raw: ImportNames,
    /// The old names after the map.
    old: ImportNames,
    /// The old names (after the map) and the new names that follow the map.
    old_names: ImportNames,
    new_names: ImportNames,
    /// The names that are gone or new, and that the map explains.
    gone: ImportNames,
    come: ImportNames,
    /// The names of the old lines and of the new lines that the map touches.
    old_touched: ImportNames,
    new_touched: ImportNames,
}

impl ImportMap {
    fn touches_old(&self, line: &ImportNames) -> bool {
        line.iter().any(|entry| !self.raw.contains(entry) || self.gone.contains(entry))
    }

    fn touches_new(&self, line: &ImportNames) -> bool {
        line.iter()
            .any(|entry| self.come.contains(entry) || (self.old.contains(entry) && !self.raw.contains(entry)))
    }

    /// The edit of a `use` line is a forced edit of the map: each name of its old line (after
    /// the map) and each name of its new line follows the map, and the map is the cause. The
    /// map is the cause if it touches a line of the edit, or if a name of the edit comes from
    /// a line that the map touches, or goes to one (a line that splits or joins).
    fn forced(&self, old: Option<&ImportNames>, new: Option<&ImportNames>) -> bool {
        let follows = old.is_none_or(|line| line.is_subset(&self.old_names)) && new.is_none_or(|line| line.is_subset(&self.new_names));
        let cause = old.is_some_and(|line| self.touches_old(line) || !line.is_disjoint(&self.new_touched))
            || new.is_some_and(|line| self.touches_new(line) || !line.is_disjoint(&self.old_touched));
        follows && cause
    }
}

/// The names of the private `use` lines of a module: the name, the target, and the glob mark.
type ImportNames = BTreeSet<(String, String, bool)>;

/// One side of a path edit for [`forced_path`]: the name and the owner of the item of the
/// pair, and the module of the edit.
struct PathSide<'a> {
    name: &'a str,
    owner: &'a str,
    module: Option<String>,
    workspace: &'a Workspace,
    /// The item of the pair on this side, and the item of the edit.
    target: &'a str,
    item: Option<&'a str>,
    /// The name of the pair is free (design 51, rule R2).
    free: &'a dyn Fn() -> bool,
}

impl PathSide<'_> {
    /// The qualifier of a path (the segments before the name) names the owner of the item.
    /// An empty qualifier names the item through the scope: the name must resolve to the item
    /// of the pair (design 51). A name that the tree cannot resolve is a site by name: it
    /// names the item only if the name is free (rule R2).
    fn names_owner(&self, qualifier: &[&str]) -> bool {
        if qualifier.is_empty() {
            return match self
                .item
                .and_then(|item| crate::sites::bare_name(self.workspace, item, self.name, self.target))
            {
                Some(found) => found,
                None => (self.free)(),
            };
        }
        // A first name from a `use` line in a block of the body (design 52.3).
        if let Some(found) = self.item.and_then(|item| crate::sites::block_path(self.workspace, item, qualifier)) {
            return found.as_deref() == Some(self.owner);
        }
        let owner: Vec<&str> = self.owner.split("::").collect();
        let resolved = self.module.as_deref().and_then(|module| {
            let (first, mut rest) = qualifier.split_first()?;
            let mut base = match *first {
                "crate" => module.split("::").next()?.to_string(),
                "self" => module.to_string(),
                "super" => parent(module).to_string(),
                "Self" => return None,
                name if self.workspace.crates.iter().any(|krate| krate.name == name)
                    && !self.workspace.items.contains_key(&format!("{module}::{name}")) =>
                {
                    name.to_string()
                }
                name => crate::identity::target_in(module, name, self.workspace, 8)?,
            };
            while let Some((segment, tail)) = rest.split_first() {
                base = if *segment == "super" {
                    parent(&base).to_string()
                } else {
                    format!("{base}::{segment}")
                };
                rest = tail;
            }
            Some(base)
        });
        if let Some(path) = resolved {
            path == self.owner
        } else {
            // No clear target (a type parameter, a glob import, a different crate): the text
            // of the qualifier must be the end of the owner path.
            let plain: Vec<&str> = qualifier
                .iter()
                .copied()
                .skip_while(|segment| matches!(*segment, "crate" | "self" | "super"))
                .collect();
            !plain.is_empty() && owner.ends_with(&plain)
        }
    }
}

/// The words and the marks of a path text. `::` is one mark. Spaces give no token.
fn path_tokens(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        let len = if c.is_whitespace() {
            rest = &rest[c.len_utf8()..];
            continue;
        } else if c.is_alphanumeric() || c == '_' {
            rest.find(|c: char| !(c.is_alphanumeric() || c == '_')).unwrap_or(rest.len())
        } else if rest.starts_with("::") {
            2
        } else {
            c.len_utf8()
        };
        out.push(&rest[..len]);
        rest = &rest[len..];
    }
    out
}

/// Design 50: a path edit is a forced edit of the pair (old item → new item) only if the old
/// text is equal to the new text after the name map. The path names the item of the pair on
/// each side: the name, with a qualifier that names the owner of the item. Each other part of
/// the path is equal on the two sides. So `Fault::Low` → `Problem::High` is not a forced edit
/// of `Fault` → `Problem`, and `other::over` → `util::over` is not a forced edit of
/// `cart::over` → `util::over`.
fn forced_path(before: &str, after: &str, old: &PathSide, new: &PathSide) -> bool {
    let (b, a) = (path_tokens(before), path_tokens(after));
    let word = |token: &str| token.chars().next().is_some_and(|c| c.is_alphanumeric() || c == '_');
    // The start of the qualifier of the name at `at`: the chain of `segment ::` before it.
    let start = |tokens: &[&str], at: usize| {
        let mut start = at;
        while start >= 2 && tokens[start - 1] == "::" && word(tokens[start - 2]) {
            start -= 2;
        }
        start
    };
    for i in (0..b.len()).filter(|&i| b[i] == old.name) {
        for j in (0..a.len()).filter(|&j| a[j] == new.name) {
            let (sb, sa) = (start(&b, i), start(&a, j));
            if b[i + 1..] != a[j + 1..] || b[..sb] != a[..sa] {
                continue;
            }
            let segments = |tokens: &[&str]| -> Vec<String> {
                tokens
                    .iter()
                    .filter(|token| **token != "::")
                    .map(std::string::ToString::to_string)
                    .collect()
            };
            let (qb, qa) = (segments(&b[sb..i]), segments(&a[sa..j]));
            let (qb, qa): (Vec<&str>, Vec<&str>) = (qb.iter().map(String::as_str).collect(), qa.iter().map(String::as_str).collect());
            if old.names_owner(&qb) && new.names_owner(&qa) {
                return true;
            }
        }
    }
    false
}

fn check_rename(context: &Context, claim: &Claim) -> Outcome {
    let at = claim.at.as_ref().unwrap();
    let to = full_path(&at.item, claim.arg_str("to").unwrap());
    if !context.before.items.contains_key(&at.item) {
        return Outcome::malformed(format!("`{}` does not exist before the step", at.item));
    }
    if !context.after.items.contains_key(&to) {
        return Outcome::malformed(format!("`{to}` does not exist after the step"));
    }
    // The diff applied the rename first. The claim also explains the forced edits of the pair:
    // a path that names the item, and a private `use` line. Design 50: the claim explains an
    // edit only if the old text is equal to the new text after the name map (old path → new
    // path). Each other edit keeps its own fact, with the full old text and the full new text.
    // This rule uses no MIR. A `pub use` line is API, so it needs its own fact.
    let (old_name, new_name) = (last_segment(&at.item), last_segment(&to));
    let (old_owner, new_owner) = (owner_path(&at.item), owner_path(&to));
    // The private `use` lines of a module are forced edits if the module imports the same
    // names after the step. The old paths go through the map of the step (batch 6a, B1). So a
    // `use` line can change, split, or join.
    let mut import_modules: BTreeMap<&str, Option<ImportMap>> = BTreeMap::new();
    let explains: Vec<usize> = context
        .edits
        .iter()
        .enumerate()
        .filter(|(_, edit)| {
            let is_use = edit.attr_before.as_deref() == Some("use") || edit.attr_after.as_deref() == Some("use");
            let is_path = edit.kind == EditKind::Replaced && edit.node_before == Some("path") && edit.node_after == Some("path");
            if is_use {
                let private = |anchor: &Option<Anchor>, ws: &Workspace| {
                    anchor
                        .as_ref()
                        .is_none_or(|a| ws.items.get(&a.item).is_some_and(|item| item.vis.is_empty()))
                };
                if !private(&edit.before, context.before) || !private(&edit.after, context.after) {
                    return false;
                }
                // One line: the names of the old line, after the map, are the names of the new line.
                let line = |anchor: &Option<Anchor>, ws: &Workspace, renames: Option<&Renames>| {
                    let item = anchor.as_ref().and_then(|a| ws.items.get(&a.item))?;
                    let names: BTreeSet<(String, String, bool)> = use_line_names(ws, item)?
                        .into_iter()
                        .map(|(name, target, glob)| (name, mapped_target(target, renames), glob))
                        .collect();
                    Some((item.attrs.clone(), names))
                };
                let (old, new) = (
                    line(&edit.before, context.before, Some(context.renames)),
                    line(&edit.after, context.after, None),
                );
                // The map must change a target of the old line. Else the edit is not an effect
                // of the map (for example a new order of the names), and it keeps its fact.
                if old.is_some() && old == new && old != line(&edit.before, context.before, None) {
                    return true;
                }
                let plain = |anchor: &Option<Anchor>, ws: &Workspace| {
                    anchor
                        .as_ref()
                        .is_none_or(|a| ws.items.get(&a.item).is_some_and(|item| item.attrs.is_empty()))
                };
                let Some(module) = edit.item().map(parent) else { return false };
                if !plain(&edit.before, context.before) || !plain(&edit.after, context.after) {
                    return false;
                }
                // The module: each name of the old line and each name of the new line follows
                // the map. Each other line keeps its own fact.
                let Some(map) = import_modules.entry(module).or_insert_with(|| imports_follow_map(context, module)) else {
                    return false;
                };
                // A side of the edit with a line that does not parse is not a forced edit.
                if old.is_none() != edit.before.is_none() || new.is_none() != edit.after.is_none() {
                    return false;
                }
                map.forced(old.as_ref().map(|(_, names)| names), new.as_ref().map(|(_, names)| names))
            } else if is_path {
                fn item(anchor: Option<&Anchor>) -> Option<&str> {
                    anchor.map(|a| a.item.as_str())
                }
                let (Some(before), Some(after)) = (edit.text_before.as_deref(), edit.text_after.as_deref()) else {
                    return false;
                };
                let module = |anchor: &Option<Anchor>, ws: &Workspace| {
                    anchor.as_ref().and_then(|a| crate::identity::module_of(&a.item, ws).map(str::to_string))
                };
                let free = || crate::sites::path_name_free(context.before, context.after, &at.item, &to);
                let old_side = PathSide {
                    name: old_name,
                    owner: old_owner,
                    module: module(&edit.before, context.before),
                    workspace: context.before,
                    target: &at.item,
                    item: item(edit.before.as_ref()),
                    free: &free,
                };
                let new_side = PathSide {
                    name: new_name,
                    owner: new_owner,
                    module: module(&edit.after, context.after),
                    workspace: context.after,
                    target: &to,
                    item: item(edit.after.as_ref()),
                    free: &free,
                };
                forced_path(before, after, &old_side, &new_side)
            } else {
                false
            }
        })
        .map(|(index, _)| index)
        .collect();
    let mut outcome = Outcome::verified("N1", explains);
    outcome.self_evident = true;
    outcome.before = Some(at.item.clone());
    outcome.after = Some(to.clone());
    // The compare of the whole workspace decides the result (design 35). The step check makes it.
    outcome.category = Some(Category::Rename);
    outcome
}

fn check_rename_local(context: &Context, claim: &Claim) -> Outcome {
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
    let mut outcome = Outcome::verified("N0", Vec::new());
    outcome.self_evident = true;
    outcome.before = Some(old);
    outcome.after = Some(to.to_string());
    outcome
}

fn check_item_edit(context: &Context, claim: &Claim, kind: EditKind, added: bool) -> Outcome {
    let at = claim.at.as_ref().unwrap();
    let explains: Vec<usize> = context
        .edits
        .iter()
        .enumerate()
        .filter(|(_, edit)| {
            let item = if added { edit.after.as_ref() } else { edit.before.as_ref() };
            let own = edit.kind == kind && item.is_some_and(|item| item.item == at.item || is_child(&item.item, &at.item));
            // A new or removed trait method changes the member list of its trait.
            let trait_members = edit.kind == EditKind::Members
                && edit.attr_before.as_deref() == Some("trait")
                && edit.anchor().is_some_and(|anchor| anchor.item == parent(&at.item));
            // A new method changes the member list of its impl.
            own || trait_members || is_owner_members(edit, &at.item)
        })
        .map(|(index, _)| index)
        .collect();
    if explains.is_empty() {
        return Outcome::new(ClaimStatus::Empty);
    }
    // The text of the item itself comes first, before the member list of its impl.
    let mut ordered = explains.clone();
    ordered.sort_by_key(|&i| context.edits[i].kind != kind);
    let outcome = Outcome::verified("shape", explains);
    let mut outcome = texts(context, &ordered, outcome);
    outcome.category = Some(if added { Category::Added } else { Category::Removed });
    outcome
}

/// `change-signature`: only the signature edits that no fact covers (a const or static value, a
/// `macro_rules!` body, a function signature without a changed part).
fn check_signature(context: &Context, claim: &Claim) -> Outcome {
    let at = claim.at.as_ref().unwrap();
    let explains: Vec<usize> = context
        .edits
        .iter()
        .enumerate()
        .filter(|(_, edit)| {
            edit.kind == EditKind::Signature
                && edit.anchor().is_some_and(|anchor| anchor.item == at.item)
                && crate::facts::signature_part(edit).is_none()
        })
        .map(|(index, _)| index)
        .collect();
    if explains.is_empty() {
        return Outcome::new(ClaimStatus::Empty);
    }
    // A doc test is code (brief 5h, B1): `edit-doc` explains a change of the doc text only.
    if explains
        .iter()
        .any(|&index| crate::facts::doc_test_change(&context.edits[index]).is_some())
    {
        let mut outcome = Outcome::refuted(format!(
            "the doc change of `{}` adds, changes, or removes a code block: `cargo test` runs it as a doc test, so it is code",
            at.item
        ));
        outcome.hint =
            Some("Remove the claim `edit-doc`. Semilla shows the change as the fact \"doc test of … added\" (or \"changed\", \"removed\").".into());
        return outcome;
    }
    let outcome = Outcome::verified("shape", explains.clone());
    texts(context, &explains, outcome)
}

fn check_attribute(context: &Context, claim: &Claim, kinds: &[EditKind]) -> Outcome {
    let at = claim.at.as_ref().unwrap();
    let explains: Vec<usize> = context
        .edits
        .iter()
        .enumerate()
        .filter(|(_, edit)| kinds.contains(&edit.kind) && edit.anchor().is_some_and(|anchor| anchor.item == at.item))
        .map(|(index, _)| index)
        .collect();
    if explains.is_empty() {
        return Outcome::new(ClaimStatus::Empty);
    }
    let outcome = Outcome::verified("shape", explains.clone());
    texts(context, &explains, outcome)
}

/// `extract-function` and `inline-function`: an item appears (or goes), and a region of the
/// function changes. The body proof shows that the function keeps its behavior.
fn check_across(context: &Context, claim: &Claim) -> Outcome {
    let at = claim.at.as_ref().unwrap();
    let count = claim
        .args
        .get("count")
        .and_then(serde_json::Value::as_u64)
        .map_or(1, |count| usize::try_from(count).unwrap_or(usize::MAX));
    let mut explains = Vec::new();
    if claim.op == "extract-function" {
        let new = full_path(&at.item, claim.arg_str("new").unwrap());
        match context
            .edits
            .iter()
            .position(|edit| edit.kind == EditKind::ItemAdded && edit.after.as_ref().is_some_and(|a| a.item == new))
        {
            Some(index) => explains.push(index),
            None => return Outcome::malformed(format!("the new function `{new}` does not exist after the step")),
        }
    } else if let Some(callee) = claim.arg_str("removes") {
        let callee = full_path(&at.item, callee);
        explains.extend(
            context
                .edits
                .iter()
                .position(|edit| edit.kind == EditKind::ItemRemoved && edit.before.as_ref().is_some_and(|a| a.item == callee)),
        );
    }
    let region = region_edits_with(context, at, count, false);
    if region.is_empty() {
        // The new item alone is not enough: the claim must also explain a change at its anchor.
        return Outcome::new(ClaimStatus::Empty);
    }
    explains.extend(region);

    texts(context, &explains.clone(), Outcome::verified("shape", explains))
}

/// The edits in a statement region: `count` statements from the anchor, in the same block, on
/// the "before" side, and the statements next to them on the "after" side.
fn region_edits(context: &Context, at: &Anchor, count: usize) -> Vec<usize> {
    region_edits_with(context, at, count, true)
}

/// The edits in a statement region. With `slack`, the region also has the statement just before
/// the anchor (`extract-variable` inserts a `let` there).
fn region_edits_with(context: &Context, at: &Anchor, count: usize, slack: bool) -> Vec<usize> {
    let position = split_statement(at).or_else(|| tail_position(context.before, at));
    let Some((parent, first)) = position else {
        return edits_inside(context, at, false);
    };
    context
        .edits
        .iter()
        .enumerate()
        .filter(|(_, edit)| {
            let in_range = |anchor: Option<&Anchor>, extra: usize| {
                anchor.is_some_and(|anchor| {
                    anchor.item == at.item
                        && anchor.path.len() > parent.len()
                        && anchor.path.starts_with(&parent)
                        && match &anchor.path[parent.len()] {
                            Segment::Stmt(index) => *index + usize::from(slack) >= first && *index < first + count + extra,
                            Segment::Tail => true,
                            Segment::Role(_) => false,
                        }
                })
            };
            in_range(edit.before.as_ref(), 0) || in_range(edit.after.as_ref(), 1)
        })
        .map(|(index, _)| index)
        .collect()
}

/// For a `tail` anchor: the block path, and the index after the last statement.
fn tail_position(workspace: &Workspace, at: &Anchor) -> Option<(Vec<Segment>, usize)> {
    if at.path.last() != Some(&Segment::Tail) {
        return None;
    }
    let parent = at.path[..at.path.len() - 1].to_vec();
    let block = semilla_syntax::resolve_node(
        workspace,
        &Anchor {
            item: at.item.clone(),
            path: parent.clone(),
        },
    )?;
    let statements = block.children.iter().filter(|child| child.role.starts_with('S')).count();
    Some((parent, statements))
}

/// Splits a statement anchor into its block path and its statement index.
fn split_statement(at: &Anchor) -> Option<(Vec<Segment>, usize)> {
    match at.path.last()? {
        Segment::Stmt(index) => Some((at.path[..at.path.len() - 1].to_vec(), *index)),
        _ => None,
    }
}

/// The node kinds that each `add-*` statement op creates.
fn add_kinds(op: &str) -> &'static [&'static str] {
    match op {
        "add-let" => &["let"],
        "add-if" | "add-early-exit" => &["if"],
        "add-match" => &["match"],
        "add-loop" => &["for", "while", "loop"],
        "add-return" => &["return"],
        "add-break" => &["break"],
        "add-continue" => &["continue"],
        "add-macro-statement" => &["macro"],
        _ => &[],
    }
}

/// `add-*` statement ops: one inserted statement at the anchor (an "after" anchor).
fn check_add_statement(context: &Context, claim: &Claim) -> Outcome {
    let at = claim.at.as_ref().unwrap();
    let Some(index) = context
        .edits
        .iter()
        .position(|edit| edit.kind == EditKind::Inserted && edit.after.as_ref() == Some(at))
    else {
        return match semilla_syntax::resolve_node(context.after, at) {
            Some(_) => Outcome::new(ClaimStatus::Empty),
            None => Outcome::malformed(format!("no statement at `{at}` after the step (`add-*` anchors use the new numbering)")),
        };
    };
    let edit = &context.edits[index];
    let kind = edit.node_after.unwrap_or("");
    let expected = add_kinds(&claim.op);
    let matches_kind = if expected.is_empty() {
        // `add-expression-statement`: any statement that is not a let, a macro, or block-like.
        !matches!(kind, "let" | "macro" | "item_stmt") && !edit.block_like
    } else {
        expected.contains(&kind)
    };
    if !matches_kind {
        return Outcome::refuted(format!("the new statement is a `{kind}`, not the shape of `{}`", claim.op));
    }
    let node = semilla_syntax::resolve_node(context.after, at);
    if claim.op == "add-early-exit" {
        let early = node.is_some_and(|node| {
            node.child("else").is_none()
                && node
                    .child("then")
                    .is_some_and(|then| then.children.len() == 1 && matches!(then.children[0].kind, "return" | "break" | "continue"))
        });
        if !early {
            return Outcome::refuted("the new `if` is not an early exit (`if cond { return/break/continue }` without else)");
        }
    }
    if let (Some(cond), Some(node)) = (claim.arg_str("cond"), node) {
        let actual = node.child("cond").map_or_default(|c| c.text.clone());
        if normalize_expr(cond) != Some(actual.clone()) {
            return Outcome::refuted(format!("the condition is `{actual}`, not `{cond}`"));
        }
    }
    texts(context, &[index], Outcome::verified("shape", vec![index]))
}

/// `remove-if keep=then|else`: the `if` goes, and the statements of the named branch take its
/// place in the block. The verifier compares the block after the step with the block before, with
/// the `if` replaced by the kept branch.
fn check_remove_if(context: &Context, claim: &Claim) -> Outcome {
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
        let explains = edits_inside(context, at, false);
        if explains.is_empty() {
            return Outcome::new(ClaimStatus::Empty);
        }
        return texts(context, &explains.clone(), Outcome::verified("shape", explains));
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
    let explains = edits_inside(context, &block_anchor, false);
    if explains.is_empty() {
        return Outcome::new(ClaimStatus::Empty);
    }
    texts(context, &explains.clone(), Outcome::verified("shape", explains))
}

/// Changes to the branches of an `if` or a `match`, or to the kind of a loop.
fn check_compound(context: &Context, claim: &Claim) -> Outcome {
    let at = claim.at.as_ref().unwrap();
    let before = semilla_syntax::resolve_node(context.before, at);
    let Some(before) = before else {
        return Outcome::malformed(format!("no statement at `{at}` before the step"));
    };
    let explains = edits_inside(context, at, false);
    if explains.is_empty() {
        return Outcome::new(ClaimStatus::Empty);
    }
    let after = context.edits[explains[0]]
        .after
        .as_ref()
        .and_then(|a| semilla_syntax::resolve_node(context.after, a.parent().as_ref().filter(|_| a.path.len() > at.path.len()).unwrap_or(a)));
    let ok = match claim.op.as_str() {
        "add-else" | "add-else-if" => before.kind == "if" && before.child("else").is_none(),
        "remove-else" => before.kind == "if" && before.child("else").is_some(),
        "remove-if" => before.kind == "if",
        "add-arm" | "remove-arm" | "move-arm" => before.kind == "match",
        "change-loop-kind" => matches!(before.kind, "for" | "while" | "loop"),
        _ => false,
    };
    if !ok {
        return Outcome::refuted(format!("`{}` does not fit a `{}` statement", claim.op, before.kind));
    }
    // The arm ops are exact: the arm lists differ by one new arm, one removed arm, or the order.
    if matches!(claim.op.as_str(), "add-arm" | "remove-arm" | "move-arm") {
        let after_anchor = Anchor {
            item: context.renames.items.get(&at.item).cloned().unwrap_or_else(|| at.item.clone()),
            path: at.path.clone(),
        };
        let arms = |text: &str| -> Option<Vec<String>> {
            match semilla_syntax::rs::parse_expr(text)? {
                semilla_syntax::rs::ast::Expr::MatchExpr(m) => Some(
                    m.match_arm_list()?
                        .arms()
                        .map(|arm| semilla_syntax::rs::compare(&arm).trim_end_matches(" ,").to_string())
                        .collect(),
                ),
                _ => None,
            }
        };
        let old = arms(&context.renames.apply(&at.item, &before.text));
        let new = semilla_syntax::resolve_node(context.after, &after_anchor).and_then(|node| arms(&node.text));
        let (Some(old), Some(new)) = (old, new) else {
            return Outcome::refuted(format!("no `match` at `{at}` on both sides"));
        };
        let one_more = |short: &[String], long: &[String]| {
            long.len() == short.len() + 1
                && (0..long.len()).any(|skip| {
                    let mut rest = long.to_vec();
                    rest.remove(skip);
                    rest == short
                })
        };
        let exact = match claim.op.as_str() {
            "add-arm" => one_more(&old, &new),
            "remove-arm" => one_more(&new, &old),
            _ => {
                let (mut a, mut b) = (old.clone(), new.clone());
                a.sort();
                b.sort();
                a == b && old != new
            }
        };
        if !exact {
            return Outcome::refuted(format!(
                "the arms of the `match` changed in another way than `{}`: claim the other changes on their own",
                claim.op
            ));
        }
    }
    let _ = after;
    texts(context, &explains.clone(), Outcome::verified("shape", explains))
}

fn check_statement_edit(context: &Context, claim: &Claim, kind: EditKind) -> Outcome {
    let at = claim.at.as_ref().unwrap();
    match context
        .edits
        .iter()
        .position(|edit| edit.kind == kind && edit.before.as_ref() == Some(at))
    {
        Some(index) => texts(context, &[index], Outcome::verified("shape", vec![index])),
        None if semilla_syntax::resolve_node(context.before, at).is_none() => Outcome::malformed(format!("no statement at `{at}` before the step")),
        None => Outcome::new(ClaimStatus::Empty),
    }
}

fn check_move_statement(context: &Context, claim: &Claim) -> Outcome {
    let at = claim.at.as_ref().unwrap();
    let to: Option<Anchor> = claim.arg_str("to").and_then(|to| to.parse().ok());
    let Some(to) = to else {
        return Outcome::malformed("`to` is not an anchor");
    };
    match context
        .edits
        .iter()
        .position(|edit| edit.kind == EditKind::Moved && edit.before.as_ref() == Some(at) && edit.after.as_ref() == Some(&to))
    {
        Some(index) => texts(context, &[index], Outcome::verified("shape", vec![index])),
        None => Outcome::new(ClaimStatus::Empty),
    }
}

/// `wrap-statements`: `count` statements go into a new compound statement. `unwrap-statements`:
/// the reverse.
fn check_wrap(context: &Context, claim: &Claim, wrap: bool) -> Outcome {
    let at = claim.at.as_ref().unwrap();
    let Some((parent, first)) = split_statement(at) else {
        return Outcome::malformed("the anchor is not a statement");
    };
    let block_anchor = Anchor {
        item: at.item.clone(),
        path: parent.clone(),
    };
    let (removed_kind, added_kind) = if wrap {
        (EditKind::Deleted, EditKind::Inserted)
    } else {
        (EditKind::Inserted, EditKind::Deleted)
    };
    let (old_ws, new_ws) = if wrap {
        (context.before, context.after)
    } else {
        (context.after, context.before)
    };
    let side = |edit: &Edit, removed: bool| if removed == wrap { edit.before.clone() } else { edit.after.clone() };
    // The compound statement that holds the statements.
    let Some(holder) = context.edits.iter().position(|edit| {
        edit.kind == added_kind && side(edit, false).is_some_and(|a| a.path.len() == parent.len() + 1 && block_anchor.contains(&a)) && edit.block_like
    }) else {
        return Outcome::new(ClaimStatus::Empty);
    };
    let holder_anchor = side(&context.edits[holder], false).unwrap();
    let holder_node = semilla_syntax::resolve_node(new_ws, &holder_anchor);
    if let (Some(with), Some(node)) = (claim.arg_str("with"), holder_node) {
        let expected = match with {
            "block" => "block_expr",
            other => other,
        };
        if wrap && node.kind != expected {
            return Outcome::refuted(format!("the new statement is a `{}`, not `{with}`", node.kind));
        }
    }
    let inner: Vec<String> = holder_node.map_or_default(|node| {
        node.children
            .iter()
            .filter(|c| c.kind == "block")
            .flat_map(|b| b.children.iter().map(|s| s.text.clone()))
            .collect()
    });
    let mut explains = vec![holder];
    let mut moved = Vec::new();
    for (index, edit) in context.edits.iter().enumerate() {
        // A statement that the statement mapper moves into the new block is a move edit
        // (design 41).
        if edit.kind != removed_kind && edit.kind != EditKind::Moved {
            continue;
        }
        let Some(anchor) = side(edit, true) else { continue };
        if anchor.path.len() == parent.len() + 1
            && block_anchor.contains(&anchor)
            && let Some(Segment::Stmt(i)) = anchor.path.last()
            && *i >= first
        {
            let text = if wrap { edit.text_before.clone() } else { edit.text_after.clone() };
            moved.push(text.unwrap_or_default());
            explains.push(index);
        }
    }
    let _ = old_ws;
    let count = claim
        .args
        .get("count")
        .and_then(|v| v.as_u64().or_else(|| v.as_str().and_then(|s| s.parse().ok())));
    if count.is_some_and(|count| usize::try_from(count).ok() != Some(moved.len())) {
        return Outcome::refuted(format!("`count` is {}, but {} statements moved", count.unwrap_or(0), moved.len()));
    }
    if moved != inner || moved.is_empty() {
        return Outcome::refuted("the statements inside the new block are not the moved statements");
    }
    texts(context, &[holder], Outcome::verified("shape", explains))
}

/// Statement-level neutral ops: they explain the edits in their region, and the body proof
/// decides.
fn check_neutral_region(context: &Context, claim: &Claim) -> Outcome {
    let at = claim.at.as_ref().unwrap();
    if semilla_syntax::resolve_node(context.before, at).is_none() {
        return Outcome::malformed(format!("no node at `{at}` before the step"));
    }
    let count = claim
        .args
        .get("count")
        .and_then(serde_json::Value::as_u64)
        .map_or(1, |count| usize::try_from(count).unwrap_or(usize::MAX));
    let explains = region_edits(context, at, count);
    if explains.is_empty() {
        return Outcome::new(ClaimStatus::Empty);
    }
    if explains.iter().any(|&index| context.edits[index].view != semilla_core::View::Syntax) {
        return Outcome::refuted("the region has changes outside the function body");
    }
    // `extract-variable name`: the region has a new `let` with that name.
    if claim.op == "extract-variable" {
        let name = claim.arg_str("name").unwrap_or("");
        let named = explains.iter().any(|&i| {
            let edit = &context.edits[i];
            edit.node_after == Some("let")
                && edit.text_after.as_deref().is_some_and(|text| {
                    let words: Vec<&str> = text.split(' ').collect();
                    words.first() == Some(&"let") && (words.get(1) == Some(&name) || (words.get(1) == Some(&"mut") && words.get(2) == Some(&name)))
                })
        });
        if !named {
            return Outcome::refuted(format!("the region has no new `let {name}`"));
        }
    }

    texts(context, &explains.clone(), Outcome::verified("shape", explains))
}

/// Expression ops that match one edit at the anchor (or one level below it).
fn check_expression(context: &Context, claim: &Claim, shape: impl Fn(&Edit, &Edit) -> bool) -> Outcome {
    let at = claim.at.as_ref().unwrap();
    let explains: Vec<usize> = edits_inside(context, at, false)
        .into_iter()
        .filter(|&i| {
            context.edits[i]
                .before
                .as_ref()
                .is_some_and(|before| at.depth_to(before).is_some_and(|d| d <= 1))
        })
        .collect();
    let all_inside = edits_inside(context, at, false);
    if all_inside.is_empty() {
        return match semilla_syntax::resolve_node(context.before, at) {
            Some(_) => Outcome::new(ClaimStatus::Empty),
            None => Outcome::malformed(format!("no node at `{at}` before the step")),
        };
    }
    if explains.len() != all_inside.len() {
        return Outcome::refuted(format!(
            "`{}` explains one change at the anchor, but the anchor has deeper changes",
            claim.op
        ));
    }
    if !explains.iter().all(|&i| shape(&context.edits[i], &context.edits[i])) {
        return Outcome::refuted(format!("the change at `{at}` does not have the shape of `{}`", claim.op));
    }
    texts(context, &explains.clone(), Outcome::verified("shape", explains))
}

fn check_operator(context: &Context, claim: &Claim) -> Outcome {
    let mut outcome = check_expression(context, claim, |edit, _| {
        edit.kind == EditKind::Modified && edit.attr_before != edit.attr_after && matches!(edit.node_before, Some("binary" | "unary"))
    });
    if outcome.status.is_verified() {
        add_effect(context, claim.at.as_ref().unwrap(), &mut outcome);
    }
    outcome
}

fn check_condition(context: &Context, claim: &Claim) -> Outcome {
    let at = claim.at.as_ref().unwrap();
    let is_condition = at
        .path
        .iter()
        .any(|segment| matches!(segment, Segment::Role(role) if role == "cond" || role.as_bytes().ends_with(b".guard")));
    if !is_condition {
        return Outcome::malformed("`change-condition` needs an anchor on a condition (`cond` or a guard)");
    }
    let explains = edits_inside(context, at, false);
    if explains.is_empty() {
        return Outcome::new(ClaimStatus::Empty);
    }
    if explains.iter().any(|&i| context.edits[i].block_like) {
        return Outcome::refuted("the condition change contains statements; use structured ops");
    }
    let mut outcome = texts(context, &explains.clone(), Outcome::verified("shape", explains));
    add_effect(context, at, &mut outcome);
    outcome
}

/// Computes the effect of a change inside a condition, with SMT.
fn add_effect(context: &Context, at: &Anchor, outcome: &mut Outcome) {
    // The condition is the nearest ancestor with the role `cond` or a guard.
    let mut condition = at.clone();
    while !matches!(condition.path.last(), Some(Segment::Role(role)) if role == "cond" || role.as_bytes().ends_with(b".guard")) {
        match condition.parent() {
            Some(parent) => condition = parent,
            None => return,
        }
    }
    let before = semilla_syntax::resolve_node(context.before, &condition).map(|n| n.text.clone());
    let after_anchor = context
        .edits
        .iter()
        .find(|e| e.before.as_ref().is_some_and(|b| condition.contains(b)))
        .and_then(|e| e.after.clone());
    let after = after_anchor.and_then(|anchor| {
        let mut current = anchor;
        while current.path.len() > condition.path.len() {
            current = current.parent()?;
        }
        semilla_syntax::resolve_node(context.after, &current).map(|n| n.text.clone())
    });
    let (Some(before), Some(after)) = (before, after) else { return };
    // A const with a literal value is not a free variable: put its value in the condition, so that
    // the counterexample is a real input.
    let (before, after) = (with_const_values(context.before, &before), with_const_values(context.after, &after));
    let types = local_types(context.before, &condition.item);
    // A plain negation (`C` to `!(C)`) is `negate` by its syntax. The solver is not necessary, so
    // the label does not change with the terms of the condition.
    let check = if plain_negation(&before, &after) {
        Some(crate::EffectCheck {
            effect: Effect::Negate,
            witness: None,
        })
    } else {
        context.exprs.classify(&before, &after, &types)
    };
    if let Some(check) = check {
        // The effect is a hint for the reviewer, not a proof (design 8.8.1). Only a definite
        // answer shows: `narrow`, `widen`, and `negate` change which branch runs. `equivalent`
        // does not show: only the MIR proves that a body has no change. `unrelated` does not
        // show: it can be an equivalence that the solver cannot see (method calls, floats).
        match check.effect {
            Effect::Narrow | Effect::Widen | Effect::Negate => {
                outcome.category = Some(Category::Semantics);
                outcome.effect = Some(check.effect);
                outcome.witness = check.witness;
            }
            Effect::Equivalent | Effect::Unrelated => {}
        }
    }
    outcome.before = Some(before);
    outcome.after = Some(after);
}

/// True if one side of a condition change is the `!` of the other side (`C` and `!(C)`), by the
/// tokens. Parentheses around a side are not a difference.
fn plain_negation(before: &str, after: &str) -> bool {
    use semilla_syntax::rs::ast;
    fn bare(mut expr: ast::Expr) -> ast::Expr {
        loop {
            expr = match expr {
                ast::Expr::ParenExpr(inner) => match inner.expr() {
                    Some(value) => value,
                    None => return ast::Expr::ParenExpr(inner),
                },
                other => return other,
            };
        }
    }
    let side = |text: &str| semilla_syntax::rs::parse_expr(text).map(bare);
    let (Some(before), Some(after)) = (side(before), side(after)) else {
        return false;
    };
    let text = |expr: &ast::Expr| semilla_syntax::rs::compare(expr);
    let negates = |outer: &ast::Expr, inner: &ast::Expr| match outer {
        ast::Expr::PrefixExpr(unary) if unary.op_kind() == Some(ast::UnaryOp::Not) => {
            unary.expr().is_some_and(|expr| text(&bare(expr)) == text(inner))
        }
        _ => false,
    };
    negates(&after, &before) || negates(&before, &after)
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

/// The types of the parameters and the annotated `let` variables of a function.
pub fn local_types(workspace: &Workspace, item: &str) -> BTreeMap<String, String> {
    let mut types = BTreeMap::new();
    let Some(item) = workspace.items.get(item) else { return types };
    if let Some(signature) = semilla_syntax::rs::parse_signature(&item.signature) {
        use semilla_syntax::rs::ast::{self, HasName};
        for param in signature.param_list().into_iter().flat_map(|list| list.params()) {
            if let (Some(ast::Pat::IdentPat(ident)), Some(ty)) = (param.pat(), param.ty())
                && let Some(name) = ident.name()
            {
                types.insert(name.text().to_string(), semilla_syntax::rs::compare(&ty).replace(' ', ""));
            }
        }
    }
    // B3: the fields of a parameter whose type is a struct of the crate (`account.cents: u64`),
    // so that the SMT check knows the integer width of a field read.
    let krate = item.path.split("::").next().unwrap_or("");
    let params: Vec<(String, String)> = types.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
    for (name, ty) in params {
        let base = ty.trim_start_matches('&').trim_start_matches("mut").trim_start_matches('&');
        if base.is_empty() || !base.chars().all(|c| c.is_alphanumeric() || c == '_' || c == ':') {
            continue;
        }
        let last = base.rsplit("::").next().unwrap_or(base);
        let structs: Vec<&semilla_syntax::Item> = workspace
            .items
            .values()
            .filter(|i| {
                i.kind == semilla_syntax::ItemKind::Struct && i.path.starts_with(&format!("{krate}::")) && i.path.rsplit("::").next() == Some(last)
            })
            .collect();
        let [owner] = structs.as_slice() else { continue };
        let prefix = format!("{}.", owner.path);
        for field in workspace
            .items
            .values()
            .filter(|i| i.kind == semilla_syntax::ItemKind::Field && i.path.starts_with(&prefix))
        {
            let field_name = &field.path[prefix.len()..];
            if field_name.contains('.') || field_name.contains("::") {
                continue;
            }
            let field_ty = field.signature.replace(' ', "");
            types.entry(format!("{name} . {field_name}")).or_insert_with(|| field_ty.clone());
            types.entry(format!("{name}.{field_name}")).or_insert(field_ty);
        }
    }
    if let Some(body) = &item.body {
        let mut path = Vec::new();
        body.walk(&mut path, &mut |_, node| {
            if node.kind == "let"
                && let Some(pattern) = node.child("pat")
                && let Some((name, ty)) = pattern.text.split_once(" : ")
            {
                types.insert(name.trim_start_matches("mut ").trim().to_string(), ty.replace(' ', ""));
            }
        });
    }
    types
}

fn check_swap(context: &Context, claim: &Claim) -> Outcome {
    let at = claim.at.as_ref().unwrap();
    let before = semilla_syntax::resolve_node(context.before, at);
    let explains = edits_inside(context, at, false);
    let after_anchor = explains.first().and_then(|&i| context.edits[i].after.clone()).map(|mut a| {
        while a.path.len() > at.path.len() {
            a = a.parent().unwrap();
        }
        a
    });
    let after = after_anchor.as_ref().and_then(|a| semilla_syntax::resolve_node(context.after, a));
    let (Some(before), Some(after)) = (before, after) else {
        return Outcome::new(ClaimStatus::Empty);
    };
    let swapped = before.kind == "binary"
        && after.kind == "binary"
        && before.attr == after.attr
        && before.child("lhs").map(|n| &n.text) == after.child("rhs").map(|n| &n.text)
        && before.child("rhs").map(|n| &n.text) == after.child("lhs").map(|n| &n.text);
    if !swapped {
        return Outcome::refuted("the operands are not swapped");
    }
    let mut outcome = texts(context, &explains.clone(), Outcome::verified("shape", explains));
    outcome.before = Some(before.text.clone());
    outcome.after = Some(after.text.clone());
    // The solver does not run here (design 35): the MIR compare gives the result of the fact.
    outcome
}

fn check_wrap_expression(context: &Context, claim: &Claim, wrap: bool) -> Outcome {
    let method = match claim.op.as_str() {
        "add-clone" => Some("clone".to_string()),
        "chain-method" => claim.arg_str("method").map(str::to_string),
        _ => None,
    };
    check_expression(context, claim, |edit, _| {
        let (inner, outer) = if wrap {
            (&edit.text_before, &edit.text_after)
        } else {
            (&edit.text_after, &edit.text_before)
        };
        let (Some(inner), Some(outer)) = (inner, outer) else { return false };
        let outer_kind = if wrap { edit.node_after } else { edit.node_before };
        let outer_attr = if wrap { &edit.attr_after } else { &edit.attr_before };
        let wraps = outer.contains(inner.as_str())
            && outer.len() > inner.len()
            && matches!(outer_kind, Some("call" | "method_call" | "ref" | "try" | "cast" | "struct" | "unary"));
        // `wrap-expression with`: the wrapper is the named call, operator, or method.
        let named = claim.arg_str("with").is_none_or(|with| {
            let with = with.trim();
            outer.starts_with(&format!("{with} ("))
                || outer.starts_with(&format!("{with} "))
                || (with == "?" && outer.ends_with(" ?"))
                || outer_attr.as_deref() == Some(with.trim_start_matches('.'))
        });
        wraps
            && named
            && method
                .as_ref()
                .is_none_or(|m| outer_kind == Some("method_call") && outer_attr.as_deref() == Some(m.as_str()))
    })
}

fn check_argument(context: &Context, claim: &Claim) -> Outcome {
    let at = claim.at.as_ref().unwrap();
    let before = semilla_syntax::resolve_node(context.before, at);
    let Some(before) = before.filter(|n| matches!(n.kind, "call" | "method_call")) else {
        return Outcome::malformed("the anchor is not a call");
    };
    let explains = edits_inside(context, at, false);
    let Some(after) = explains
        .first()
        .and_then(|&i| context.edits[i].after.as_ref())
        .and_then(|a| semilla_syntax::resolve_node(context.after, a))
    else {
        return Outcome::new(ClaimStatus::Empty);
    };
    let args = |node: &Node| {
        node.children
            .iter()
            .filter(|c| c.role.starts_with("args["))
            .map(|c| c.text.clone())
            .collect::<Vec<_>>()
    };
    let (old, new) = (args(before), args(after));
    let (short, long) = if claim.op == "add-argument" { (&old, &new) } else { (&new, &old) };
    let one_more = long.len() == short.len() + 1
        && (0..long.len()).any(|skip| {
            let mut rest = long.clone();
            rest.remove(skip);
            &rest == short
        });
    let same_target = before.attr == after.attr && before.child("callee").map(|c| &c.text) == after.child("callee").map(|c| &c.text);
    if !(one_more && same_target) {
        return Outcome::refuted(format!(
            "the call does not have one {} argument",
            if claim.op == "add-argument" { "more" } else { "less" }
        ));
    }
    texts(context, &explains.clone(), Outcome::verified("shape", explains))
}

/// Free edits: the edits inside a block-free subtree, with the tightness rule.
fn check_free(context: &Context, claim: &Claim) -> Outcome {
    let at = claim.at.as_ref().unwrap();
    let Some(node) = semilla_syntax::resolve_node(context.before, at) else {
        return Outcome::malformed(format!("no node at `{at}` before the step"));
    };
    if node.stmt || node.kind == "block" || matches!(semilla_syntax::resolve(context.before, at), Some(Resolved::Item(_))) {
        return Outcome::malformed("a free edit must be on an expression, a pattern, or a type, not on a statement or a block");
    }
    let explains = edits_inside(context, at, false);
    if explains.is_empty() {
        return Outcome::new(ClaimStatus::Empty);
    }
    if node.has_block() || explains.iter().any(|&i| context.edits[i].block_like) {
        return Outcome::malformed("a free edit must be block-free (no if, match, loop, or block inside); use structured ops");
    }
    // The tightness rule: the claim is at most one level above the lowest common node.
    let anchors: Vec<&Anchor> = explains.iter().filter_map(|&i| context.edits[i].before.as_ref()).collect();
    let mut common = anchors[0].clone();
    while !anchors.iter().all(|a| common.contains(a)) {
        common = common.parent().unwrap_or(common.clone());
    }
    let depth = at.depth_to(&common).unwrap_or(0);
    if depth > 1 {
        let mut outcome = Outcome::malformed(format!("the free edit is too wide: the change is only in `{common}`"));
        outcome.hint = Some(format!("Put the claim on `{common}`."));
        return outcome;
    }
    let mut outcome = texts(context, &explains.clone(), Outcome::verified("free", explains));
    outcome.before = Some(node.text.clone());
    outcome
}

/// `replace-macro-input`: the edits inside one macro call. The input of a macro is a token tree,
/// so this is the only free edit that can be on a statement: a macro call statement.
fn check_macro_input(context: &Context, claim: &Claim) -> Outcome {
    let at = claim.at.as_ref().unwrap();
    let Some(node) = semilla_syntax::resolve_node(context.before, at) else {
        return Outcome::malformed(format!("no node at `{at}` before the step"));
    };
    if node.kind != "macro" {
        return Outcome::malformed(format!("`replace-macro-input` needs a macro call, not a `{}`", node.kind));
    }
    let explains = edits_inside(context, at, false);
    if explains.is_empty() {
        return Outcome::new(ClaimStatus::Empty);
    }
    // The macro must stay the same macro: only its input changes.
    if explains
        .iter()
        .any(|&i| context.edits[i].before.as_ref() == Some(at) && context.edits[i].attr_before != context.edits[i].attr_after)
    {
        return Outcome::refuted("the macro name changed, not only its input");
    }
    let mut outcome = texts(context, &explains.clone(), Outcome::verified("free", explains));
    outcome.before = Some(node.text.clone());
    outcome
}

/// The top-level alternatives of an or-pattern: `a | (b | c) | d` gives `a`, `(b | c)`, `d`.
fn alternatives(pattern: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut depth = 0i32;
    let mut current = String::new();
    let mut quote = false;
    for c in pattern.chars() {
        match c {
            '\'' | '"' => quote = !quote,
            '(' | '[' | '{' if !quote => depth += 1,
            ')' | ']' | '}' if !quote => depth -= 1,
            '|' if depth == 0 && !quote => {
                parts.push(current.trim().to_string());
                current.clear();
                continue;
            }
            _ => {}
        }
        current.push(c);
    }
    parts.push(current.trim().to_string());
    parts.retain(|p| !p.is_empty());
    parts
}

/// True if `after` keeps all alternatives of `before`, in order, and adds at least one.
#[must_use]
pub fn alternatives_added(before: &str, after: &str) -> bool {
    let (old, new) = (alternatives(before), alternatives(after));
    let mut rest = new.iter();
    new.len() > old.len() && old.iter().all(|alt| rest.any(|n| n == alt))
}

fn strip_paren(text: &str) -> &str {
    let text = text.trim();
    if text.starts_with('(') && text.ends_with(')') {
        text[1..text.len() - 1].trim()
    } else {
        text
    }
}

/// Parses an expression and returns its token text, so that the spacing is the same.
fn normalize_expr(text: &str) -> Option<String> {
    semilla_syntax::rs::parse_expr(text).map(|expr| semilla_syntax::rs::compare(&expr))
}

/// True if an anchor is in an item or in one of its members.
fn in_item(anchor: Option<&Anchor>, item: &str) -> bool {
    anchor.is_some_and(|anchor| anchor.item == item || is_child(&anchor.item, item))
}

/// True if an edit is the member list of the impl that owns `item` (a new or removed method).
fn is_owner_members(edit: &Edit, item: &str) -> bool {
    edit.kind == EditKind::Members && item.contains("::") && {
        let owner = item.rsplit_once("::").map_or("", |(owner, _)| owner);
        let owner = without_twin(owner);
        edit.anchor().is_some_and(|anchor| {
            let impl_path = without_twin(&anchor.item);
            impl_path.ends_with(&format!("impl {}", last_segment(owner))) || impl_path.contains(&format!("impl {owner}"))
        })
    }
}

/// `rewrite-item`: a free edit of a whole item, with an optional new path. It explains every edit
/// of the item. The reviewer sees the old and the new item side by side.
fn check_rewrite(context: &Context, claim: &Claim) -> Outcome {
    let at = claim.at.as_ref().unwrap();
    let new = claim.arg_str("new").map_or_else(|| at.item.clone(), |new| full_path(&at.item, new));
    let Some(old_item) = context.before.items.get(&at.item) else {
        return Outcome::malformed(format!(
            "no item `{}` before the step{}",
            at.item,
            crate::name_hint(&at.item, context.before)
        ));
    };
    let Some(new_item) = context.after.items.get(&new) else {
        return Outcome::malformed(format!("no item `{new}` after the step; `new` names the path after the rewrite"));
    };
    if claim.arg_str("note").is_none_or(|note| note.trim().len() < 10) {
        return Outcome::malformed("`rewrite-item` needs a `note` that says why the item is rewritten as a whole");
    }
    let explains: Vec<usize> = context
        .edits
        .iter()
        .enumerate()
        .filter(|(_, edit)| {
            in_item(edit.before.as_ref(), &at.item)
                || in_item(edit.after.as_ref(), &new)
                || is_owner_members(edit, &at.item)
                || is_owner_members(edit, &new)
        })
        .map(|(index, _)| index)
        .collect();
    if explains.is_empty() {
        let mut outcome = Outcome::new(ClaimStatus::Empty);
        // With `new`, the name map pairs the old and the new item. Equal text means a pure move or
        // rename, which is an identity claim, not a rewrite.
        if new != at.item {
            outcome.hint = Some(format!(
                "`{}` has the same text at `{new}`: this is a move or a rename, not a rewrite. Remove the claim. Semilla derives the move or the rename.",
                at.item
            ));
        }
        return outcome;
    }
    let mut outcome = Outcome::verified("rewrite", explains);
    outcome.before = Some(old_item.source.clone());
    outcome.after = Some(new_item.source.clone());
    // Design 40.5, 42: an item rewrite is `semantics`; the compiled code does not decide it.
    outcome.category = Some(Category::Semantics);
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

/// The property claims (design section 21.4): facts about the code after the step.
fn check_property(context: &Context, claim: &Claim) -> Outcome {
    let at = claim.at.as_ref().unwrap();
    if !at.path.is_empty() {
        return Outcome::malformed(format!("`{}` is a claim on an item; use the item anchor `{}`", claim.op, at.item));
    }
    let Some(item) = context.after.items.get(&at.item) else {
        return Outcome::malformed(format!(
            "no item `{}` after the step{}",
            at.item,
            crate::name_hint(&at.item, context.after)
        ));
    };
    if item.body.is_none() {
        return Outcome::malformed(format!("`{}` is not a function", at.item));
    }
    let reached = reach(context.calls, &at.item);
    let list = |found: &[String]| {
        let mut text = found.iter().take(5).cloned().collect::<Vec<_>>().join(", ");
        if found.len() > 5 {
            let _ = write!(text, ", and {} more", found.len() - 5);
        }
        text
    };
    // The scope of the property (design 25): each local body that can run, with the trait
    // impls and the `Drop` impls that the code of another crate runs.
    let found = context
        .facts
        .map(|facts| (facts, crate::scope::scope(&at.item, &reached, facts, context.after)));
    let quoted = |found: &[String]| list(&found.iter().map(|path| format!("`{path}`")).collect::<Vec<_>>());
    // The routes from the item of the claim to the first three items with a site (batch 7b,
    // part 6). An item of the claim itself has no route.
    let routes = |items: &[String]| -> String {
        let mut shown: Vec<&String> = Vec::new();
        for item in items.iter().filter(|item| **item != at.item) {
            if !shown.contains(&item) && shown.len() < 3 {
                shown.push(item);
            }
        }
        shown
            .iter()
            .map(|item| {
                let route = match &found {
                    Some((_, scope)) => scope.route(&at.item, context.calls, item),
                    None => crate::scope::call_route(context.calls, &at.item, item).map_or_else(
                        || format!("`{}` → … → `{item}`", at.item),
                        |route| route.iter().map(|item| format!("`{item}`")).collect::<Vec<_>>().join(" → "),
                    ),
                };
                (item, route)
            })
            .fold(String::new(), |mut out, (item, route)| {
                let _ = write!(out, "; the route to `{item}`: {route}");
                out
            })
    };
    // The item of a site text (`ITEM/PATH`, with or without the code marks).
    let site_item = |site: &String| site.trim_matches('`').split('/').next().unwrap_or_default().to_string();

    match claim.op.as_str() {
        "no-unsafe" => {
            let unsafe_in = |items: &BTreeSet<String>| -> Vec<String> {
                items
                    .iter()
                    .filter_map(|path| context.after.items.get(path))
                    .filter(|item| crate::hints::words(&item.text).contains(&"unsafe"))
                    .map(|item| item.path.clone())
                    .collect()
            };
            let bad = unsafe_in(found.as_ref().map_or(&reached, |(_, scope)| &scope.items));
            if !bad.is_empty() {
                return Outcome::refuted(format!("unsafe code in {}", list(&bad)));
            }
            let Some((facts, scope)) = &found else {
                return Outcome::new(ClaimStatus::Pending {
                    reason: "the trait impls and the `Drop` impls that can run come from the MIR in phase 2".into(),
                });
            };
            let mut outcome = Outcome::verified(if scope.gaps.is_empty() { "mir" } else { "partial" }, Vec::new());
            outcome.after = Some(format!(
                "no `unsafe` in the local code that can run; {}; Semilla does not look for `unsafe` in the code of other crates",
                scope.text(facts, &[])
            ));
            outcome
        }
        "no-panic" => {
            let sites_in = |items: &BTreeSet<String>| -> Vec<String> {
                items
                    .iter()
                    .filter_map(|path| context.after.items.get(path))
                    .flat_map(item_panic_sites)
                    .collect()
            };
            let explicit = sites_in(found.as_ref().map_or(&reached, |(_, scope)| &scope.items));
            let index_sites: BTreeSet<String> = found
                .as_ref()
                .map_or(&reached, |(_, scope)| &scope.items)
                .iter()
                .filter_map(|path| context.after.items.get(path))
                .flat_map(item_index_sites)
                .collect();
            if !explicit.is_empty() {
                // An index is not an explicit panic: the panic comes from the bounds check
                // (batch 6b, part 4). The text names the two kinds.
                let (index, plain): (Vec<String>, Vec<String>) = explicit.into_iter().partition(|site| index_sites.contains(site));
                let mut parts = Vec::new();
                if !plain.is_empty() {
                    parts.push(format!("explicit panic sites: {}", list(&plain)));
                }
                if !index.is_empty() {
                    parts.push(format!("index panic sites (an index out of bounds): {}", list(&index)));
                }
                let items: Vec<String> = plain.iter().chain(&index).map(site_item).collect();
                return Outcome::refuted(format!("{}{}", parts.join("; "), routes(&items)));
            }
            // The implicit panic sites are MIR `Assert` terminators: a division, an index, an
            // overflow check. They come from phase 2.
            let Some((facts, scope)) = &found else {
                return Outcome::new(ClaimStatus::Pending {
                    reason: "the implicit panic sites (division, bounds, overflow) come from the MIR in phase 2".into(),
                });
            };
            let mut sites: Vec<String> = Vec::new();
            let mut site_items: Vec<String> = Vec::new();
            for item in &scope.items {
                let Some(item_facts) = facts.get(item) else { continue };
                let calls = item_facts
                    .externals
                    .iter()
                    .filter(|path| is_panic_call(path))
                    .map(|path| format!("a call to `{path}`"));
                for kind in item_facts.panics.iter().cloned().chain(calls) {
                    // A body can be in more than one target (the lib and its test build).
                    let site = format!("{kind} {}", scope.place(item));
                    if !sites.contains(&site) {
                        sites.push(site);
                        site_items.push(item.clone());
                    }
                }
            }
            if !sites.is_empty() {
                let overflow = sites.iter().any(|site| site.starts_with("overflow"));
                let note = if overflow {
                    " (the checked build is the dev profile of the tree: it has overflow checks)"
                } else {
                    ""
                };
                return Outcome::refuted(format!("implicit panic sites: {}{note}{}", list(&sites), routes(&site_items)));
            }
            // A function of another crate can panic. Semilla does not examine it.
            // The source has the name `std::hint::black_box`. The MIR has the intrinsic that
            // the function calls. The text shows the name of the source (batch 5w, D6).
            let source_name = |path: &String| match path.as_str() {
                "std::intrinsics::black_box" => "std::hint::black_box".to_string(),
                "core::intrinsics::black_box" => "core::hint::black_box".to_string(),
                _ => path.clone(),
            };
            let externals: Vec<String> = scope.externals.keys().map(source_name).collect::<BTreeSet<_>>().into_iter().collect();
            let mut more = Vec::new();
            if !externals.is_empty() {
                more.push(format!(
                    "{} call(s) to other crates, and they can panic: {}",
                    externals.len(),
                    quoted(&externals)
                ));
            }
            if !scope.std_drops.is_empty() {
                more.push(format!(
                    "the destructors of {}",
                    quoted(&scope.std_drops.keys().cloned().collect::<Vec<_>>())
                ));
            }
            let partial = !more.is_empty() || !scope.gaps.is_empty();
            let mut outcome = Outcome::verified(if partial { "partial" } else { "mir" }, Vec::new());
            let start = if partial {
                "only partly verified: no panic site in the local code that can run"
            } else {
                "no panic site in the code that can run: no explicit panic, no MIR assert (division, bounds, overflow in the dev build), and no call to another crate"
            };
            outcome.after = Some(format!("{start}; {}", scope.text(facts, &more)));
            outcome
        }
        "tested-by" => {
            fn attr_path(attr: &str) -> String {
                let inner = attr.trim_start_matches('#').trim_start().trim_start_matches('[');
                inner.split(['(', ']', '=']).next().unwrap_or("").replace(' ', "")
            }
            fn has_test_attr(item: &semilla_syntax::Item) -> bool {
                item.kind == semilla_syntax::ItemKind::Fn && item.attrs.iter().any(|attr| attr_path(attr).rsplit("::").next() == Some("test"))
            }
            let test = claim.arg_str("test").unwrap();
            let path = if context.after.items.contains_key(test) {
                test.to_string()
            } else {
                // A last name: one test of the same crate with that name, or one test of the
                // workspace with that name (trial 4, D10).
                let krate = at.item.split("::").next().unwrap_or("");
                let named: Vec<&String> = context
                    .after
                    .items
                    .values()
                    .filter(|i| has_test_attr(i) && last_segment(&i.path) == test)
                    .map(|i| &i.path)
                    .collect();
                let local: Vec<&String> = named.iter().copied().filter(|path| path.starts_with(&format!("{krate}::"))).collect();
                match (local.as_slice(), named.as_slice()) {
                    ([one], _) | (_, [one]) => (*one).clone(),
                    (_, []) => return Outcome::malformed(format!("no test `{test}` in the workspace after the step")),
                    _ => {
                        return Outcome::malformed(format!(
                            "more than one test is named `{test}`: {}. Use the full path",
                            quoted(&named.iter().map(|path| (*path).clone()).collect::<Vec<_>>())
                        ));
                    }
                }
            };
            // A2 (trial 3, A10): the named function must be a test that runs: it has `#[test]`
            // (or a test attribute of a test framework) and no `#[ignore]`. A helper function in
            // a test module is not a test.
            let Some(item) = context.after.items.get(&path).filter(|i| i.kind == semilla_syntax::ItemKind::Fn) else {
                return Outcome::malformed(format!("`{path}` is not a test: it is not a function"));
            };
            if !has_test_attr(item) {
                return Outcome::malformed(format!(
                    "`{path}` is not a test: it has no `#[test]` attribute, so `cargo test` does not run it"
                ));
            }
            if item
                .attrs
                .iter()
                .any(|attr| attr_path(attr) == "ignore" || (attr_path(attr) == "cfg_attr" && attr.contains("ignore")))
            {
                return Outcome::malformed(format!(
                    "the test `{path}` has `#[ignore]`, so it does not run; remove `#[ignore]`, or name a test that runs"
                ));
            }
            let in_syntax = reach(context.calls, &path).contains(&at.item);
            // 5f, A2: the call must be in code that the test can reach. The MIR of the test
            // gives the calls in the blocks that the start block reaches after the constant
            // conditions fold (`if false { f() }` has no such call).
            let Some(facts) = context.facts else {
                if !in_syntax {
                    return Outcome::refuted(format!("the test `{path}` does not call `{}`", at.item));
                }
                return Outcome::new(ClaimStatus::Pending {
                    reason: "the reachable calls of the test come from the MIR in the background check (phase 2)".into(),
                });
            };
            match live_call(facts, &path, &at.item) {
                // 5w, part C: `verified` only if each path of the test from its start to its
                // normal return has the call. A call under a condition, in a loop, or after
                // an early return is a reachable call that a run of the test can miss.
                LiveCall::Found if sure_call(facts, &path, &at.item, None, &mut None) => {
                    // 5y, A4: an end of the process that is not a panic is an end of the test.
                    // In a `#[should_panic]` test, a panic is an end too.
                    let should_panic = item
                        .attrs
                        .iter()
                        .any(|attr| attr_path(attr) == "should_panic" || (attr_path(attr) == "cfg_attr" && attr.contains("should_panic")));
                    let mut cause = None;
                    if !sure_call(facts, &path, &at.item, Some(should_panic), &mut cause) {
                        let cause = cause.unwrap_or_else(|| "the test can end before the call".to_string());
                        let mut outcome = Outcome::verified("partial", Vec::new());
                        outcome.after = Some(format!(
                            "only partly verified: the test `{path}` calls `{}` on each path from its start to its normal return, but {cause}. Semilla did not prove that the test runs the call.",
                            at.item
                        ));
                        return outcome;
                    }
                    let mut outcome = Outcome::verified("mir", Vec::new());
                    outcome.after = Some(format!(
                        "the test `{path}` calls `{}` on each path from its start to its normal return. Semilla does not run the test and does not check what the test asserts.",
                        at.item
                    ));
                    outcome
                }
                LiveCall::Found => {
                    let mut outcome = Outcome::verified("partial", Vec::new());
                    outcome.after = Some(format!(
                        "only partly verified: the test `{path}` has a reachable call to `{}`, but not on each path from its start to its normal return (the call is under a condition, in a loop, after an early return, or in a closure that a different function calls). Semilla did not prove that the test runs the call. Semilla does not run the test and does not check what the test asserts.",
                        at.item
                    ));
                    outcome
                }
                LiveCall::NoTest => Outcome::refuted(format!(
                    "the compiler gives no body for the test `{path}` (a condition such as `#[cfg(…)]` can remove it), so Semilla cannot show a reachable call to `{}`",
                    at.item
                )),
                LiveCall::Dead => Outcome::refuted(format!("the test `{path}` has a call to `{}` only in code that cannot run", at.item)),
                LiveCall::None if in_syntax => Outcome::refuted(format!(
                    "the test `{path}` has no reachable direct call to `{}`. Semilla follows the direct calls and the closures of the test. It does not follow a call through a trait object or a function pointer",
                    at.item
                )),
                LiveCall::None => Outcome::refuted(format!("the test `{path}` does not call `{}`", at.item)),
            }
        }
        "no-io" | "calls-only" => {
            // A4: each entry of `calls` is a path of full segments. An empty entry or an entry
            // that is not a path allows nothing clear: the claim is malformed.
            let mut allowed: Vec<String> = Vec::new();
            if claim.op == "calls-only" {
                let entries: Vec<String> = match claim.args.get("calls") {
                    Some(serde_json::Value::Array(values)) => values
                        .iter()
                        .map(|value| value.as_str().map_or_else(|| value.to_string(), str::to_string))
                        .collect(),
                    Some(serde_json::Value::String(value)) => value.split(',').map(|part| part.trim().to_string()).collect(),
                    Some(other) => vec![other.to_string()],
                    None => Vec::new(),
                };
                for entry in entries {
                    let path = entry.strip_suffix("::").unwrap_or(&entry);
                    let valid = !path.is_empty()
                        && path.split("::").all(|segment| {
                            !segment.is_empty()
                                && !segment.starts_with(|c: char| c.is_ascii_digit())
                                && segment.chars().all(|c| c.is_alphanumeric() || c == '_')
                        });
                    if !valid {
                        return Outcome::malformed(format!(
                            "the entry `{entry}` of `calls` is not a path. Each entry is a path of full segments, for example `core` or `std::iter`. It allows the path itself and each path below it."
                        ));
                    }
                    allowed.push(path.to_string());
                }
            }
            let Some((facts, scope)) = &found else {
                return Outcome::new(ClaimStatus::Pending {
                    reason: "the external calls come from the MIR in the background check (phase 2)".into(),
                });
            };
            // `calls-only`: each path of the printed name (the type and the trait of
            // `<T as Trait>::f`, or the path of the function) must be below an allowed entry.
            // The printed path can be a re-export (`std::iter::Iterator::sum` is a function of
            // `core`). An entry can name the one path or the other: they are the same function.
            let allows =
                |entries: &[String], printed: &str, def: &str| calls_allow(entries, printed) || (!def.is_empty() && calls_allow(entries, def));
            let mut bad: Vec<String> = Vec::new();
            let mut unknown: Vec<String> = Vec::new();
            // `calls-only`: the entries that cover the calls and the drops outside the list.
            let mut missing: Option<BTreeSet<String>> = Some(BTreeSet::new());
            for (printed, (krate, def, item)) in &scope.externals {
                if claim.op == "calls-only" {
                    // `core` and `alloc` are always allowed (design 26.3). The crate that defines
                    // the function decides, as for `no-io`: a re-export in `std` changes nothing.
                    if matches!(krate.as_str(), "core" | "alloc") {
                        continue;
                    }
                    if !allows(&allowed, printed, def) {
                        bad.push(format!("`{printed}` {}", scope.place(item)));
                        let entries = calls_entries(printed);
                        match (&mut missing, entries.is_empty()) {
                            (Some(missing), false) => missing.extend(entries),
                            _ => missing = None,
                        }
                    }
                    continue;
                }
                match crate::scope::io_class(krate, def) {
                    crate::scope::Io::No => {}
                    crate::scope::Io::Yes => bad.push(format!("`{printed}` {}", scope.place(item))),
                    crate::scope::Io::NotExamined => unknown.push(printed.clone()),
                }
            }
            // A drop of a value of a `std` type runs the code of `std`: a `File` closes.
            for (ty, item) in &scope.std_drops {
                let fine = if claim.op == "calls-only" {
                    allowed.iter().any(|entry| crate::scope::has_prefix(ty, entry))
                } else {
                    crate::scope::io_class("std", ty) == crate::scope::Io::No
                };
                if !fine {
                    // D9: a type that only a call gives to generic code has the call as its
                    // cause. The body does not drop a value of it.
                    match scope.std_drop_calls.get(ty).filter(|_| !scope.std_drop_real.contains(ty)) {
                        Some((call, item)) => bad.push(format!("a call of `{call}` with the type `{ty}` {} (the call can run the code of this type of `std`: a trait impl or the destructor)", scope.place(item))),
                        None => bad.push(format!("a drop of a value of `{ty}` {}", scope.place(item))),
                    }
                    if let Some(missing) = &mut missing {
                        missing.insert(module_path(ty, false));
                    }
                }
            }
            if !bad.is_empty() && claim.op == "calls-only" {
                let mut outcome = Outcome::refuted(format!(
                    "external calls outside the list of `calls`: {} (calls to `core` and `alloc` are always allowed)",
                    list(&bad)
                ));
                // The complete list: the entries of the claim, and the missing entries. An entry
                // below another entry adds nothing. The list must pass the same check as a list
                // of the agent: if it does not, Semilla gives no list.
                let mut complete = allowed.clone();
                complete.extend(missing.unwrap_or_default());
                let all = complete.clone();
                let mut seen = BTreeSet::new();
                complete
                    .retain(|entry| seen.insert(entry.clone()) && !all.iter().any(|other| other != entry && crate::scope::has_prefix(entry, other)));
                // An entry that covers no call and no drop adds nothing (batch 5l, B2): an
                // entry of the agent for code that the function does not call, or for `core`.
                complete.retain(|entry| {
                    let covers = |path: &str| calls_heads(path).iter().any(|head| crate::scope::has_prefix(head, entry));
                    scope
                        .externals
                        .iter()
                        .any(|(printed, (krate, def, _))| !matches!(krate.as_str(), "core" | "alloc") && (covers(printed) || covers(def)))
                        || scope.std_drops.keys().any(|ty| crate::scope::has_prefix(ty, entry))
                });
                let covers = scope
                    .externals
                    .iter()
                    .all(|(printed, (krate, def, _))| matches!(krate.as_str(), "core" | "alloc") || allows(&complete, printed, def))
                    && scope
                        .std_drops
                        .keys()
                        .all(|ty| complete.iter().any(|entry| crate::scope::has_prefix(ty, entry)));
                if covers {
                    outcome.complete_calls = complete;
                }
                return outcome;
            }
            if !bad.is_empty() {
                return Outcome::refuted(format!(
                    "external calls: {} (a function of `std` outside the allow list of modules counts as I/O)",
                    list(&bad)
                ));
            }
            let mut more = Vec::new();
            if !unknown.is_empty() {
                more.push(format!(
                    "{} call(s) to crates that are not the standard library: {}",
                    unknown.len(),
                    quoted(&unknown)
                ));
            }
            let partial = !more.is_empty() || !scope.gaps.is_empty();
            let mut outcome = Outcome::verified(if partial { "partial" } else { "mir" }, Vec::new());
            let what = if claim.op == "no-io" {
                "no call to an I/O, process, network, or environment API in the code that can run (`core` and `alloc` do no I/O; `std` has an allow list of modules)"
            } else {
                "each call to another crate is below an allowed path; calls to `core` and `alloc` are always allowed"
            };
            outcome.after = Some(format!("{what}; {}", scope.text(facts, &more)));
            outcome
        }
        other => Outcome::malformed(format!("the verifier has no checker for `{other}`")),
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
