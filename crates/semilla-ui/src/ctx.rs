//! The UI data with derived lookups. The router builds it one time.

use std::collections::{BTreeMap, HashMap, HashSet};

use semilla_core::view::{FlowGraph, FlowKind, GraphEdgeKind, GraphNode, TreeNode};
use semilla_core::{Category, Claim, ClaimResult, Group, Role, Step, Subgroup, ops};

use crate::{SourcePair, UiData, review};

/// The ID of a group for steps that no group contains.
pub(crate) const UNGROUPED: &str = "ungrouped";

/// A subgroup with its ID. The ID is `Subgroup.id` when it is not empty. Else it is
/// `<group>:<n>`, where `n` is the position of the subgroup in the group, in the order of the
/// change set.
#[derive(Clone, Debug)]
pub struct SubgroupRef {
    pub id: String,
    pub subgroup: Subgroup,
    /// True if the UI made this subgroup for claims without a subgroup.
    pub synthetic: bool,
}

/// The UI data and the lookups that the API uses.
pub struct Ctx {
    pub data: UiData,
    /// The groups, with a synthetic group for steps without a group.
    pub groups: Vec<Group>,
    pub synthetic_groups: Vec<String>,
    pub subgroups: Vec<SubgroupRef>,
    pub results: HashMap<String, ClaimResult>,
    pub claim_step: HashMap<String, usize>,
    pub step_group: HashMap<usize, String>,
    pub claim_subgroup: HashMap<String, String>,
    /// The review hash of each claim (design section 11.8).
    pub claim_hashes: HashMap<String, String>,
    pub graph_index: HashMap<String, usize>,
    /// Call edges: caller -> callees.
    pub callees: BTreeMap<String, Vec<String>>,
    /// Call edges: callee -> callers.
    pub callers: BTreeMap<String, Vec<String>>,
    /// Tree node ID -> the child indexes from the root.
    pub tree_index: HashMap<String, Vec<usize>>,
}

/// The subgroups with their IDs. Each claim goes into its first subgroup. Claims without a
/// subgroup go into a synthetic subgroup of their group.
#[derive(Default)]
struct SubgroupIndex {
    subgroups: Vec<SubgroupRef>,
    claim_subgroup: HashMap<String, String>,
    used: HashSet<String>,
}

impl SubgroupIndex {
    /// Marks `id` as used. A `~` follows an ID that is in use until the ID is new.
    fn unique(&mut self, mut id: String) -> String {
        while self.used.contains(&id) {
            id.push('~');
        }
        self.used.insert(id.clone());
        id
    }

    /// The subgroups of the change set.
    fn stored(&mut self, stored: &[Subgroup]) {
        let mut counters: HashMap<String, usize> = HashMap::new();
        for subgroup in stored {
            let counter = counters.entry(subgroup.group.clone()).or_insert(0);
            let fallback = format!("{}:{}", subgroup.group, counter);
            *counter += 1;
            // The ID of the data, if it has one. Old data has no ID: then `<group>:<n>`.
            // A second subgroup with the same ID also gets the fallback.
            let id = if subgroup.id.is_empty() || self.used.contains(&subgroup.id) {
                fallback
            } else {
                subgroup.id.clone()
            };
            let id = self.unique(id);
            for claim in &subgroup.claims {
                self.claim_subgroup.entry(claim.clone()).or_insert_with(|| id.clone());
            }
            self.subgroups.push(SubgroupRef {
                id,
                subgroup: subgroup.clone(),
                synthetic: false,
            });
        }
    }

    /// A synthetic subgroup for the claims of each group with no subgroup.
    fn loose(&mut self, data: &UiData, groups: &[Group]) {
        for group in groups {
            let loose: Vec<String> = group
                .steps
                .iter()
                .filter_map(|index| data.changeset.steps.iter().find(|step| step.index == *index))
                .flat_map(|step| step.claims.iter())
                .filter(|claim| !self.claim_subgroup.contains_key(&claim.id))
                .map(|claim| claim.id.clone())
                .collect();
            if loose.is_empty() {
                continue;
            }
            let id = self.unique(format!("{}:loose", group.id));
            for claim in &loose {
                self.claim_subgroup.insert(claim.clone(), id.clone());
            }
            self.subgroups.push(SubgroupRef {
                id: id.clone(),
                subgroup: Subgroup {
                    id,
                    group: group.id.clone(),
                    role: Role::Custom,
                    title: "Claims without a subgroup".to_string(),
                    why: String::new(),
                    claims: loose,
                    edited: false,
                    new_claims: Vec::new(),
                },
                synthetic: true,
            });
        }
    }
}

impl Ctx {
    #[must_use]
    pub fn new(data: UiData) -> Ctx {
        let results = Self::claim_results(&data);
        let claim_step = Self::claim_steps(&data);
        let (groups, step_group, synthetic_groups) = Self::grouped(&data);
        let mut index = SubgroupIndex::default();
        index.stored(&data.changeset.subgroups);
        index.loose(&data, &groups);
        let SubgroupIndex {
            subgroups, claim_subgroup, ..
        } = index;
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

        let mut ctx = Ctx {
            data,
            groups,
            synthetic_groups,
            subgroups,
            results,
            claim_step,
            step_group,
            claim_subgroup,
            claim_hashes: HashMap::new(),
            graph_index,
            callees: callee_map,
            callers,
            tree_index,
        };
        let hashes = ctx
            .all_claims()
            .map(|(_, claim)| (claim.id.clone(), review::claim_hash(&ctx, claim)))
            .collect();
        ctx.claim_hashes = hashes;
        ctx
    }

    /// The result of each claim. A later result of the same claim replaces an earlier one.
    fn claim_results(data: &UiData) -> HashMap<String, ClaimResult> {
        let mut results = HashMap::new();
        for step in &data.report.steps {
            for result in &step.claims {
                results.insert(result.claim.clone(), result.clone());
            }
        }
        results
    }

    /// The step of each claim.
    fn claim_steps(data: &UiData) -> HashMap<String, usize> {
        let mut claim_step = HashMap::new();
        for step in &data.changeset.steps {
            for claim in &step.claims {
                claim_step.insert(claim.id.clone(), step.index);
            }
        }
        claim_step
    }

    /// The groups, the group of each step, and the synthetic groups. Steps without a group go
    /// into a synthetic group.
    fn grouped(data: &UiData) -> (Vec<Group>, HashMap<usize, String>, Vec<String>) {
        let mut groups = data.changeset.groups.clone();
        let mut step_group = HashMap::new();
        for group in &groups {
            for step in &group.steps {
                step_group.entry(*step).or_insert_with(|| group.id.clone());
            }
        }
        let loose: Vec<usize> = data
            .changeset
            .steps
            .iter()
            .map(|step| step.index)
            .filter(|index| !step_group.contains_key(index))
            .collect();
        let mut synthetic_groups = Vec::new();
        if !loose.is_empty() {
            for index in &loose {
                step_group.insert(*index, UNGROUPED.to_string());
            }
            groups.push(Group {
                id: UNGROUPED.to_string(),
                title: "Steps without a group".to_string(),
                kind: semilla_core::GroupKind::Change,
                why: "The agent did not put these steps in a group.".to_string(),
                steps: loose,
            });
            synthetic_groups.push(UNGROUPED.to_string());
        }
        (groups, step_group, synthetic_groups)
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

    /// All claims with their steps, in step order.
    pub fn all_claims(&self) -> impl Iterator<Item = (&Step, &Claim)> {
        self.data
            .changeset
            .steps
            .iter()
            .flat_map(|step| step.claims.iter().map(move |claim| (step, claim)))
    }

    #[must_use]
    pub fn claim(&self, id: &str) -> Option<&Claim> {
        self.data.changeset.claim(id).map(|(_, claim)| claim)
    }

    #[must_use]
    pub fn group(&self, id: &str) -> Option<&Group> {
        self.groups.iter().find(|group| group.id == id)
    }

    #[must_use]
    pub fn subgroup(&self, id: &str) -> Option<&SubgroupRef> {
        self.subgroups.iter().find(|subgroup| subgroup.id == id)
    }

    /// The claim IDs of a group, in step order.
    #[must_use]
    pub fn group_claims(&self, group: &str) -> Vec<String> {
        self.all_claims()
            .filter(|(step, _)| self.step_group.get(&step.index).map(String::as_str) == Some(group))
            .map(|(_, claim)| claim.id.clone())
            .collect()
    }

    /// The group of a claim.
    pub fn claim_group(&self, claim: &str) -> Option<&str> {
        self.claim_step.get(claim).and_then(|step| self.step_group.get(step)).map(String::as_str)
    }

    /// The category of a claim (design 35). The verifier result has priority. A verified claim
    /// with no category in its result gets the category of the rule table. Other claims have
    /// no category.
    #[must_use]
    pub fn claim_category(&self, claim: &Claim) -> Option<Category> {
        let result = self.results.get(&claim.id)?;
        result.category.or_else(|| {
            if result.status.is_verified() {
                ops::op(&claim.op).and_then(|info| info.category)
            } else {
                None
            }
        })
    }

    /// True if the claim is verified.
    #[must_use]
    pub fn is_verified(&self, claim: &Claim) -> bool {
        self.results.get(&claim.id).is_some_and(|result| result.status.is_verified())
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

    /// The flow view that shows a node: the frame of the function, then a frame that contains
    /// the anchor, then a frame with a node at the anchor.
    #[must_use]
    pub fn flow_for(&self, id: &str) -> Option<&FlowGraph> {
        let flows = &self.data.flows;
        flows
            .iter()
            .find(|flow| flow.function == id)
            .or_else(|| {
                flows
                    .iter()
                    .filter(|flow| id.starts_with(&format!("{}/", flow.function)))
                    .max_by_key(|flow| flow.function.len())
            })
            .or_else(|| {
                // A stub points to code outside its frame, so it does not count.
                flows.iter().find(|flow| {
                    flow.nodes
                        .iter()
                        .any(|node| node.kind != FlowKind::Stub && node.anchor.as_deref() == Some(id))
                })
            })
    }

    /// The function that has a flow view for this node, if one exists.
    #[must_use]
    pub fn flow_function(&self, id: &str) -> Option<String> {
        self.flow_for(id).map(|flow| flow.function.clone())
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

/// The display label of a role.
pub(crate) fn role_label(role: Role) -> &'static str {
    match role {
        Role::Interface => "Interface",
        Role::Core => "Core logic",
        Role::Tests => "Tests",
        Role::Config => "Config",
        Role::Propagation => "Propagation",
        Role::Mechanical => "Mechanical",
        Role::Docs => "Docs",
        Role::Custom => "Custom",
    }
}

/// The label of the category of a claim in a badge (design 35). A claim with no category
/// shows "unknown".
pub(crate) fn category_label(category: Option<Category>) -> &'static str {
    category.map_or("unknown", Category::name)
}
