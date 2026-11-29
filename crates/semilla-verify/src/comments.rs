//! The comments of the changed items (design 58). A fact with an edit in the body or the
//! declaration of an item gets the comments of each node from the changed node up to the
//! item. This is the last pass of a step. It adds the comments to the facts. It changes no
//! other part of a fact, it makes no fact, and it rejects no step.

use std::collections::BTreeMap;

use semilla_syntax::comments::{Attach, FileComments, Step};
use semilla_syntax::rs::{Edition, SyntaxElement};
use semilla_syntax::{Item, Node, Workspace};

mod pass;

pub(crate) use pass::apply;

const OLD: usize = 0;
const NEW: usize = 1;

/// One tree of the step, with the comments of the files that the pass reads.
struct Tree<'a> {
    workspace: &'a Workspace,
    files: BTreeMap<String, Option<FileComments>>,
    /// The path of the item that starts at a position: (file, line, column).
    names: BTreeMap<(&'a str, usize, usize), &'a str>,
}

impl<'a> Tree<'a> {
    fn new(workspace: &'a Workspace) -> Tree<'a> {
        let mut names: BTreeMap<(&str, usize, usize), &str> = BTreeMap::new();
        for item in workspace.items.values() {
            names
                .entry((item.file.as_str(), item.line_start, item.col_start))
                .or_insert(item.path.as_str());
        }
        Tree {
            workspace,
            files: BTreeMap::new(),
            names,
        }
    }

    /// The comments of a Rust file of the tree.
    fn file(&mut self, name: &str) -> Option<&FileComments> {
        if !self.files.contains_key(name) {
            let comments = self
                .workspace
                .rust_files
                .get(name)
                .map(|text| FileComments::new(text, self.workspace.editions.get(name).copied().unwrap_or(Edition::Edition2021)));
            self.files.insert(name.to_string(), comments);
        }
        self.files.get(name).and_then(Option::as_ref)
    }

    /// The path from a place of the tree (an item, or a node of an item) up to the item of
    /// the place.
    fn path(&mut self, item: &Item, node: Option<&Node>) -> Option<Vec<Step>> {
        let file = self.file(&item.file)?;
        let in_item = |element: &SyntaxElement| {
            let line = file.pos(usize::from(element.text_range().start())).0;
            item.line_start <= line && line <= item.line_end
        };
        // Design 58.3: the path goes up from the node to the item of the place.
        let end = (item.line_start, item.col_start);
        match node.and_then(|node| file.element(node.start, node.end)).filter(in_item) {
            Some(element) => file.path(&element, Some(end)),
            None => file.path(&file.node_at(end)?, Some(end)),
        }
    }
}

/// One comment of a path, before its state is known.
#[derive(Clone)]
struct Found {
    file: String,
    unit: usize,
    attach: Attach,
    /// The name of the node: the path of an item, or `None` for a node with no name.
    name: Option<String>,
    /// The first line of the code of the node.
    line: usize,
    /// True if the step removed the node (an edit with no new side).
    removed: bool,
}

/// The owner of a path: the item of the syntax tree that has the node, or the inner docs of
/// the file of a module. The units of the old owner and of the new owner are a pair list.
#[derive(Clone)]
struct Owner {
    file: String,
    /// The offset of the item, or `None` for the inner docs of a file.
    offset: Option<usize>,
    /// The path of the item, if Semilla has an item at the node.
    name: Option<String>,
    /// Each unit of the owner, in source order.
    units: Vec<usize>,
}

/// The comments of the paths of one fact on one side, from the item down to the changed node.
#[derive(Default)]
struct SidePaths {
    found: Vec<Found>,
    owners: Vec<Owner>,
}

impl SidePaths {
    fn add(&mut self, tree: &mut Tree, item: &Item, node: Option<&Node>, removed: bool) {
        let Some(path) = tree.path(item, node) else { return };
        let names = &tree.names;
        let Some(file) = tree.files.get(&item.file).and_then(Option::as_ref) else {
            return;
        };
        let starts: Vec<(usize, usize)> = path.iter().map(|step| file.pos(step.offset)).collect();
        for (step, (line, column)) in path.iter().zip(&starts).rev() {
            let name = names.get(&(item.file.as_str(), *line, *column)).map(std::string::ToString::to_string);
            for (attach, unit) in &step.units {
                if !self.found.iter().any(|known| known.file == item.file && known.unit == *unit) {
                    self.found.push(Found {
                        file: item.file.clone(),
                        unit: *unit,
                        attach: *attach,
                        name: name.clone(),
                        line: step.line,
                        removed,
                    });
                }
            }
        }
        if let Some((step, (line, column))) = path.last().zip(starts.last()).filter(|(step, _)| step.item)
            && !self
                .owners
                .iter()
                .any(|owner| owner.file == item.file && owner.offset == Some(step.offset))
        {
            let name = names.get(&(item.file.as_str(), *line, *column)).map(std::string::ToString::to_string);
            self.owners.push(Owner {
                file: item.file.clone(),
                offset: Some(step.offset),
                name,
                units: file.item_units(step),
            });
        }
        // Design 58.1: a module with a file has the inner docs of the file.
        if node.is_none() && item.kind == semilla_syntax::ItemKind::Mod {
            self.add_module(tree, &item.path, removed);
        }
    }

    /// Adds the inner docs of the file of a module (design 58.1). A crate root is a module
    /// with a file and with no `mod` line.
    fn add_module(&mut self, tree: &mut Tree, module: &str, removed: bool) {
        let Some(file) = tree.workspace.module_files.get(module).cloned() else {
            return;
        };
        let Some(unit) = tree.file(&file).and_then(FileComments::inner_docs) else {
            return;
        };
        if !self.found.iter().any(|known| known.file == file && known.unit == unit) {
            self.found.push(Found {
                file: file.clone(),
                unit,
                attach: Attach::Docs,
                name: Some(module.to_string()),
                line: 1,
                removed,
            });
            self.owners.push(Owner {
                file,
                offset: None,
                name: Some(module.to_string()),
                units: vec![unit],
            });
        }
    }
}

/// The place text of a comment: ``docs of `shop::price` ``, `comment above line 4`.
fn place(found: &Found, unit_line: usize, old: bool, was: bool) -> String {
    let word = if found.attach == Attach::Docs { "docs" } else { "comment" };
    let was = if was { " that was" } else { "" };
    let line = |line: usize| {
        if found.removed {
            format!("the removed code at old line {line}")
        } else if old {
            format!("old line {line}")
        } else {
            format!("line {line}")
        }
    };
    let node = match &found.name {
        Some(name) => format!("`{name}`"),
        None => line(found.line),
    };
    match found.attach {
        Attach::Docs if found.name.is_some() => format!("{word}{was} of {node}"),
        Attach::Docs => format!("{word}{was} at {node}"),
        Attach::Attributes if found.name.is_some() => format!("{word}{was} in the attributes of {node}"),
        Attach::Attributes => format!("{word}{was} in the attributes at {node}"),
        Attach::Above => format!("{word}{was} above {node}"),
        Attach::LineEnd => format!("{word}{was} at the end of {}", line(unit_line)),
    }
}

/// A unit of a file: the file and the index of the unit.
type UnitKey = (String, usize);
/// A part of a unit: the file, the index of the unit, and the index of the part.
type PartKey = (String, usize, usize);

/// The pairs of the parts of the comments of one fact (design 58.4): `to[OLD]` gives the new
/// part of an old part, `to[NEW]` gives the old part of a new part.
#[derive(Default)]
struct Pairs {
    to: [BTreeMap<PartKey, PartKey>; 2],
}

/// The comments that the pairs of their parts link with one comment, on the two sides.
struct Group {
    units: [Vec<UnitKey>; 2],
    /// True if each part of each comment of the group has a pair: the step has no edit in a
    /// comment of the group.
    full: bool,
}

impl Pairs {
    /// The group of a comment.
    fn group(&self, side: usize, key: &UnitKey, part_count: &impl Fn(usize, &UnitKey) -> usize) -> Group {
        let mut group = Group {
            units: [Vec::new(), Vec::new()],
            full: true,
        };
        group.units[side].push(key.clone());
        let mut next = vec![(side, key.clone())];
        while let Some((side, key)) = next.pop() {
            for part in 0..part_count(side, &key) {
                match self.to[side].get(&(key.0.clone(), key.1, part)) {
                    Some((file, unit, _)) => {
                        let other = (file.clone(), *unit);
                        if !group.units[1 - side].contains(&other) {
                            group.units[1 - side].push(other.clone());
                            next.push((1 - side, other));
                        }
                    }
                    None => group.full = false,
                }
            }
        }
        group
    }
}

/// The ranges of the paired comments of each item pair.
type PairedRanges = BTreeMap<(String, Option<usize>, String, Option<usize>), Vec<((usize, usize), (usize, usize))>>;
