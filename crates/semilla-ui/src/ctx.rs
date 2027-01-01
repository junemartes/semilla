//! The UI data with derived lookups. The router builds it one time.

use std::collections::{BTreeMap, HashMap};

use semilla_core::Group;
use semilla_core::view::{GraphEdgeKind, GraphNode, GraphNodeKind, TreeNode};

use crate::{SourcePair, UiData};

/// The ID of a group for steps that no group contains.
pub(crate) const UNGROUPED: &str = "ungrouped";

/// The UI data and the lookups that the API uses.
pub struct Ctx {
    pub data: UiData,
    /// The groups, with a synthetic group for steps without a group.
    pub groups: Vec<Group>,
    pub graph_index: HashMap<String, usize>,
    /// Call edges: caller -> callees.
    pub callees: BTreeMap<String, Vec<String>>,
    /// Call edges: callee -> callers.
    pub callers: BTreeMap<String, Vec<String>>,
    /// Tree node ID -> the child indexes from the root.
    pub tree_index: HashMap<String, Vec<usize>>,
}

impl Ctx {
    #[must_use]
    pub fn new(data: UiData) -> Ctx {
        let graph_index = data
            .graph
            .nodes
            .iter()
            .enumerate()
            .map(|(index, node)| (node.id.clone(), index))
            .collect();
        let (callee_map, callers) = Self::call_maps(&data);
        let mut tree_index = HashMap::new();
        index_tree(&data.tree, &mut Vec::new(), &mut tree_index);
        Ctx {
            groups: Self::grouped(&data),
            data,
            graph_index,
            callees: callee_map,
            callers,
            tree_index,
        }
    }

    /// The groups of the change set. Steps without a group go into a synthetic group.
    fn grouped(data: &UiData) -> Vec<Group> {
        let mut groups = data.changeset.groups.clone();
        let loose: Vec<usize> = data
            .changeset
            .steps
            .iter()
            .map(|step| step.index)
            .filter(|index| !groups.iter().any(|group| group.steps.contains(index)))
            .collect();
        if !loose.is_empty() {
            groups.push(Group {
                id: UNGROUPED.to_string(),
                title: "Steps without a group".to_string(),
                kind: semilla_core::GroupKind::Change,
                why: "The agent did not put these steps in a group.".to_string(),
                steps: loose,
            });
        }
        groups
    }

    /// The call edges: caller -> callees, and callee -> callers.
    fn call_maps(data: &UiData) -> (BTreeMap<String, Vec<String>>, BTreeMap<String, Vec<String>>) {
        let mut callee_map: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut callers: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for edge in data.graph.edges.iter().filter(|edge| edge.kind == GraphEdgeKind::Call) {
            let out = callee_map.entry(edge.from.clone()).or_default();
            if !out.contains(&edge.to) {
                out.push(edge.to.clone());
            }
            let into = callers.entry(edge.to.clone()).or_default();
            if !into.contains(&edge.from) {
                into.push(edge.from.clone());
            }
        }
        (callee_map, callers)
    }

    #[must_use]
    pub fn graph_node(&self, id: &str) -> Option<&GraphNode> {
        self.graph_index.get(id).map(|index| &self.data.graph.nodes[*index])
    }

    #[must_use]
    pub fn tree_node(&self, id: &str) -> Option<&TreeNode> {
        let path = self.tree_index.get(id)?;
        let mut node = &self.data.tree;
        for index in path {
            node = &node.children[*index];
        }
        Some(node)
    }

    /// The parent of a tree node.
    #[must_use]
    pub fn tree_parent(&self, id: &str) -> Option<&TreeNode> {
        let path = self.tree_index.get(id)?;
        let (_, parent) = path.split_last()?;
        let mut node = &self.data.tree;
        for index in parent {
            node = &node.children[*index];
        }
        Some(node)
    }

    /// The source pair of a node: the exact anchor text, then the item of the anchor.
    #[must_use]
    pub fn source(&self, id: &str) -> Option<(&str, &SourcePair)> {
        if let Some((key, pair)) = self.data.sources.get_key_value(id) {
            return Some((key.as_str(), pair));
        }
        let item = item_of(id);
        self.data.sources.get_key_value(item).map(|(key, pair)| (key.as_str(), pair))
    }

    /// The file of an item: the file of its graph node, or of the nearest ancestor with a file.
    /// An item that is not in the graph (for example the old name of a rename) uses the nearest
    /// prefix of its path that is in the graph.
    #[must_use]
    pub fn item_file(&self, item: &str) -> Option<String> {
        let mut path = item_of(item);
        loop {
            if self.graph_node(path).is_some() {
                return self
                    .graph_ancestors(path)
                    .iter()
                    .rev()
                    .find_map(|id| self.graph_node(id).and_then(|node| node.file.clone()));
            }
            path = path.rsplit_once("::")?.0;
        }
    }

    /// The nearest module or crate of an item in the graph. Without a graph node, the item path
    /// without its type and function segments.
    #[must_use]
    pub fn module_of(&self, item: &str) -> String {
        let ancestors = self.graph_ancestors(item);
        if let Some(module) = ancestors.iter().rev().skip(1).find(|id| {
            self.graph_node(id)
                .is_some_and(|node| matches!(node.kind, GraphNodeKind::Module | GraphNodeKind::Crate))
        }) {
            return module.clone();
        }
        let segments: Vec<&str> = item.split("::").collect();
        let lower = segments
            .iter()
            .take_while(|segment| !segment.starts_with(|c: char| c.is_ascii_uppercase()))
            .count();
        // The first segment always stays. With no segment of a type or a function, the last
        // segment is the item, so it goes.
        let item = usize::from(lower == segments.len());
        let keep = 1 + lower.saturating_sub(1 + item);
        segments[..keep.min(segments.len())].join("::")
    }

    /// The breadcrumb of graph node IDs, from the crate to the node.
    #[must_use]
    pub fn graph_ancestors(&self, id: &str) -> Vec<String> {
        let mut chain = Vec::new();
        let mut current = self.graph_node(id);
        while let Some(node) = current {
            if chain.contains(&node.id) {
                break;
            }
            chain.push(node.id.clone());
            current = node.parent.as_deref().and_then(|parent| self.graph_node(parent));
        }
        chain.reverse();
        chain
    }
}

fn index_tree(node: &TreeNode, path: &mut Vec<usize>, out: &mut HashMap<String, Vec<usize>>) {
    out.entry(node.id.clone()).or_insert_with(|| path.clone());
    for (index, child) in node.children.iter().enumerate() {
        path.push(index);
        index_tree(child, path, out);
        path.pop();
    }
}

/// The item part of an anchor text: the text before the first `/`.
pub(crate) fn item_of(id: &str) -> &str {
    id.split('/').next().unwrap_or(id)
}

/// The last segment of an item path, for example `total` for `cart::Cart::total`.
pub(crate) fn last_segment(id: &str) -> &str {
    item_of(id).rsplit("::").next().unwrap_or(id)
}

/// True if the node `id` contains the anchor text `anchor`: the same node, a node inside the
/// item, or an item inside the module or crate.
pub(crate) fn contains(id: &str, anchor: &str) -> bool {
    anchor == id
        || anchor
            .strip_prefix(id)
            .is_some_and(|rest| rest.starts_with('/') || (!id.contains('/') && rest.starts_with("::")))
}
