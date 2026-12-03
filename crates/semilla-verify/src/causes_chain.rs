//! [R128-4] The chain of the causes of an indirect difference.
//!
//! A body with no edit can call (or read) a definition that changes with no edit of its own: a
//! callee that calls a changed body, a constant that reads a changed constant. The first pass
//! gives each compiled difference the causes of its own dependences. The cause of a body is then
//! the closure over the changed definitions that it names by reference (its changed callees, the
//! callees and the constants of its equal-MIR verdict): a definition with an edit gives the
//! entries of its edits, and a definition that is itself an indirect difference gives its own
//! causes and the causes of the definitions that it names. A visited set ends a cycle.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use semilla_core::causes::{CauseClass, CompiledDifference};

/// The words of the dependence of the fallback of R120.1-1: the widest dependence, which counts
/// only when no other dependence names an entry.
pub(super) const FALLBACK: &str = "an affected body of the entry";

/// One step of a walk: the difference that it reaches, the first definition of its chain, and the
/// count of the links from the body.
type Step<'d> = (&'d CompiledDifference, &'d str, usize);

/// The result of the walk from one body: the entries of the chain, the first definition of each
/// chain that gives an entry, the longest chain, and the reason of a last link with no cause in
/// the source.
#[derive(Default)]
struct Walk<'d> {
    causes: Vec<String>,
    first: Vec<&'d str>,
    links: usize,
    reason: Option<(&'d str, &'d str)>,
}

/// One changed definition that a body names: the body that it reaches (`target`), the definition
/// that the body names (`first`), and the count of the links between them. A changed callee that
/// is no changed body of its own reaches one by the way of the closure (`k::b → k::c`).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Link {
    pub(super) target: String,
    pub(super) first: String,
    pub(super) count: usize,
}

impl Link {
    /// The link of a definition that the body names directly.
    pub(super) fn named(name: &str) -> Link {
        Link {
            target: name.to_string(),
            first: name.to_string(),
            count: 1,
        }
    }

    /// The link of a way of the closure (`k::b → k::c`): the end of the way, through its start.
    pub(super) fn of_way(way: &str) -> Option<Link> {
        let names: Vec<&str> = way.split(" → ").collect();
        Some(Link {
            target: (*names.last()?).to_string(),
            first: (*names.first()?).to_string(),
            count: names.len(),
        })
    }
}

/// [R139-3] The changed definitions that each body names: the targets of the links of the chain,
/// and the def paths of the symbols of its changed MIR elements (the compiler names each one).
pub(super) struct Named<'d> {
    links: &'d BTreeMap<String, Vec<Link>>,
    symbols: BTreeMap<&'d str, BTreeSet<&'d str>>,
}

impl<'d> Named<'d> {
    pub(super) fn new(links: &'d BTreeMap<String, Vec<Link>>, bodies: &'d [crate::BodyComparison]) -> Named<'d> {
        Named {
            links,
            symbols: bodies
                .iter()
                .map(|body| (body.name.as_str(), body.elements.iter().flat_map(crate::MirDiff::symbol_paths).collect()))
                .collect(),
        }
    }

    /// The changed definitions that the body names, other than the body itself, sorted.
    pub(super) fn of(&self, body: &str) -> Vec<String> {
        let names: BTreeSet<&str> = self
            .links
            .get(body)
            .into_iter()
            .flatten()
            .map(|link| link.target.as_str())
            .chain(self.symbols.get(body).into_iter().flatten().copied())
            .filter(|name| *name != body)
            .collect();
        names.into_iter().map(str::to_string).collect()
    }
}

/// The first-pass differences of a step by the name of the body, and the changed definitions that
/// each body names by reference.
pub(super) struct Chain<'d> {
    by_name: BTreeMap<&'d str, &'d CompiledDifference>,
    links: &'d BTreeMap<String, Vec<Link>>,
}

impl<'d> Chain<'d> {
    pub(super) fn new(differences: &'d [CompiledDifference], links: &'d BTreeMap<String, Vec<Link>>) -> Chain<'d> {
        Chain {
            by_name: differences.iter().map(|difference| (difference.body.as_str(), difference)).collect(),
            links,
        }
    }

    /// The links of one body to the compiled differences that it reaches.
    fn next(&self, name: &str) -> impl Iterator<Item = (&'d CompiledDifference, &'d Link)> + '_ {
        self.links
            .get(name)
            .into_iter()
            .flatten()
            .filter_map(|link| self.by_name.get(link.target.as_str()).map(|difference| (*difference, link)))
    }

    /// The walk over the changed definitions that a body names. A direct difference gives the
    /// entries of its edits and ends its chain; an indirect difference gives its causes, and the
    /// walk goes on through its own links; a difference with no cause in the source gives its
    /// reason. Each chain counts its links from the body.
    fn walk(&self, body: &'d str) -> Walk<'d> {
        let mut seen: BTreeSet<&str> = BTreeSet::from([body]);
        let mut work: VecDeque<Step<'d>> = self.next(body).map(|(next, link)| (next, link.first.as_str(), link.count)).collect();
        let mut found = Walk::default();
        while let Some(step) = work.pop_front() {
            work.extend(found.visit(self, &mut seen, step));
        }
        found
    }

    /// [R128-4] The difference of one body after the chain: a direct difference, a difference with
    /// no cause in the source, and an indirect difference whose causes come from a dependence of
    /// the compiler keep their text. A difference with no class, and an indirect difference with
    /// only the entries of the fallback of R120.1-1, get the class "indirect" with the entries of
    /// the chain, or, when the chain ends at no entry, the class "no cause in the source" with the
    /// reason of the last link. A changed callee of the verdict can be each impl method of a trait
    /// method that the body calls through a type parameter (R61.3-3), so a chain from a body that
    /// has its causes adds entries of other impls: the chain only gives the class that is missing.
    pub(super) fn apply(&self, difference: &CompiledDifference) -> CompiledDifference {
        let mut out = difference.clone();
        // The entries of the fallback are no fact of the compiler: the chain replaces them.
        let open = difference.class == CauseClass::Unknown || (difference.class == CauseClass::Indirect && difference.by == FALLBACK);
        if !open {
            return out;
        }
        let walk = self.walk(&difference.body);
        if let Some(words) = walk.words() {
            out.by = words;
            out.causes = walk.causes;
            out.class = CauseClass::Indirect;
            return out;
        }
        if let Some((link, reason)) = walk.reason {
            out.class = CauseClass::Build;
            out.by = format!("it names `{link}`, which has no cause in the source: {reason}");
        }
        out
    }
}

impl<'d> Walk<'d> {
    /// Notes one difference of the walk that it did not see before, and gives the next steps: the
    /// links of an indirect difference or of a difference with no class.
    fn visit(&mut self, chain: &Chain<'d>, seen: &mut BTreeSet<&'d str>, (difference, first, links): Step<'d>) -> Vec<Step<'d>> {
        if !seen.insert(difference.body.as_str()) {
            return Vec::new();
        }
        match difference.class {
            CauseClass::Direct | CauseClass::Indirect if !difference.causes.is_empty() => self.note(&difference.causes, first, links),
            CauseClass::Build => {
                self.reason.get_or_insert((difference.body.as_str(), difference.by.as_str()));
            }
            _ => {}
        }
        if difference.class == CauseClass::Direct {
            return Vec::new();
        }
        chain
            .next(&difference.body)
            .map(|(next, link)| (next, first, links + link.count))
            .collect()
    }

    /// Adds the entries of one link of a chain.
    fn note(&mut self, causes: &[String], first: &'d str, links: usize) {
        let new: Vec<String> = causes.iter().filter(|cause| !self.causes.contains(cause)).cloned().collect();
        if new.is_empty() {
            return;
        }
        self.causes.extend(new);
        if !self.first.contains(&first) {
            self.first.push(first);
        }
        self.links = self.links.max(links);
    }

    /// The words of the chain: the first definition that it goes through, the count of the other
    /// first definitions, and the count of the links of the longest chain when it is longer than
    /// one link (the words for the callee `k::b` of a chain of 2 links: `it names a changed
    /// definition: ...` and `(a chain of 2 links)`).
    fn words(&self) -> Option<String> {
        let first = self.first.first()?;
        let more = match self.first.len() {
            1 => String::new(),
            count => format!(" and {} more", count - 1),
        };
        let long = if self.links > 1 {
            format!(" (a chain of {} links)", self.links)
        } else {
            String::new()
        };
        Some(format!("it names a changed definition: `{first}`{more}{long}"))
    }
}

#[cfg(test)]
#[path = "causes_chain_tests.rs"]
mod tests;
