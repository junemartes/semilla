//! The local renames of a body pair: the votes of the leaf pairs whose only differences
//! are names that the two sides bind.

use std::collections::{BTreeMap, BTreeSet};

use super::{StatementLists, Stmt, tokens};

/// The votes for each pair of an old name and a new name. `None` if the votes are above
/// the `budget` of scored pairs.
pub(super) fn rename_votes(
    old: &[Stmt<'_>],
    new: &[Stmt<'_>],
    old_keys: &[String],
    old_bound: &BTreeSet<String>,
    new_bound: &BTreeSet<String>,
    budget: &mut usize,
) -> Option<BTreeMap<(String, String), usize>> {
    // Only the statements whose text the other side does not have can vote.
    let old_texts: BTreeSet<&str> = old_keys.iter().map(String::as_str).collect();
    let new_texts: BTreeSet<&str> = new.iter().filter(|stmt| stmt.leaf).map(|stmt| stmt.node.text.as_str()).collect();
    let mut groups: BTreeMap<(&str, usize), StatementLists<'_>> = BTreeMap::new();
    for (o, stmt) in old
        .iter()
        .enumerate()
        .filter(|(o, stmt)| stmt.leaf && !new_texts.contains(old_keys[*o].as_str()))
    {
        let list: Vec<&str> = tokens(&old_keys[o]);
        groups.entry((stmt.node.kind, list.len())).or_default().0.push(list);
    }
    for stmt in new.iter().filter(|stmt| stmt.leaf && !old_texts.contains(stmt.node.text.as_str())) {
        let list: Vec<&str> = tokens(&stmt.node.text);
        if let Some(entry) = groups.get_mut(&(stmt.node.kind, list.len())) {
            entry.1.push(list);
        }
    }
    let mut votes: BTreeMap<(String, String), usize> = BTreeMap::new();
    for (olds, news) in groups.values() {
        let pairs = olds.len() * news.len();
        if pairs > *budget {
            return None;
        }
        *budget -= pairs;
        for a in olds {
            for b in news {
                let differ: Vec<(&str, &str)> = a.iter().zip(b).filter(|(x, y)| x != y).map(|(x, y)| (*x, *y)).collect();
                if !differ.is_empty() && differ.iter().all(|(x, y)| old_bound.contains(*x) && new_bound.contains(*y)) {
                    for (x, y) in differ {
                        *votes.entry((x.to_string(), y.to_string())).or_default() += 1;
                    }
                }
            }
        }
    }
    Some(votes)
}

/// The renames of the votes, from the most votes. A rename holds only if the old name is
/// not in the new body and the new name is not in the old body.
pub(super) fn pick_renames(
    votes: BTreeMap<(String, String), usize>,
    old_words: &BTreeSet<String>,
    new_words: &BTreeSet<&str>,
) -> BTreeMap<String, String> {
    let mut renames: BTreeMap<String, String> = BTreeMap::new();
    let mut ranked: Vec<((String, String), usize)> = votes.into_iter().collect();
    ranked.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    let mut used: BTreeSet<String> = BTreeSet::new();
    for ((x, y), _) in ranked {
        if renames.contains_key(&x) || used.contains(&y) || new_words.contains(x.as_str()) || old_words.contains(&y) {
            continue;
        }
        used.insert(y.clone());
        renames.insert(x, y);
    }
    renames
}
