//! The groups of the changed nodes that work together.
//!
//! A search for the best modularity joins two groups while a join has a gain. All weights are
//! whole numbers, so two equal gains are exactly equal and the order of the input decides.

use std::collections::HashMap;

/// Two nodes or two groups. The first number is less than the second number.
type Pair = [usize; 2];

/// A sum for each pair, in the order in which the pairs came.
#[derive(Default)]
struct Sums {
    places: HashMap<Pair, usize>,
    sums: Vec<(Pair, u64)>,
}

/// The uses between the nodes.
#[derive(Default)]
pub(super) struct Weights(Sums);

/// The state of the search.
struct Search {
    weights: Sums,
    /// The sum of the weights of each node.
    degrees: HashMap<usize, u64>,
    total: u64,
    /// The nodes of each group, in their order. The groups are in the order of their first node.
    groups: Vec<Vec<usize>>,
}

/// A join of two groups. The greatest join comes first.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Join {
    /// The gain of the modularity, times two times the square of the total weight.
    gain: i128,
    weight: u64,
    /// The first node of the two groups wins when all else is equal.
    first: std::cmp::Reverse<usize>,
}

impl Sums {
    fn add(&mut self, a: usize, b: usize, weight: u64) {
        let pair = [a.min(b), a.max(b)];
        let place = *self.places.entry(pair).or_insert_with(|| {
            self.sums.push((pair, 0));
            self.sums.len() - 1
        });
        // The caller limits each weight, and a pair comes one time for each use in a text.
        self.sums[place].1 += weight;
    }

    fn get(&self, a: usize, b: usize) -> u64 {
        self.places.get(&[a.min(b), a.max(b)]).map_or(0, |&place| self.sums[place].1)
    }
}

impl Weights {
    /// The most uses of one pair that count.
    const MOST: u64 = 9;
    /// The weight of a pair with a relation. Each use adds one.
    const RELATION: u64 = 3;

    /// Adds some uses between two different nodes.
    pub(super) fn add(&mut self, a: usize, b: usize, uses: u64) {
        self.0.add(a, b, uses);
    }

    /// The groups of the nodes. The nodes are in the order of their numbers.
    pub(super) fn into_groups(mut self, nodes: impl Iterator<Item = usize>) -> Vec<Vec<usize>> {
        for (_, uses) in &mut self.0.sums {
            *uses = Self::RELATION + (*uses).min(Self::MOST);
        }
        let mut degrees: HashMap<usize, u64> = HashMap::new();
        let ends = self.0.sums.iter().flat_map(|&(pair, weight)| pair.map(|node| (node, weight)));
        ends.for_each(|(node, weight)| *degrees.entry(node).or_default() += weight);
        let mut search = Search {
            total: self.0.sums.iter().map(|(_, weight)| weight).sum(),
            weights: self.0,
            degrees,
            groups: nodes.map(|node| vec![node]).collect(),
        };
        while let Some([a, b]) = search.best() {
            search.join(a, b);
        }
        search.end()
    }
}

impl Search {
    /// The most nodes in one group.
    const SIZE: usize = 9;

    /// The join with the best gain, if a join has a gain.
    fn best(&self) -> Option<Pair> {
        let nodes = self
            .groups
            .iter()
            .enumerate()
            .flat_map(|(group, nodes)| nodes.iter().map(move |&node| (node, group)));
        let group_of: HashMap<usize, usize> = nodes.collect();
        let mut between = Sums::default();
        let pairs = self.weights.sums.iter().map(|&(pair, weight)| (pair.map(|node| group_of[&node]), weight));
        pairs.filter(|([a, b], _)| a != b).for_each(|([a, b], weight)| between.add(a, b, weight));
        let joins = between
            .sums
            .iter()
            .filter(|([a, b], _)| self.groups[*a].len() + self.groups[*b].len() <= Self::SIZE);
        let joins = joins
            .map(|&(pair, weight)| (self.value(pair, weight), pair))
            .filter(|(join, _)| join.gain > 0);
        // The first of the best joins wins.
        let best = joins.reduce(|best, next| if next.0 > best.0 { next } else { best });
        best.map(|(_, pair)| pair)
    }

    fn value(&self, pair: Pair, weight: u64) -> Join {
        let degree = |group: usize| {
            self.groups[group]
                .iter()
                .filter_map(|node| self.degrees.get(node))
                .copied()
                .map(i128::from)
                .sum::<i128>()
        };
        Join {
            // Each number is at most the total, which has 64 bits.
            gain: 2 * i128::from(weight) * i128::from(self.total) - degree(pair[0]) * degree(pair[1]),
            weight,
            first: std::cmp::Reverse(self.groups[pair[0]][0]),
        }
    }

    /// Puts group `b` in group `a`, which is before it.
    fn join(&mut self, a: usize, b: usize) {
        let nodes = self.groups.remove(b);
        self.groups[a].extend(nodes);
        self.groups[a].sort_unstable();
    }

    /// The groups, after each node alone goes to the group that it works with most.
    fn end(mut self) -> Vec<Vec<usize>> {
        let alone: Vec<usize> = self.groups.iter().filter(|group| group.len() == 1).map(|group| group[0]).collect();
        for node in alone {
            self.move_alone(node);
        }
        self.groups
    }

    fn move_alone(&mut self, node: usize) {
        let Some(own) = self.groups.iter().position(|group| *group == [node]) else {
            return;
        };
        let pull = |group: &[usize]| group.iter().map(|&other| self.weights.get(node, other)).sum::<u64>();
        let pulls = self
            .groups
            .iter()
            .enumerate()
            .filter(|(group, _)| *group != own)
            .map(|(group, nodes)| (pull(nodes), group));
        let best = pulls
            .filter(|(pull, _)| *pull > 0)
            .reduce(|best, next| if next.0 > best.0 { next } else { best });
        if let Some((_, group)) = best {
            self.groups[group].push(node);
            self.groups[group].sort_unstable();
            self.groups.remove(own);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Weights;

    fn groups(size: usize, uses: &[(usize, usize, u64)]) -> Vec<Vec<usize>> {
        let mut weights = Weights::default();
        for &(a, b, count) in uses {
            weights.add(a, b, count);
        }
        weights.into_groups(0..size)
    }

    #[test]
    fn the_nodes_that_work_together_are_one_group() {
        let uses = [(0, 1, 5), (1, 2, 5), (0, 2, 5), (3, 4, 5), (4, 5, 5), (3, 5, 5), (2, 3, 1)];
        assert_eq!(groups(6, &uses), [vec![0, 1, 2], vec![3, 4, 5]]);
    }

    #[test]
    fn a_node_with_no_relation_stays_alone() {
        assert_eq!(groups(1, &[]), [[0]]);
        assert_eq!(groups(3, &[(0, 2, 1)]), [vec![0, 2], vec![1]]);
    }
}
