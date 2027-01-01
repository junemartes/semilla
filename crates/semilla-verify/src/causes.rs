//! The cause of each compiled difference of a step (design 106.22, R106.22-1).
//!
//! The pass reads only the data that the step has after the map: the compared bodies, the
//! graph changes of each body, the entries, and the dependence data (the bodies of each entry,
//! the reverse call graph). It searches
//! for no new cause, and it changes no entry and no owner.

use std::collections::{BTreeMap, BTreeSet};

use semilla_core::Fact;
use semilla_core::causes::{CauseClass, CompiledCauses, CompiledDifference};
use semilla_core::report::FlowReport;

use crate::flow::BodyChanges;

#[path = "causes_chain.rs"]
mod chain;

#[path = "causes_defs.rs"]
mod defs;

/// The name of the phase in the timing of a step.
pub(crate) const PHASE: &str = "the causes of the compiled differences (design 106.22)";

/// The data of the step that the classes read.
struct Causes<'a> {
    facts: &'a [Fact],
    flow: &'a FlowReport,
    bodies: &'a [BodyChanges],
    index: crate::checks::BodyIndex,
    /// The two sides of the step.
    sides: [&'a semilla_syntax::Workspace; 2],
    /// [R124-3] The verdicts of the equal-MIR check of each body, by the name of the body.
    verdicts: &'a BTreeMap<String, Vec<(String, crate::equiv::Verdict)>>,
    /// [R128-11] The names of the bodies whose MIR texts differ.
    texts_differ: BTreeSet<&'a str>,
    /// [R128-16] The macro calls that only move.
    moved: crate::moves::MovedCalls,
    /// [R151-1] The crate names of the bodies of each build (0: old, 1: new).
    crates: [BTreeSet<&'a str>; 2],
}

/// The words of the class of a changed manifest, a lock file, or a tool chain file.
const MANIFEST: &str = "a manifest, a lock file, or a tool chain file changes";

/// [R151-2] The reason of a body whose compiled texts differ only in position values.
const POSITION: &str =
    "only the position changes: the compiled code differs only in values that the compiler takes from the place of the code (R151-2)";

/// [R128-16] The reason of a body whose compiled code changes only by the place of a macro call.
const ONLY_PLACE: &str = "only the position changes: each changed element comes from a macro call that moves, and the compiler makes the place of the call in its code (R128-16)";

/// True when `name` is `body` or a nested body of it (`f::{closure#0}` is a part of `f`).
pub(crate) fn within(name: &str, body: &str) -> bool {
    name == body || name.strip_prefix(body).is_some_and(|rest| rest.starts_with("::{"))
}

/// One compiled body by its MIR name and by the source item that holds it (the form of the
/// lists of an entry: `shop::<Meters as From>::from`).
struct Key<'a> {
    name: &'a str,
    item: Option<String>,
    /// [R128-11] True for a body whose MIR texts are equal: its difference comes only from the
    /// definitions that the text names, never from an edit or an expansion inside its text.
    equal_text: bool,
}

impl Key<'_> {
    /// True if a list of bodies of an entry has the body.
    fn listed<'b>(&self, mut list: impl Iterator<Item = &'b String>) -> bool {
        list.any(|body| within(self.name, body) || self.item.as_deref().is_some_and(|item| within(item, body)))
    }
}

/// True for an entry with a place in the source: not the entry of the section "compiled code
/// that changes with no edit" (R92.4-1), and not a change of a build input.
fn placed(fact: &Fact) -> bool {
    !fact.no_edit() && !build_input(fact)
}

/// True for the entry of a manifest, a lock file, or a tool chain file.
fn build_input(fact: &Fact) -> bool {
    fact.file.as_deref().is_some_and(semilla_syntax::datafiles::is_manifest)
}

/// The items that hold the definition of a body: each path prefix of the body, or of the self
/// type of an impl body (`<shop::f::Local as shop::Value>::get` is defined in `shop::f`).
fn parents(name: &str) -> Vec<String> {
    let path = name
        .strip_prefix('<')
        .and_then(|rest| rest.split_once(" as ").map(|(head, _)| head))
        .unwrap_or(name);
    let segments: Vec<&str> = path.split("::").collect();
    (1..segments.len()).map(|count| segments[..count].join("::")).collect()
}

/// The possible causes of one indirect difference and the words of their dependences.
struct Found {
    causes: Vec<String>,
    by: Vec<&'static str>,
}

impl Found {
    /// [R120.1-1] Adds the entries of one dependence. Each entry is in the list one time (two
    /// macro calls or two callees of one body can name one entry).
    fn add(&mut self, ids: Vec<String>, words: &'static str) {
        if ids.is_empty() {
            return;
        }
        let mut seen = BTreeSet::new();
        let new: Vec<String> = ids
            .into_iter()
            .filter(|id| !self.causes.contains(id) && seen.insert(id.clone()))
            .collect();
        self.causes.extend(new);
        if !self.by.contains(&words) {
            self.by.push(words);
        }
    }
}

impl Causes<'_> {
    /// The record of the graph changes of a body.
    fn record(&self, name: &str) -> Option<usize> {
        self.bodies.iter().position(|body| body.name == name || body.shown == name)
    }

    /// True if an edit of the step is in the body. A body with no graph record has an edit when
    /// an entry with a place lists it as its own body.
    fn edit(&self, key: &Key) -> bool {
        match self.record(key.name) {
            Some(at) => self.bodies[at].edit,
            None => self
                .facts
                .iter()
                .filter(|fact| placed(fact) && !fact.positions.is_empty())
                .any(|fact| key.listed(fact.affected.iter())),
        }
    }

    /// The entries with an edit in the body: the causes of a direct difference.
    fn own_entries(&self, key: &Key) -> Vec<String> {
        self.facts
            .iter()
            .filter(|fact| placed(fact) && key.listed(fact.affected.iter()))
            .map(|fact| fact.id.clone())
            .collect()
    }

    /// [R120.1-1] The entries that the dependence data names for a body with no edit, and the
    /// words of each dependence: an entry of the item that defines the body, and an edit of a
    /// callee in the call graph. The entries that list the body among their affected bodies (the
    /// widest dependence) count only when no other dependence names an entry. Each entry shows
    /// one time.
    fn indirect(&self, key: &Key) -> (Vec<String>, Vec<&'static str>) {
        let mut found = Found {
            causes: Vec::new(),
            by: Vec::new(),
        };
        self.used(key, &mut found);
        if found.causes.is_empty() {
            found.add(self.own_entries(key), chain::FALLBACK);
        }
        (found.causes, found.by)
    }

    /// [R120.1-1] The entries of the item that defines the body, and the entries with an edit in
    /// a callee, by the call graph of the compiler.
    fn used(&self, key: &Key, found: &mut Found) {
        let name = key.name;
        // [R128-11] An edit inside the text of a body with an equal MIR text changes none of its
        // compiled code: only the definitions that the text names can.
        let own_text = !key.equal_text;
        let parents: Vec<String> = parents(name).into_iter().filter(|_| own_text).collect();
        found.add(
            self.facts
                .iter()
                .filter(|fact| placed(fact))
                .filter(|fact| fact.affected.iter().any(|body| parents.contains(body)))
                .map(|fact| fact.id.clone())
                .collect(),
            "an edit of the item that defines it",
        );
        // The call graph of the compiler gives the changed callee; the entries with an edit in the
        // callee are the causes, not each entry that lists the callee.
        let callees = self.callees(name);
        found.add(
            callees
                .iter()
                .map(|callee| Key {
                    name: callee,
                    item: self.index.item_of_name(callee),
                    equal_text: false,
                })
                .filter(|callee| self.edit(callee))
                .flat_map(|callee| self.own_entries(&callee))
                .collect(),
            "it calls a changed body",
        );
    }

    /// The changed callees of a body: the end of each chain of the closure of the changed bodies
    /// (R84.1-2), and each changed callee of its equal-MIR verdict.
    fn callees(&self, name: &str) -> BTreeSet<String> {
        self.flow
            .reached
            .iter()
            .filter(|reached| reached.name == name)
            .filter_map(|reached| reached.chain.rsplit(" → ").next())
            .map(str::to_string)
            .chain(self.verdict_names(name, crate::equiv::CHANGED_CALLEE))
            .collect()
    }

    /// [R128-4] The changed definitions that a body names by reference: its changed callees, the
    /// constants of its equal-MIR verdict, and the changed body at the end of the way of each
    /// changed callee that is no changed body of its own.
    fn links(&self, name: &str) -> Vec<chain::Link> {
        let named = self
            .callees(name)
            .into_iter()
            .chain(self.verdict_names(name, crate::equiv::CHANGED_CONSTANT))
            .map(|name| chain::Link::named(&name));
        let ways = self
            .verdict_names(name, crate::equiv::CHANGED_CHAIN)
            .into_iter()
            .filter_map(|way| chain::Link::of_way(&way));
        named.chain(ways).collect()
    }

    /// [R124-3] The names that the equal-MIR check of a body finds in one configuration or more:
    /// the changed callees that it inlines, or the constants with a new value.
    fn verdict_names(&self, body: &str, words: &str) -> Vec<String> {
        let names: BTreeSet<String> = self
            .verdicts
            .get(body)
            .into_iter()
            .flatten()
            .flat_map(|(_, verdict)| crate::equiv::verdict_names(verdict, words))
            .collect();
        names.into_iter().collect()
    }

    /// The class of one compared body that is not equal.
    fn difference(&self, body: &crate::BodyComparison) -> CompiledDifference {
        let item = self.index.item_of(body);
        let equal_text = matches!(body.status, crate::BodyStatus::Equal { .. });
        let key = Key {
            name: &body.name,
            item,
            equal_text,
        };
        let place = body
            .span
            .as_ref()
            .map_or_else(|| "no place".to_string(), |(file, line)| format!("{file}:{line}"));
        let mut found = CompiledDifference {
            body: body.name.clone(),
            place,
            places: body.places.clone(),
            made: (!body.calls.is_empty()).then(semilla_core::causes::MadeBy::default),
            ..CompiledDifference::default()
        };
        // [R124-3] An edit in a body with an equal MIR text changes none of its own code: the
        // change comes from a callee or a constant, so the class is not direct. A nested body of
        // the body (its closure, its coroutine) is a part of it: when each changed callee is one,
        // an edit in the body is its direct cause.
        // [R128-11] Only a nested body whose own MIR text differs carries an edit of the body: a
        // nested body with an equal text changes through its own callees, which the classes
        // below give.
        let inlined = self.verdict_names(&body.name, crate::equiv::CHANGED_CALLEE);
        let nested = !inlined.is_empty()
            && inlined
                .iter()
                .all(|callee| within(callee, &body.name) && self.texts_differ.contains(callee.as_str()));
        if (!equal_text || nested) && self.edit(&key) {
            // The entries of a direct difference are the entries of its edits.
            found.causes = self.own_entries(&key);
            return found;
        }
        // [R124-2] A body of one side is added or removed with its item: it is a direct part of
        // each entry that lists it.
        let own = self.own_entries(&key);
        let one_side = matches!(body.status, crate::BodyStatus::BeforeOnly | crate::BodyStatus::AfterOnly);
        if one_side && !own.is_empty() {
            found.causes = own;
            return found;
        }
        if let Some(by) = self.only_position(body) {
            found.class = CauseClass::Build;
            found.by = by.into();
            return found;
        }
        let (causes, by) = self.indirect(&key);
        if !causes.is_empty() {
            found.class = CauseClass::Indirect;
            found.causes = causes;
            found.by = by.join("; ");
            return found;
        }
        self.outside(body, found)
    }

    /// The reason of a body with no edit whose code changes only by its position:
    /// - [R151-2] its two compiled texts differ only in position values: the driver gives each
    ///   side the digest of its text with each such value replaced;
    /// - [R128-16] each changed element comes from a macro call that moves (`line!()`, the
    ///   descriptor of `#[test]`): the edit above the call moves it, and the compiler writes the
    ///   new place.
    fn only_position(&self, body: &crate::BodyComparison) -> Option<&'static str> {
        let diff = body.elements.as_ref()?;
        if diff.positions.is_some() {
            return Some(POSITION);
        }
        self.moved.only(diff).then_some(ONLY_PLACE)
    }

    /// True when the entry of a manifest, a lock file, or a tool chain file differs between the
    /// two trees (a step with a tree intent file has no entry of the syntax diff for it).
    fn manifest_changes(&self) -> bool {
        let [old, new] = self.sides.map(|ws| {
            ws.files
                .iter()
                .filter(|(path, _)| semilla_syntax::datafiles::is_manifest(path))
                .collect::<Vec<_>>()
        });
        old != new
    }

    /// The class of a difference with no edit and no cause in the map: a changed build input, or
    /// no class. [R151-1] A step with a tree intent file has no entry of a build input: the class
    /// "a manifest … changes" then needs a record of the compiler that the body reads the changed
    /// thing ([`Causes::reads_manifest`]). With no such record, the difference has no class: it
    /// is a mismatch of the map check.
    fn outside(&self, body: &crate::BodyComparison, mut found: CompiledDifference) -> CompiledDifference {
        let builds: Vec<String> = self.facts.iter().filter(|fact| build_input(fact)).map(|fact| fact.id.clone()).collect();
        found.class = CauseClass::Build;
        if matches!(body.status, crate::BodyStatus::Different { cfg_changed: true }) {
            found.by = "the build configuration changes".into();
        } else if !builds.is_empty() {
            found.by = MANIFEST.into();
            found.causes = builds;
        } else if let Some(read) = self.reads_manifest(body) {
            found.by = format!("{MANIFEST}: {read}");
        } else {
            found.class = CauseClass::Unknown;
            if self.manifest_changes() {
                found.by = format!("{MANIFEST}, and no record of the compiler shows that the body reads the changed part (R151-1)");
            }
        }
        found
    }

    /// [R151-1] The record of the compiler that ties a body to a changed manifest, a lock file,
    /// or a tool chain file, in words. `None` when no manifest entry differs, or when no record
    /// ties the body to it:
    /// - the body reads the build configuration: the driver lists each macro call of the body
    ///   whose value comes from the configuration (`cfg!`, `env!`; the record `config`), and a
    ///   manifest sets the features and the values of the package;
    /// - the body is in one build only, and no body of the other build has its crate: the
    ///   manifest adds, removes, or renames the target of the crate (the first part of the def
    ///   path is the crate name of the compiler).
    fn reads_manifest(&self, body: &crate::BodyComparison) -> Option<String> {
        if !self.manifest_changes() {
            return None;
        }
        if !body.config.is_empty() {
            let reads: Vec<String> = body.config.iter().map(|read| format!("`{read}`")).collect();
            return Some(format!("the body reads the build configuration ({})", reads.join(", ")));
        }
        let krate = body.name.split("::").next().unwrap_or_default();
        let other = match body.status {
            crate::BodyStatus::BeforeOnly => 1,
            crate::BodyStatus::AfterOnly => 0,
            _ => return None,
        };
        (!self.crates[other].contains(krate)).then(|| {
            let build = if other == 0 { "old" } else { "new" };
            format!("no body of the {build} build has the crate `{krate}`: the manifest changes the targets")
        })
    }
}

/// [R106.22-1] Gives each compiled difference of the step its class. A step with no compiled code has no classes.
pub(crate) fn apply(input: &crate::StepInput, outcome: &mut crate::StepOutcome) {
    let Some(flow) = outcome.report.flow.as_ref() else { return };
    if outcome.bodies.is_empty() {
        return;
    }
    let facts = &outcome.report.facts;
    let causes = Causes {
        facts,
        flow,
        bodies: &outcome.flow_changes,
        index: crate::checks::BodyIndex::new(&outcome.bodies, input.after, input.before),
        sides: [input.before, input.after],
        verdicts: &outcome.verdicts,
        texts_differ: outcome
            .bodies
            .iter()
            .filter(|body| !matches!(body.status, crate::BodyStatus::Equal { .. }))
            .map(|body| body.name.as_str())
            .collect(),
        moved: crate::moves::MovedCalls::of_step(outcome.macros.as_deref()),
        crates: crate_names(&outcome.bodies),
    };
    let differences: Vec<CompiledDifference> = outcome
        .bodies
        .iter()
        .filter(|body| compiled_change(body, &outcome.bodies, &outcome.verdicts))
        .map(|body| causes.difference(body))
        .collect();
    // [R128-4] The chain: each body that is not direct gets the causes of the changed
    // definitions that it names, through their own chains.
    let links: BTreeMap<String, Vec<chain::Link>> = differences.iter().map(|found| (found.body.clone(), causes.links(&found.body))).collect();
    let chain = chain::Chain::new(&differences, &links);
    let named = chain::Named::new(&links, &outcome.bodies);
    let tree = outcome.report.tree_pairs.is_some();
    let differences: Vec<CompiledDifference> = differences
        .iter()
        .map(|found| CompiledDifference {
            named: if tree {
                causes.all_named(&found.body, &outcome.bodies, named.of(&found.body))
            } else {
                named.of(&found.body)
            },
            ..chain.apply(found)
        })
        .collect();
    let compiled = CompiledCauses {
        equal: TreeEqual { outcome }.bodies(),
        pairs: TreeEqual { outcome }.pairs(flow),
        definitions: if tree { causes.definitions(&differences) } else { BTreeMap::new() },
        differences,
        ..CompiledCauses::default()
    };
    outcome.report.compiled = Some(compiled);
}

/// [R151-1] The crate names of the bodies of each build (0: old, 1: new): the first part of each
/// def path, the crate name of the compiler.
fn crate_names(bodies: &[crate::BodyComparison]) -> [BTreeSet<&str>; 2] {
    [crate::BodyStatus::AfterOnly, crate::BodyStatus::BeforeOnly].map(|other| {
        bodies
            .iter()
            .filter(|body| body.status != other)
            .filter_map(|body| body.name.split("::").next())
            .collect()
    })
}

/// [R124-3] True if the compiled code of a body differs: its MIR is not equal, or its MIR text is
/// equal and the equal-MIR check of a configuration finds a change (a constant or a static that
/// it reads has a new value, a changed callee that the check inlines, R84.1-1). The section
/// "control flow" shows such a body with "MIR changes", so it is a compiled difference too. The
/// verdicts have the name of a body as their key: when two bodies of two targets have one name,
/// the verdict is not known to be of this body, and only a MIR that is not equal counts.
fn compiled_change(
    body: &crate::BodyComparison,
    bodies: &[crate::BodyComparison],
    verdicts: &BTreeMap<String, Vec<(String, crate::equiv::Verdict)>>,
) -> bool {
    let one_name = bodies.iter().filter(|other| other.name == body.name).count() == 1;
    !matches!(body.status, crate::BodyStatus::Equal { .. })
        || (one_name
            && verdicts
                .get(&body.name)
                .is_some_and(|list| list.iter().any(|(_, verdict)| matches!(verdict, crate::equiv::Verdict::MirChanges(_)))))
}

/// [R140-2] The bodies with equal compiled code at the pairs of a tree intent file.
struct TreeEqual<'a> {
    outcome: &'a crate::StepOutcome,
}

impl TreeEqual<'_> {
    /// Each body with equal compiled code that a pair of a statement is inside, with its
    /// proof. Empty for a step with no tree intent file. [R147-4] A body that a macro call makes
    /// is never in a statement.
    fn bodies(&self) -> Vec<semilla_core::causes::EqualBody> {
        let outcome = self.outcome;
        let Some(pairs) = &outcome.report.tree_pairs else {
            return Vec::new();
        };
        let stated: Vec<&semilla_core::places::PairPlaces> = pairs.iter().filter(|pair| !pair.statements.is_empty()).collect();
        outcome
            .bodies
            .iter()
            .filter(|body| !compiled_change(body, &outcome.bodies, &outcome.verdicts) && body.calls.is_empty())
            .filter(|body| stated.iter().any(|pair| pair.inside(&body.places)))
            .map(|body| semilla_core::causes::EqualBody {
                body: body.name.clone(),
                place: body
                    .span
                    .as_ref()
                    .map_or_else(|| "no place".to_string(), |(file, line)| format!("{file}:{line}")),
                places: body.places.clone(),
                proof: self.proof(body),
            })
            .collect()
    }

    /// [R141-1] Each pair of bodies of the compare, with its verdict and its graph changes.
    fn pairs(&self, flow: &FlowReport) -> Vec<semilla_core::causes::BodyPair> {
        let outcome = self.outcome;
        let graphs: BTreeMap<(&str, &str), &semilla_core::report::FlowBody> =
            flow.bodies.iter().map(|body| ((body.name.as_str(), body.place.as_str()), body)).collect();
        let mut pairs: Vec<semilla_core::causes::BodyPair> = outcome
            .bodies
            .iter()
            .map(|body| {
                let place = body.span.as_ref().map_or_default(|(file, line)| format!("{file}:{line}"));
                let verdict = match &body.status {
                    crate::BodyStatus::Equal { .. } if compiled_change(body, &outcome.bodies, &outcome.verdicts) => {
                        "equal MIR text, compiled code differs"
                    }
                    crate::BodyStatus::Equal { .. } => "equal",
                    crate::BodyStatus::Different { .. } => "different",
                    crate::BodyStatus::BeforeOnly => "removed",
                    crate::BodyStatus::AfterOnly => "added",
                };
                // The graph changes: the indented lines of the details, one for each changed
                // point and each arrow that is not shared. The other lines name facts and proofs.
                let graph = graphs.get(&(body.name.as_str(), place.as_str())).map_or_else(Vec::new, |found| {
                    found.details.iter().filter(|line| line.starts_with("  ")).cloned().collect()
                });
                semilla_core::causes::BodyPair {
                    name: body.name.clone(),
                    places: body.places.clone(),
                    names: body.names.clone(),
                    verdict: verdict.to_string(),
                    graph,
                }
            })
            .collect();
        pairs.sort();
        pairs
    }

    /// The proof of a body with equal compiled code: the result of the equivalence check, else
    /// the normal form whose texts are equal.
    fn proof(&self, body: &crate::BodyComparison) -> String {
        if let Some(list) = self.outcome.verdicts.get(&body.name) {
            return crate::equiv::joined(list, true, false);
        }
        match &body.status {
            crate::BodyStatus::Equal { level, proof } if proof.is_empty() => format!("equal MIR text at {level}"),
            crate::BodyStatus::Equal { level, proof } => format!("equal MIR text at {level} after {}", proof.join(", ")),
            _ => String::new(),
        }
    }
}

#[cfg(test)]
#[path = "tests120.rs"]
mod tests;
