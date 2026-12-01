//! [R119-5] [R119-6] The fit of a pair of code on the expanded code of the compiler (design 119).
//!
//! A changed node of the source inside the token tree of a macro call, or a changed token of a
//! macro definition, is no node of the code: the compiler expands it. The fit of the pair runs on
//! the edits of the diff of the expanded code of each call with a node from the changed tokens,
//! with the same matcher as on the source nodes. The place that a user reads is the source place
//! of the changed node. The pair states the changed node when it fits the difference at each
//! such call (G1). With no such call, the fact is not checked.

use std::collections::{BTreeMap, BTreeSet};

use semilla_core::front::WAITS;
use semilla_syntax::rs::{AstNode, ast};
use semilla_syntax::{Edit, Workspace};

use super::node::{Code, Found};
use super::{Pair, RULE_SYNTAX, Versions, place};
use crate::astmap::syntax::SyntaxClaims;
use crate::macros::{CallResult, Crates, Difference};

/// [R119-5] The fit of a pair of code on the expanded code.
const RULE_EXPANDED: &str = "R119-5";
/// [R119-6] A fact about a changed node of a macro holds at each expansion, else it is false or
/// not checked.
const RULE_EACH: &str = "R119-6";

/// The fit of a pair on the expanded code of one changed source node.
enum Expansions {
    /// The pair fits the differences of each call: the place of each call.
    Each(Vec<String>),
    /// The pair fits the differences of some calls: the count of the calls that fit, the count
    /// of the calls, and the first call that does not fit with its difference.
    Part(usize, usize, String),
    /// The pair fits no difference: the first call with its difference.
    Not(String),
    /// The compiler expands no call of the changed tokens.
    NoCall,
    /// The node is in no macro call and in no macro definition.
    NoMacro,
    /// The step has no record of the expanded code: the name of the macro.
    NoRecord(String),
}

/// The file and the byte range of a call in each version.
type CallRanges = [Option<(String, usize, usize)>; 2];

/// A call with the first difference of it that the pair does not fit.
type CallFit<'o> = (&'o CallResult, Option<&'o Difference>);

/// The sites of a pair, their places, and the cause of a false statement.
pub(super) type Sites = (Vec<BTreeSet<usize>>, Vec<String>, Option<String>);

impl<'a> Versions<'a> {
    /// [R119-5] The two virtual crates of the expanded code of a call pair: the records of the
    /// compiler are the records of the source trees.
    fn of_crates(crates: &'a Crates, sources: [&'a Workspace; 2]) -> Versions<'a> {
        Versions {
            trees: [&crates.trees[0], &crates.trees[1]],
            codes: [0, 1].map(|side| Code::expanded(&crates.trees[side], side, sources[side], &crates.names[side])),
            resolver: SyntaxClaims::new(sources),
            expanded: None,
        }
    }
}

impl Pair {
    /// [R119-5] The macro of a changed node in the scope: the macro call whose token tree has
    /// the node, or the macro definition that has it.
    fn macro_of(&self, versions: &Versions<'_>, edit: &Edit) -> Option<String> {
        (0..2).find_map(|side| {
            let anchor = [&edit.before, &edit.after][side]
                .as_ref()
                .filter(|anchor| self.in_scope(side, &anchor.item))?;
            let item = versions.trees[side].items.get(&anchor.item)?;
            if item.macro_definition {
                return Some(anchor.item.rsplit("::").next().unwrap_or_default().to_string());
            }
            let node = semilla_syntax::resolve_node(versions.trees[side], anchor)?;
            // A changed node in the token tree of a call, or a changed call.
            match versions.code(side).at(&anchor.item, node) {
                Found::Macro(name) => Some(format!("{name}!")),
                Found::Nodes(nodes) => nodes
                    .into_iter()
                    .find_map(ast::MacroCall::cast)
                    .and_then(|call| Some(format!("{}!", call.path()?.syntax().text()))),
            }
        })
    }

    /// [R119-5] True when the pair fits a difference of expanded code on its two sides.
    fn fits_difference(&self, versions: &Versions<'_>, difference: &Difference) -> bool {
        difference.at.as_ref().is_some_and(|at| {
            versions.expanded.and_then(|outcome| outcome.crates(at)).is_some_and(|crates| {
                let inside = Versions::of_crates(crates, versions.trees);
                self.node_fit(&inside, &at.edit).is_some_and(|fit| fit.keys.iter().all(Option::is_some))
            })
        })
    }

    /// [R119-6] The fit of the pair on the expanded code of a changed node: a call fits when the
    /// pair fits each difference of the call with a node from the changed tokens.
    fn expansions(&self, versions: &Versions<'_>, edit: &Edit) -> Expansions {
        let Some(name) = self.macro_of(versions, edit) else {
            return Expansions::NoMacro;
        };
        let Some(outcome) = versions.expanded else {
            return Expansions::NoRecord(name);
        };
        let found = outcome.of_edit(versions.trees, edit);
        if found.is_empty() {
            return Expansions::NoCall;
        }
        // The pair of code is checked with no scope: the scope names the source item of the node.
        let open = Pair { scope: None, ..self.clone() };
        // One call of the source has one entry in each unit that builds it: its range keys it.
        let calls: BTreeMap<&CallRanges, CallFit<'_>> = found.into_iter().fold(BTreeMap::new(), |mut calls, (call, difference)| {
            let miss = (!open.fits_difference(versions, difference)).then_some(difference);
            let entry = calls.entry(&call.ranges).or_insert((call, None));
            entry.1 = entry.1.or(miss);
            calls
        });
        let misses: Vec<String> = calls.values().filter_map(|(call, miss)| Some(Self::call_words(call, (*miss)?))).collect();
        match misses.first() {
            None => Expansions::Each(calls.values().map(|(call, _)| Self::call_place(call)).collect()),
            Some(first) if misses.len() < calls.len() => Expansions::Part(calls.len() - misses.len(), calls.len(), first.clone()),
            Some(first) => Expansions::Not(first.clone()),
        }
    }

    /// The source place of a call: the new place, else the old place.
    fn call_place(call: &CallResult) -> String {
        call.places[1].clone().or_else(|| call.places[0].clone()).unwrap_or_default()
    }

    /// A call with a difference in plain words.
    fn call_words(call: &CallResult, difference: &Difference) -> String {
        let text = |at: usize| difference.texts[at].lines().next().unwrap_or_default().to_string();
        format!("the call `{}!` at {}: `{}` → `{}`", call.name, Self::call_place(call), text(0), text(1))
    }

    /// The place of a changed node in an output; the place of an edit of a whole item (a macro
    /// definition) is the first line of the item.
    fn edit_place(versions: &Versions<'_>, edit: &Edit) -> String {
        let side = usize::from(edit.before.is_none());
        let Some(anchor) = [&edit.before, &edit.after][side].as_ref() else {
            return String::new();
        };
        let tree = versions.trees[side];
        match tree.items.get(&anchor.item).filter(|_| anchor.path.is_empty()) {
            Some(item) => format!(
                "`{}` ({}:{}{})",
                anchor.item,
                item.file,
                if side == 0 { "-" } else { "" },
                item.line_start
            ),
            None => place(tree, side, anchor),
        }
    }

    /// [R119-6] The sites of the pair in the expanded code: each changed node of a macro that no
    /// site of the source has, where the pair fits the expanded code of each call, is a site. A
    /// node where the pair fits some calls and not each one makes the statement false.
    pub(super) fn expanded_sites(
        &self,
        versions: &Versions<'_>,
        edits: &[(usize, &Edit)],
        mut sites: Vec<BTreeSet<usize>>,
        mut places: Vec<String>,
    ) -> Sites {
        let taken: BTreeSet<usize> = sites.iter().flatten().copied().collect();
        let found: Vec<(usize, &Edit, Expansions)> = edits
            .iter()
            .filter(|(index, _)| !taken.contains(index))
            .map(|(index, edit)| (*index, *edit, self.expansions(versions, edit)))
            .collect();
        let wrong = found.iter().find_map(|(_, edit, found)| match found {
            Expansions::Part(fits, count, miss) => Some(format!(
                "false: the closure pair fits the expanded code of {fits} of the {count} call(s) of the changed code at {}; it does not fit {miss} ({RULE_EACH})",
                Self::edit_place(versions, edit)
            )),
            _ => None,
        });
        if wrong.is_some() {
            return (Vec::new(), Vec::new(), wrong);
        }
        let more = found.iter().filter_map(|(index, edit, found)| match found {
            Expansions::Each(calls) => Some((
                BTreeSet::from([*index]),
                format!(
                    "{} in the expanded code of {} call(s): {} ({RULE_EACH})",
                    Self::edit_place(versions, edit),
                    calls.len(),
                    calls.join(", ")
                ),
            )),
            _ => None,
        });
        more.for_each(|(site, place)| {
            sites.push(site);
            places.push(place);
        });
        (sites, places, None)
    }

    /// [R119-5] [R119-6] The cause of a pair with no site and a changed node of a macro in its
    /// scope: the closure pair fits no difference of the expanded code (false, with the first
    /// call); else, when each changed node of the scope is a node of a macro, the compiler
    /// expands no call of the changed tokens (not checked), or the step has no record of the
    /// expanded code (the fit waits). `None`: the statement is false with the cause of the
    /// source.
    pub(super) fn expanded_miss(&self, versions: &Versions<'_>, edits: &[(usize, &Edit)]) -> Option<String> {
        let found: Vec<(&Edit, Expansions)> = edits
            .iter()
            .map(|(_, edit)| (*edit, self.expansions(versions, edit)))
            .filter(|(_, found)| !matches!(found, Expansions::NoMacro))
            .collect();
        let at = |edit: &Edit| Self::edit_place(versions, edit);
        let not = found.iter().find_map(|(edit, found)| match found {
            Expansions::Not(miss) | Expansions::Part(_, _, miss) => Some(format!(
                "false: no site by the syntax ({RULE_SYNTAX}): the closure pair fits no difference of the expanded code of the changed code at {}: {miss} ({RULE_EXPANDED})",
                at(edit)
            )),
            _ => None,
        });
        // A statement with another changed node in its scope that it does not fit is false: only
        // a scope whose changed nodes are each a node of a macro with no data is not decided.
        let in_scope = edits
            .iter()
            .filter(|(_, edit)| {
                (0..2).any(|side| {
                    [&edit.before, &edit.after][side]
                        .as_ref()
                        .is_some_and(|anchor| self.in_scope(side, &anchor.item))
                })
            })
            .count();
        let other = || {
            (found.len() == in_scope).then_some(())?;
            found.iter().find_map(|(edit, found)| match found {
                Expansions::NoRecord(name) => Some(format!(
                    "not placed: no site by the syntax ({RULE_SYNTAX}): the changed code at {} is in the macro `{name}`, and the fit on its expanded code {WAITS}: the step has no record of the expanded code ({RULE_EXPANDED})",
                    at(edit)
                )),
                Expansions::NoCall => Some(format!(
                    "{}the compiler expands no call of the changed tokens at {} ({RULE_EACH})",
                    semilla_core::report::NOT_CHECKED,
                    at(edit)
                )),
                _ => None,
            })
        };
        not.or_else(other)
    }
}
