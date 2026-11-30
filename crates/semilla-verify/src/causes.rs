//! The cause of each compiled difference of a step (design 106.22, R106.22-1), and the part
//! "what it causes" of the block of each statement (R106.22-2).
//!
//! The pass reads only the data that the step has after the map: the compared bodies, the
//! graph changes of each body, the entries, and the dependence data (the bodies of each entry,
//! the symbol links, the expansions of the macro calls, the reverse call graph). It searches
//! for no new cause, and it changes no entry, no owner, and no line of the remaining diff.

use std::collections::BTreeSet;

use semilla_core::Fact;
use semilla_core::causes::{CauseClass, CompiledCauses, CompiledDifference};
use semilla_core::report::FlowReport;

use crate::flow::BodyChanges;

#[path = "causes_fields.rs"]
mod fields;

/// The name of the phase in the timing of a step.
pub(crate) const PHASE: &str = "the causes of the compiled differences (design 106.22)";

/// The data of the step that the classes read.
struct Causes<'a> {
    facts: &'a [Fact],
    flow: &'a FlowReport,
    bodies: &'a [BodyChanges],
    /// The entry of the changed macro definition of each body with no edit (R100.7-1), by the
    /// index of the body. [R119-26] The first list: the tokens are in a macro definition; the
    /// second: the tokens are outside a definition (the input of the call, such as the struct
    /// of a derive).
    by_macro: Vec<[Vec<String>; 2]>,
    /// [R120.1-1] The entries of the edits that hold a changed MIR element of each body (its
    /// tokens, or the macro call that makes it), by the index of the body.
    by_element: Vec<Vec<String>>,
    index: crate::checks::BodyIndex,
    /// [R120.2-1] The edits of each entry and the items that they change, by the index of the
    /// entry.
    changed: Vec<Changed>,
    /// [R120.2-1] The items of the two sides by their places, for the symbols of a body.
    places: crate::links::Places<'a>,
    /// [R120.2-2] The pairs of types of the step.
    pairs: &'a [crate::typepair::Checked],
    /// The two sides of the step.
    sides: [&'a semilla_syntax::Workspace; 2],
}

/// [R120.2-1] The edits of one entry and the items that they change on each side: the item of
/// each edit that can change a definition for its users (rule 1 of the symbol links), and each
/// parent of a member (a field changes its type, rule 3). An edit in the body of a function does
/// not change the function for its callers (rule 2).
#[derive(Clone, Debug, Default)]
struct Changed {
    edits: BTreeSet<usize>,
    items: [BTreeSet<String>; 2],
    /// [R120.8-1] The fields that the entry changes.
    fields: fields::FieldChange,
}

impl Changed {
    /// The edits of the entry at `at` and the items that they change.
    fn of(at: usize, outcome: &crate::StepOutcome, sides: [&semilla_syntax::Workspace; 2]) -> Changed {
        let edits: BTreeSet<usize> = outcome
            .fact_of
            .iter()
            .enumerate()
            .filter(|(_, fact)| **fact == Some(at))
            .map(|(edit, _)| edit)
            .collect();
        // A pair of the step (a rename, a move): the old path is the item of the entry, and the
        // rename map gives the new path. A pair changes no parent: a renamed field is the same
        // field of the same type for each use that does not name it.
        let old = outcome.report.facts[at]
            .at
            .as_ref()
            .filter(|_| outcome.report.facts[at].part == "identity")
            .map(|at| &at.item);
        let pair = [old.cloned(), old.and_then(|old| outcome.renames.items.get(old).cloned())];
        let counted = || {
            edits
                .iter()
                .filter_map(|edit| outcome.edits.get(*edit))
                .filter(|edit| crate::links::counts(edit))
        };
        let items = [0, 1].map(|side| {
            counted()
                .filter_map(|edit| if side == 0 { edit.before.as_ref() } else { edit.after.as_ref() })
                .filter(|anchor| !crate::links::in_body(sides[side], anchor))
                .flat_map(|anchor| {
                    crate::links::parents(sides[side], &anchor.item)
                        .into_iter()
                        .chain(std::iter::once(anchor.item.clone()))
                })
                .chain(pair[side].clone())
                .collect()
        });
        let fields = fields::FieldChange::of(counted(), sides, old.is_some());
        Changed { edits, items, fields }
    }

    /// True if the entry changes an item that a body uses on one of the two sides.
    fn used_by(&self, key: &Key) -> bool {
        self.items.iter().zip(&key.uses).any(|(items, uses)| !items.is_disjoint(uses))
    }
}

/// True when `name` is `body` or a nested body of it (`f::{closure#0}` is a part of `f`).
pub(crate) fn within(name: &str, body: &str) -> bool {
    name == body || name.strip_prefix(body).is_some_and(|rest| rest.starts_with("::{"))
}

/// One compiled body by its MIR name and by the source item that holds it (the form of the
/// lists of an entry: `shop::<Meters as From>::from`).
struct Key<'a> {
    name: &'a str,
    item: Option<String>,
    /// True for a body of one side (an added or a removed body).
    one_side: bool,
    /// [R120.2-1] The items that the changed MIR elements of the body name on each side.
    uses: [BTreeSet<String>; 2],
    /// [R120.8-1] The fields and the held types of the changed MIR elements of the body.
    fields: fields::BodyFields,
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
    fact.section() != Some(1) && !build_input(fact)
}

/// [R120.1-2] True for an entry that can cause a compiled difference: an entry with a place
/// whose compare has compiled code. A doc text, a comment, or a file that no body reads (the
/// compare "no code") changes no compiled code, so it is never a cause.
fn cause(fact: &Fact) -> bool {
    placed(fact) && fact.compare != semilla_core::Compare::NoCode
}

/// True for the entry of a manifest, a lock file, or a tool chain file.
fn build_input(fact: &Fact) -> bool {
    fact.file.as_deref().is_some_and(crate::files::is_manifest)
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
#[derive(Default)]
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
    /// an entry with a place lists it as its own body and not through a changed symbol.
    fn edit(&self, key: &Key) -> bool {
        match self.record(key.name) {
            Some(at) => self.bodies[at].edit,
            None => self
                .facts
                .iter()
                .filter(|fact| placed(fact) && !fact.positions.is_empty())
                .any(|fact| key.listed(fact.affected.iter()) && !key.listed(fact.through.values().flatten())),
        }
    }

    /// True if an entry names a body through a changed symbol: a symbol link of the entry
    /// (design 44), or an item that it changes on the side of the body (R120.2-1). [R120.8-1] For
    /// an entry that changes only fields, a link through the type or through a function (whose
    /// signature names the type) counts only when the fields can change the compiled code of the
    /// body; a link through a constant or a static (rustc evaluates it) always counts.
    fn names(&self, fact: &Fact, changed: &Changed, key: &Key) -> bool {
        let links: Vec<&String> = fact
            .through
            .iter()
            .filter(|(_, bodies)| key.listed(bodies.iter()))
            .map(|(symbol, _)| symbol)
            .collect();
        let function = |symbol: &str| {
            self.sides
                .iter()
                .any(|ws| ws.items.get(symbol).is_some_and(|item| item.kind == semilla_syntax::ItemKind::Fn))
        };
        let evaluated = links.iter().any(|symbol| !changed.fields.own(symbol) && !function(symbol));
        let typed = !links.is_empty() || changed.used_by(key);
        evaluated || (typed && changed.fields.reach(&key.fields))
    }

    /// [R120.2-2] The entries of each pair of types whose bodies have the body (a node of the body
    /// follows the pair, or its code is equal under the map): an entry with a declaration of the
    /// pair, and an entry that lists the body. A node that follows the pair in a different body
    /// is an edit of that body only.
    fn of_pairs(&self, key: &Key) -> Vec<String> {
        self.pairs
            .iter()
            .filter(|pair| key.listed(pair.bodies.iter()))
            .flat_map(|pair| {
                self.facts.iter().zip(&self.changed).filter(move |(fact, changed)| {
                    let declares = changed.edits.iter().any(|edit| pair.edits.contains(edit) && !pair.follows.contains(edit));
                    let follows = changed.edits.iter().any(|edit| pair.follows.contains(edit)) && key.listed(fact.affected.iter());
                    cause(fact) && (declares || follows)
                })
            })
            .map(|(fact, _)| fact.id.clone())
            .collect()
    }

    /// The entries with an edit in the body: the causes of a direct difference.
    fn own_entries(&self, key: &Key) -> Vec<String> {
        self.facts
            .iter()
            .filter(|fact| cause(fact) && key.listed(fact.affected.iter()))
            .map(|fact| fact.id.clone())
            .collect()
    }

    /// [R120.1-1] The entries that the dependence data names for a body with no edit, and the
    /// words of each dependence. Each dependence is a fact of the compiler about an item that the
    /// body calls or uses: a symbol that a MIR element names (the callees, the constants, the
    /// types), a changed macro definition or expansion at the body, the item that defines the
    /// body, the test harness, and the edits of a callee in the call graph. The entries that list
    /// the body among their affected bodies (the widest dependence) count only when no other
    /// dependence names an entry. Each entry shows one time.
    fn indirect(&self, key: &Key) -> (Vec<String>, Vec<&'static str>) {
        let mut found = Found::default();
        self.used(key, &mut found);
        // An added or a removed body: the entries that list it add or remove it.
        if key.one_side {
            found.add(self.own_entries(key), "the entry adds or removes the body");
        }
        if found.causes.is_empty() {
            found.add(
                self.facts
                    .iter()
                    .filter(|fact| cause(fact) && key.listed(fact.affected.iter()))
                    .map(|fact| fact.id.clone())
                    .collect(),
                "an affected body of the entry",
            );
        }
        (found.causes, found.by)
    }

    /// [R120.1-1] The entries of the items that the body calls or uses, by the records of the
    /// compiler. [R120.2-1] A changed symbol is a symbol link of the entry, or a symbol whose
    /// item the entry changes on the same side: the old and the new definition of a pair are
    /// the two sides of one entry.
    fn used(&self, key: &Key, found: &mut Found) {
        let name = key.name;
        let real = || self.facts.iter().filter(|fact| cause(fact));
        found.add(
            self.facts
                .iter()
                .zip(&self.changed)
                .filter(|(fact, changed)| cause(fact) && self.names(fact, changed, key))
                .map(|(fact, _)| fact.id.clone())
                .collect(),
            "the body names a changed symbol",
        );
        found.add(self.of_pairs(key), "the body uses a type of a pair of types");
        let mut add = |ids: Vec<String>, words: &'static str| found.add(ids, words);
        let ids = |list: Vec<String>| -> Vec<String> {
            list.into_iter()
                .filter(|id| self.facts.iter().any(|fact| fact.id == *id && cause(fact)))
                .collect()
        };
        add(
            self.record(name).map_or_default(|at| self.by_element[at].clone()),
            "an edit holds a changed element of the body",
        );
        let by_macro = self.record(name).map_or_default(|at| self.by_macro[at].clone());
        let [definition, call] = by_macro;
        add(definition, "the code of a changed macro definition");
        add(call, "the input of the macro call changes");
        add(
            self.flow
                .expansions
                .iter()
                .filter(|site| site.bodies.iter().any(|line| line.starts_with(&format!("{name} ("))))
                .flat_map(|site| site.owners.iter().cloned())
                .collect(),
            "the expansion of a macro call",
        );
        let parents = parents(name);
        add(
            ids(self
                .flow
                .expansions
                .iter()
                .filter(|site| parents.iter().any(|parent| site.at.split('/').next() == Some(parent.as_str())))
                .flat_map(|site| site.owners.iter().cloned())
                .collect()),
            "a macro call of the item that defines it",
        );
        add(
            real()
                .filter(|fact| fact.affected.iter().any(|body| parents.contains(body)))
                .map(|fact| fact.id.clone())
                .collect(),
            "an edit of the item that defines it",
        );
        // The `main` that rustc generates for a test target lists each test of the target.
        let harness = crate::is_test_harness_main(name);
        add(
            real().filter(|fact| harness && fact.test).map(|fact| fact.id.clone()).collect(),
            "the test harness lists each test of the target",
        );
        // The call graph of the compiler gives the changed callee; the entries with an edit in the
        // callee are the causes, not each entry that lists the callee.
        let callees: BTreeSet<&str> = self
            .flow
            .reached
            .iter()
            .filter(|reached| reached.name == name)
            .filter_map(|reached| reached.chain.rsplit(" → ").next())
            .collect();
        add(
            callees
                .into_iter()
                .map(|callee| Key {
                    name: callee,
                    item: None,
                    one_side: false,
                    uses: Default::default(),
                    fields: fields::BodyFields::default(),
                })
                .filter(|callee| self.edit(callee))
                .flat_map(|callee| self.own_entries(&callee))
                .collect(),
            "it calls a changed body",
        );
    }

    /// [R120.2-1] The items that the changed MIR elements of a body name on each side: the item of
    /// each symbol by the place of its definition (the callees, the self type and its `impl`, the
    /// types of the locals, the fields, and the function of the body itself), and the `impl` or
    /// the trait that holds the function of the body (its self type and its generics).
    fn uses(&self, body: &crate::BodyComparison) -> [BTreeSet<String>; 2] {
        let Some(diff) = &body.elements else { return Default::default() };
        let symbols = (diff.old.iter().map(|element| (0, element)))
            .chain(diff.new.iter().map(|element| (1, element)))
            .flat_map(|(side, element)| element.symbols.iter().map(move |symbol| (side, symbol)))
            .filter_map(|(side, symbol)| Some((side, self.places.item_of(side, symbol)?)));
        let own = diff.own.iter().flat_map(|(side, symbol)| {
            let item = self.places.item_of(*side, symbol);
            item.into_iter().chain(self.places.containers(*side, symbol)).map(|item| (*side, item))
        });
        let mut uses: [BTreeSet<String>; 2] = Default::default();
        symbols.chain(own).for_each(|(side, item)| {
            uses[side].insert(item);
        });
        uses
    }

    /// The class of one compared body that is not equal.
    fn difference(&self, body: &crate::BodyComparison) -> CompiledDifference {
        let key = Key {
            name: &body.name,
            item: self.index.item_of(body),
            one_side: matches!(body.status, crate::BodyStatus::BeforeOnly | crate::BodyStatus::AfterOnly),
            uses: self.uses(body),
            fields: fields::BodyFields::of(body.elements.as_ref(), &self.places, self.sides),
        };
        let place = body
            .span
            .as_ref()
            .map_or_else(|| "no place".to_string(), |(file, line)| format!("{file}:{line}"));
        let mut found = CompiledDifference {
            body: body.name.clone(),
            place,
            ..CompiledDifference::default()
        };
        if self.edit(&key) {
            // The entries of a direct difference are the entries of its edits; the map check
            // reads them (each one "syntax only" is a mismatch of part 2).
            found.causes = self
                .facts
                .iter()
                .filter(|fact| placed(fact) && key.listed(fact.affected.iter()))
                .map(|fact| fact.id.clone())
                .collect();
            found.indirect_parts = self
                .facts
                .iter()
                .filter(|fact| fact.section() == Some(1) && key.listed(fact.affected.iter()))
                .map(|fact| fact.id.clone())
                .collect();
            return found;
        }
        let (causes, by) = self.indirect(&key);
        if !causes.is_empty() {
            found.class = CauseClass::Indirect;
            found.causes = causes;
            found.by = by.join("; ");
            return found;
        }
        let builds: Vec<String> = self.facts.iter().filter(|fact| build_input(fact)).map(|fact| fact.id.clone()).collect();
        found.class = CauseClass::Build;
        if matches!(body.status, crate::BodyStatus::Different { cfg_changed: true }) {
            found.by = "the build configuration changes".into();
        } else if builds.is_empty() {
            found.class = CauseClass::Unknown;
        } else {
            found.by = "a manifest, a lock file, or a tool chain file changes".into();
            found.causes = builds;
        }
        found
    }
}

/// The entries of the edits whose nodes hold MIR places of a body (the places of the compiler).
struct Holders<'a> {
    map: crate::mirmap::MirMap<'a>,
    fact_of: &'a [Option<usize>],
    facts: &'a [Fact],
}

impl Holders<'_> {
    /// The ids of the entries of the edits that hold the places, each one time.
    fn ids<'p>(&mut self, places: impl Iterator<Item = &'p (usize, crate::MirPlace)>) -> Vec<String> {
        let ids: BTreeSet<String> = places
            .filter_map(|(side, place)| self.map.holder(*side, place))
            .filter_map(|edit| self.fact_of.get(edit).copied().flatten())
            .filter_map(|fact| self.facts.get(fact))
            .map(|fact| fact.id.clone())
            .collect();
        ids.into_iter().collect()
    }
}

/// [R106.22-1] Gives each compiled difference of the step its class, and [R106.22-2] each
/// statement its part "what it causes". A step with no compiled code has no classes.
pub(crate) fn apply(input: &crate::StepInput, outcome: &mut crate::StepOutcome) {
    let Some(flow) = outcome.report.flow.as_ref() else { return };
    if outcome.bodies.is_empty() {
        return;
    }
    let facts = &outcome.report.facts;
    let mut holders = Holders {
        map: crate::mirmap::MirMap::new(input.before, input.after, &outcome.edits),
        fact_of: &outcome.fact_of,
        facts,
    };
    let trees = [input.before, input.after];
    let in_definition = |(side, place): &&(usize, crate::MirPlace)| {
        trees[*side]
            .items
            .values()
            .filter(|item| item.macro_definition && item.file == place.0)
            .filter_map(|item| crate::macros::Lines::item(trees[*side], item))
            .any(|(from, to)| from <= place.1 && place.2 <= to)
    };
    let by_macro: Vec<[Vec<String>; 2]> = outcome
        .flow_changes
        .iter()
        .map(|body| {
            let (definition, call): (Vec<_>, Vec<_>) = body
                .elements
                .iter()
                .flat_map(|element| element.anchor.macro_tokens.iter())
                .partition(in_definition);
            [holders.ids(definition.into_iter()), holders.ids(call.into_iter())]
        })
        .collect();
    let by_element: Vec<Vec<String>> = outcome
        .flow_changes
        .iter()
        .map(|body| holders.ids(body.elements.iter().flat_map(|element| element.anchor.elements.iter())))
        .collect();
    let causes = Causes {
        facts,
        flow,
        bodies: &outcome.flow_changes,
        by_macro,
        by_element,
        index: crate::checks::BodyIndex::new(&outcome.bodies, input.after, input.before),
        changed: (0..facts.len()).map(|at| Changed::of(at, outcome, [input.before, input.after])).collect(),
        places: crate::links::Places::new([input.before, input.after]),
        pairs: &outcome.transforms.types,
        sides: [input.before, input.after],
    };
    let differences: Vec<CompiledDifference> = outcome
        .bodies
        .iter()
        .filter(|body| !matches!(body.status, crate::BodyStatus::Equal { .. }))
        .map(|body| causes.difference(body))
        .collect();
    let compiled = CompiledCauses {
        differences,
        ..CompiledCauses::default()
    };
    let parts: Vec<String> = outcome
        .report
        .method_calls
        .iter()
        .map(|statement| statement_causes(facts, flow, &compiled, &statement.id))
        .collect();
    for (statement, part) in outcome.report.method_calls.iter_mut().zip(parts) {
        statement.causes = part;
    }
    outcome.report.compiled = Some(compiled);
}

/// [R106.22-2] The part "what it causes" of one statement: the hidden graph changes of its
/// entries, then the other graph changes, then the count of the indirect differences that name
/// one of its entries. A statement with no entry has no part.
fn statement_causes(facts: &[Fact], flow: &FlowReport, compiled: &CompiledCauses, id: &str) -> String {
    let entries: Vec<&str> = facts
        .iter()
        .filter(|fact| !id.is_empty() && fact.source.iter().any(|source| source == id))
        .map(|fact| fact.id.as_str())
        .collect();
    if entries.is_empty() {
        return String::new();
    }
    let graphs: Vec<&semilla_core::report::EntryGraph> = entries.iter().filter_map(|entry| flow.entries.get(*entry)).collect();
    let join = |pick: fn(&semilla_core::report::EntryGraph) -> &String| -> String {
        let all: Vec<&str> = graphs.iter().map(|graph| pick(graph).as_str()).filter(|text| !text.is_empty()).collect();
        all.join(", ")
    };
    let (hidden, shown) = (join(|graph| &graph.hidden), join(|graph| &graph.shown));
    let mut parts: Vec<String> = Vec::new();
    if !hidden.is_empty() {
        parts.push(format!("hidden effects: {hidden}"));
    }
    if !shown.is_empty() {
        parts.push(format!("control flow: {shown}"));
    }
    if parts.is_empty() {
        parts.push("no control-flow change".into());
    }
    parts.push(format!(
        "{} indirect difference(s) name it as a possible cause",
        compiled.naming(&entries)
    ));
    parts.join("; ")
}

#[cfg(test)]
#[path = "tests120.rs"]
mod tests;
