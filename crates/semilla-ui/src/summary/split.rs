//! The split hint of a group: parts of its items with no link between them.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use semilla_core::{Claim, Group};

use super::{contains_word, is_test_item};
use crate::ctx::{Ctx, last_segment};

/// The inputs of the split hint of one group.
struct SplitHint<'a> {
    ctx: &'a Ctx,
    group: &'a Group,
    claims: &'a [&'a Claim],
}

/// A split warning if the items of a group fall into parts with no link: no call edge, no
/// parent link, no name of one item in the claims of the other, and no fact that links them (a
/// fact links its entity, its affected bodies, and its sites). The parts come from the claims only:
/// the facts of one intent are not a reason for a split.
pub(super) fn split_hint(ctx: &Ctx, group: &Group, claims: &[&Claim]) -> Option<String> {
    SplitHint { ctx, group, claims }.hint()
}

/// The root of `index` in the union-find array `parent`, with path compression.
fn find(parent: &mut [usize], index: usize) -> usize {
    let mut root = index;
    while parent[root] != root {
        root = parent[root];
    }
    parent[index] = root;
    root
}

impl SplitHint<'_> {
    fn hint(&self) -> Option<String> {
        let items = self.claim_items();
        let fact_links = self.fact_links();
        if items.len() < 2 {
            return None;
        }
        let texts = self.item_texts(&items);
        let mut parts = self.linked_parts(&items, &texts, &fact_links);
        // A part with only test code belongs to the change that it tests, so it does not count.
        parts.retain(|_, part| !part.iter().all(|item| is_test_item(self.ctx, item) == Some(true)));
        // The call graph does not follow trait calls (for example `.parse()` to `from_str`), so parts
        // in one module can be linked. Only parts in different modules give the hint.
        let module = |item: &String| {
            let segments = semilla_syntax_free_split(item);
            // The first segment always stays; the last segment is the item.
            segments[..=segments.len().saturating_sub(2)]
                .iter()
                .take(2)
                .cloned()
                .collect::<Vec<_>>()
                .join("::")
        };
        let modules: Vec<BTreeSet<String>> = parts.values().map(|part| part.iter().map(module).collect()).collect();
        let separate = modules
            .iter()
            .enumerate()
            .any(|(a, left)| modules.iter().skip(a + 1).any(|right| left.is_disjoint(right)));
        (parts.len() > 1 && separate).then(|| {
            let text: Vec<String> = parts.values().map(|part| part.join(", ")).collect();
            format!(
                "This group has {} parts with no link in the call graph: {}. Think about a split.",
                parts.len(),
                text.join(" | ")
            )
        })
    }

    /// The items of the claims, each one time, in the order of the claims.
    fn claim_items(&self) -> Vec<String> {
        let mut items: Vec<String> = Vec::new();
        for claim in self.claims {
            if let Some(at) = &claim.at
                && !items.contains(&at.item)
            {
                items.push(at.item.clone());
            }
        }
        items
    }

    /// For each fact of the steps of the group: the items that the fact links.
    fn fact_links(&self) -> Vec<BTreeSet<String>> {
        self.ctx
            .data
            .report
            .steps
            .iter()
            .filter(|step| self.group.steps.contains(&step.step))
            .flat_map(|step| &step.facts)
            .map(|fact| {
                let mut members: BTreeSet<String> = fact.affected.iter().cloned().collect();
                members.extend(fact.at.iter().map(|at| at.item.clone()));
                members.extend(fact.sites.iter().flat_map(|group| group.sites.iter().map(|site| site.item.clone())));
                members
            })
            .collect()
    }

    /// For each item: the text of its claims, with their arguments and results.
    fn item_texts(&self, items: &[String]) -> Vec<String> {
        items
            .iter()
            .map(|item| {
                self.claims
                    .iter()
                    .filter(|claim| claim.at.as_ref().is_some_and(|at| &at.item == item))
                    .map(|claim| {
                        let result = self.ctx.results.get(&claim.id);
                        format!(
                            "{} {} {}",
                            Value::Object(claim.args.clone()),
                            result.and_then(|result| result.before.clone()).unwrap_or_default(),
                            result.and_then(|result| result.after.clone()).unwrap_or_default()
                        )
                    })
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .collect()
    }

    /// True if a call edge, a parent link, a name in the claim text, or a fact links two items.
    fn linked(&self, items: &[String], texts: &[String], fact_links: &[BTreeSet<String>], (a, b): (usize, usize)) -> bool {
        let callees = &self.ctx.callees;
        callees.get(&items[a]).is_some_and(|out| out.contains(&items[b]))
            || callees.get(&items[b]).is_some_and(|out| out.contains(&items[a]))
            || items[b].starts_with(&format!("{}::", items[a]))
            || items[a].starts_with(&format!("{}::", items[b]))
            || contains_word(&texts[a], last_segment(&items[b]))
            || contains_word(&texts[b], last_segment(&items[a]))
            || fact_links
                .iter()
                .any(|members| members.contains(&items[a]) && members.contains(&items[b]))
    }

    /// The parts of the items: the linked items are in one part. The key is the root index.
    fn linked_parts(&self, items: &[String], texts: &[String], fact_links: &[BTreeSet<String>]) -> BTreeMap<usize, Vec<String>> {
        let mut parent: Vec<usize> = (0..items.len()).collect();
        let pairs = (0..items.len()).flat_map(|a| ((a + 1)..items.len()).map(move |b| (a, b)));
        for (a, b) in pairs.filter(|&pair| self.linked(items, texts, fact_links, pair)) {
            let (ra, rb) = (find(&mut parent, a), find(&mut parent, b));
            parent[ra] = rb;
        }
        let mut parts: BTreeMap<usize, Vec<String>> = BTreeMap::new();
        for (index, item) in items.iter().enumerate() {
            let root = find(&mut parent, index);
            parts.entry(root).or_default().push(item.clone());
        }
        parts
    }
}

/// Splits an item path at `::`, but not inside `<…>`.
fn semilla_syntax_free_split(path: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let (mut depth, mut current) = (0i32, String::new());
    let mut chars = path.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '<' => depth += 1,
            '>' => depth -= 1,
            ':' if depth == 0 && chars.peek() == Some(&':') => {
                chars.next();
                parts.push(std::mem::take(&mut current));
                continue;
            }
            _ => {}
        }
        current.push(c);
    }
    parts.push(current);
    parts
}
