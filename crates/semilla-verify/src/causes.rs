//! The cause of each compiled difference of a step (design 106.22, R106.22-1), and the part
//! "what it causes" of the block of each statement (R106.22-2).
//!
//! The pass reads only the data that the step has after the map: the compared bodies, the
//! graph changes of each body, the entries, and the dependence data (the bodies of each entry,
//! the symbol links, the expansions of the macro calls, the reverse call graph). It searches
//! for no new cause, and it changes no entry, no owner, and no line of the remaining diff.

use std::collections::{BTreeMap, BTreeSet};

use semilla_core::Fact;
use semilla_core::causes::{CauseClass, CompiledCauses, CompiledDifference};
use semilla_core::report::FlowReport;

use crate::flow::BodyChanges;

#[path = "causes_fields.rs"]
mod fields;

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
    /// The two sides of the step.
    sides: [&'a semilla_syntax::Workspace; 2],
    /// [R124-1] The ids of the entries whose edits are each a plain comment.
    comments: BTreeSet<String>,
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

/// [R120.2-1] The edits of one entry and the items that they change on each side: the item of
/// each edit that can change a definition for its users (rule 1 of the symbol links), and each
/// parent of a member (a field changes its type, rule 3). An edit in the body of a function does
/// not change the function for its callers (rule 2).
#[derive(Clone, Debug, Default)]
struct Changed {
    items: [BTreeSet<String>; 2],
    /// [R120.8-1] The fields that the entry changes.
    fields: fields::FieldChange,
    /// [R124-1] True if each edit of the entry is a plain comment: a plain comment is no token
    /// of the compiler, so no compiled code and no macro input holds it.
    comment: bool,
    /// [R124-4] True if each edit of the entry that can change a definition adds or removes a
    /// member of an `impl` or a trait (the entry is no pair of the step).
    members: bool,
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
                        .chain(assoc_type_container(sides[side], &anchor.item))
                })
                .chain(pair[side].clone())
                .collect()
        });
        let fields = fields::FieldChange::of(counted(), sides, old.is_some());
        let members = old.is_none()
            && counted().next().is_some()
            && counted().all(|edit| {
                let added = matches!(edit.kind, semilla_syntax::EditKind::ItemAdded | semilla_syntax::EditKind::ItemRemoved);
                let member = [&edit.before, &edit.after].into_iter().zip(sides).any(|(anchor, ws)| {
                    anchor.as_ref().and_then(|anchor| ws.items.get(&anchor.item)).is_some_and(|item| {
                        crate::links::enclosing(ws, item, &[semilla_syntax::ItemKind::Impl, semilla_syntax::ItemKind::Trait]).is_some()
                    })
                });
                added && member
            });
        let comment = !edits.is_empty()
            && edits.iter().all(|edit| {
                outcome
                    .edits
                    .get(*edit)
                    .is_some_and(|edit| edit.kind == semilla_syntax::EditKind::Comment)
            });
        Changed {
            items,
            fields,
            comment,
            members,
        }
    }

    /// True if the entry changes an item that a body uses on one of the two sides.
    fn used_by(&self, key: &Key) -> bool {
        self.items.iter().zip(&key.uses).any(|(items, uses)| !items.is_disjoint(uses))
    }
}

/// [R124-8] The `impl` or the trait that holds an associated type. The compiler normalizes
/// `Self::Item` in each body of the `impl` to the type of the member, so a changed associated
/// type changes its container for the bodies inside it. The container of a member is the
/// smallest `impl` or trait whose range holds it (rule 3 of design 44).
fn assoc_type_container(ws: &semilla_syntax::Workspace, path: &str) -> Option<String> {
    let item = ws.items.get(path).filter(|item| item.kind == semilla_syntax::ItemKind::Type)?;
    crate::links::enclosing(ws, item, &[semilla_syntax::ItemKind::Impl, semilla_syntax::ItemKind::Trait]).map(|container| container.path.clone())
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
struct Found<'s> {
    causes: Vec<String>,
    by: Vec<&'static str>,
    /// [R124-1] The entries that are never a cause: each edit of the entry is a plain comment.
    comments: &'s BTreeSet<String>,
}

impl Found<'_> {
    /// [R120.1-1] Adds the entries of one dependence. Each entry is in the list one time (two
    /// macro calls or two callees of one body can name one entry). [R124-1] An entry whose
    /// edits are each a plain comment is no cause on any dependence.
    fn add(&mut self, ids: Vec<String>, words: &'static str) {
        let ids: Vec<String> = ids.into_iter().filter(|id| !self.comments.contains(id)).collect();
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
    /// (design 44), or an item that it changes on the side of the body (R120.2-1). [R124-4] For
    /// an entry that only adds or removes members, the body must name a member item. [R120.8-1] For
    /// an entry that changes only fields, a link through the type or through a function (whose
    /// signature names the type) counts only when the fields can change the compiled code of the
    /// body; a link through a constant or a static (rustc evaluates it) always counts.
    fn names(&self, fact: &Fact, changed: &Changed, key: &Key) -> bool {
        // [R124-4] An added or a removed member changes its `impl` for the symbol links (rule 3
        // of design 44), and a call names the `impl` that it resolves through. So the link of
        // the `impl` names each member of it. The body uses the member only when it names the
        // member item itself.
        if changed.members {
            return changed.used_by(key);
        }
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
        let mut found = Found {
            causes: Vec::new(),
            by: Vec::new(),
            comments: &self.comments,
        };
        self.used(key, &mut found);
        // A body of one side that only entries "syntax only" list (R124-2): the macro call adds
        // or removes it.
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
                chain::FALLBACK,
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
        // [R128-11] An expansion or an edit inside the text of a body with an equal MIR text
        // changes none of its compiled code: only the definitions that the text names can.
        let own_text = !key.equal_text;
        add(
            self.flow
                .expansions
                .iter()
                .filter(|site| own_text && site.bodies.iter().any(|line| line.starts_with(&format!("{name} ("))))
                .flat_map(|site| site.owners.iter().cloned())
                .collect(),
            "the expansion of a macro call",
        );
        let parents: Vec<String> = parents(name).into_iter().filter(|_| own_text).collect();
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
        let callees = self.callees(name);
        add(
            callees
                .iter()
                .map(|callee| Key {
                    name: callee,
                    item: self.index.item_of_name(callee),
                    one_side: false,
                    uses: Default::default(),
                    fields: fields::BodyFields::default(),
                    equal_text: false,
                })
                .filter(|callee| self.edit(callee))
                .flat_map(|callee| self.own_entries(&callee))
                .collect(),
            "it calls a changed body",
        );
        // [R128-3] The drop glue of a type changes with the entries that change the type: a
        // field or a variant (a member changes its parent, rule 3 of design 44), on the side of
        // either record. The drop function of a `Drop` impl is a callee above. The glue is a body
        // that the compiler makes and that no compare of an entry sees, so an entry with the
        // compare "no code" counts here, as on the dependences that read a MIR place (R120.1-2).
        let glue = self.verdict_names(name, crate::equiv::CHANGED_GLUE);
        add(self.changing(&glue), "the drop glue of a type that it drops changes");
        // [R128-9] The layout of a type that the body reads through code from outside the
        // workspace changes with the entries that change the type, as the glue above.
        let layouts = self.verdict_names(name, crate::equiv::CHANGED_LAYOUT);
        add(self.changing(&layouts), "the layout of a type that it reads changes");
    }

    /// [R128-3] [R128-9] The entries with a place that change one of the types: a field or a
    /// variant changes its parent (rule 3 of design 44), on the side of either record.
    fn changing(&self, types: &[String]) -> Vec<String> {
        self.facts
            .iter()
            .zip(&self.changed)
            .filter(|(fact, changed)| placed(fact) && changed.items.iter().any(|items| types.iter().any(|ty| items.contains(ty))))
            .map(|(fact, _)| fact.id.clone())
            .collect()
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
        let mut uses = self.uses(body);
        // [R124-8] A nested body (a closure) is a part of the function of its source item: it
        // uses the `impl` or the trait that holds that function, as the function does.
        for (side, uses) in uses.iter_mut().enumerate() {
            let held = item.as_ref().and_then(|item| self.sides[side].items.get(item));
            let container = held
                .and_then(|held| crate::links::enclosing(self.sides[side], held, &[semilla_syntax::ItemKind::Impl, semilla_syntax::ItemKind::Trait]));
            uses.extend(container.map(|container| container.path.clone()));
        }
        // [R124-3] A body with an equal MIR text uses each constant whose new value its
        // equal-MIR check finds, on each side.
        let equal_text = matches!(body.status, crate::BodyStatus::Equal { .. });
        let constants = self.verdict_names(&body.name, crate::equiv::CHANGED_CONSTANT);
        for uses in &mut uses {
            uses.extend(constants.iter().cloned());
        }
        let key = Key {
            name: &body.name,
            item,
            one_side: matches!(body.status, crate::BodyStatus::BeforeOnly | crate::BodyStatus::AfterOnly),
            uses,
            fields: fields::BodyFields::of(body.elements.as_ref(), &self.places, self.sides),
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
        // [R124-2] A body of one side is added or removed with its item: it is a direct part of
        // each entry that lists it (the entry that adds or removes the item). An entry "syntax
        // only" (a macro call, R92.3-1) has no code of its own: a body that only such entries
        // list comes from the expansion, and the dependences below give its causes (the code of
        // a changed macro definition, the macro call).
        let own = self.own_entries(&key);
        let code = self.facts.iter().any(|fact| own.contains(&fact.id) && !fact.syntax_only);
        if key.one_side && code {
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
        let [old, new] = self
            .sides
            .map(|ws| ws.files.iter().filter(|(path, _)| crate::files::is_manifest(path)).collect::<Vec<_>>());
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
    let changed: Vec<Changed> = (0..facts.len()).map(|at| Changed::of(at, outcome, [input.before, input.after])).collect();
    let comments = facts
        .iter()
        .zip(&changed)
        .filter(|(_, changed)| changed.comment)
        .map(|(fact, _)| fact.id.clone())
        .collect();
    let causes = Causes {
        facts,
        flow,
        bodies: &outcome.flow_changes,
        by_macro,
        by_element,
        index: crate::checks::BodyIndex::new(&outcome.bodies, input.after, input.before),
        changed,
        places: crate::links::Places::new([input.before, input.after]),
        sides: [input.before, input.after],
        comments,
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
    let parts = statement_parts(outcome, flow, &compiled);
    for (statement, part) in outcome.report.method_calls.iter_mut().zip(parts) {
        statement.causes = part;
    }
    let compiled = placed_entries(&mut outcome.report.facts, compiled);
    outcome.report.compiled = Some(caused_type_changes(&mut outcome.report.facts, compiled));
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

/// [R106.22-1] The causes of each statement of the report, from the classes of the compiled
/// differences.
fn statement_parts(outcome: &crate::StepOutcome, flow: &FlowReport, compiled: &CompiledCauses) -> Vec<String> {
    let one_side: BTreeSet<&str> = outcome
        .bodies
        .iter()
        .filter(|body| matches!(body.status, crate::BodyStatus::BeforeOnly | crate::BodyStatus::AfterOnly))
        .map(|body| body.name.as_str())
        .collect();
    outcome
        .report
        .method_calls
        .iter()
        .map(|statement| {
            Statement {
                facts: &outcome.report.facts,
                flow,
                compiled,
                one_side: &one_side,
            }
            .causes(&statement.id)
        })
        .collect()
}

/// [R128-16] An entry of the compiled code of bodies with no edit, whose bodies each change only
/// by the place of a macro call, has its cause: the spotlight goes, and the note names the cause.
fn placed_entries(facts: &mut [Fact], compiled: CompiledCauses) -> CompiledCauses {
    let placed: BTreeSet<&str> = compiled
        .differences
        .iter()
        .filter(|found| found.by == ONLY_PLACE || found.by == POSITION)
        .map(|found| found.body.as_str())
        .collect();
    let explained = |fact: &&mut Fact| {
        fact.spotlight
            && fact.reason.is_none()
            && fact.category == semilla_core::Category::Indirect
            && !fact.affected.is_empty()
            && fact.affected.iter().all(|body| placed.contains(body.as_str()))
    };
    for fact in facts.iter_mut().filter(explained) {
        fact.spotlight = false;
        fact.spotlight_why = None;
        let text = format!("the cause: {ONLY_PLACE}");
        fact.note = Some(match fact.note.take() {
            Some(note) => format!("{note}; {text}"),
            None => text,
        });
    }
    compiled
}

/// [R128-14] An entry "type change" is a change of a declaration, and its compare reads the
/// bodies that use the declaration (R90.2-4). A body whose indirect difference names the entry
/// as a possible cause uses it by a fact of the compiler (a symbol, a drop glue, a layout), and
/// its compiled code differs. So the compare of such an entry is never "code equal" and never
/// "no code" (an added field changes the layout and the drop glue of its type). Returns the
/// classes that it reads.
fn caused_type_changes(facts: &mut [Fact], compiled: CompiledCauses) -> CompiledCauses {
    let named: BTreeSet<&str> = compiled
        .differences
        .iter()
        .filter(|found| found.class == CauseClass::Indirect)
        .flat_map(|found| found.causes.iter().map(String::as_str))
        .collect();
    facts
        .iter_mut()
        .filter(|fact| {
            fact.kind == Some(semilla_core::report::EntryKind::TypeChange)
                && matches!(fact.compare, semilla_core::Compare::CodeEqual | semilla_core::Compare::NoCode)
        })
        .filter(|fact| named.contains(fact.id.as_str()))
        .for_each(|fact| fact.compare = semilla_core::Compare::CodeDifferent);
    compiled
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
        let stated: Vec<&semilla_core::treejudge::PairPlaces> = pairs.iter().filter(|pair| !pair.statements.is_empty()).collect();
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

/// The data of the part "what it causes" of the statements of a step.
struct Statement<'a> {
    facts: &'a [Fact],
    flow: &'a FlowReport,
    compiled: &'a CompiledCauses,
    /// The names of the bodies that only one version has.
    one_side: &'a BTreeSet<&'a str>,
}

impl Statement<'_> {
    /// [R106.22-2] The part "what it causes" of one statement: the hidden graph changes of its
    /// entries, then the other graph changes, then the graph changes of the bodies that its
    /// entries add or remove (R124-6), then the count of the indirect differences that name one
    /// of its entries. A statement with no entry has no part.
    fn causes(&self, id: &str) -> String {
        let entries: Vec<&str> = self
            .facts
            .iter()
            .filter(|fact| !id.is_empty() && fact.source.iter().any(|source| source == id))
            .map(|fact| fact.id.as_str())
            .collect();
        if entries.is_empty() {
            return String::new();
        }
        let graphs: Vec<&semilla_core::report::EntryGraph> = entries.iter().filter_map(|entry| self.flow.entries.get(*entry)).collect();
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
        parts.extend(self.added_or_removed(&entries));
        if parts.is_empty() {
            parts.push("no control-flow change".into());
        }
        parts.push(format!(
            "{} indirect difference(s) name it as a possible cause",
            self.compiled.naming(&entries)
        ));
        parts.join("; ")
    }

    /// [R124-6] The graph changes of the bodies that the entries of a statement add or remove,
    /// when the changes go to a different entry. A body that only one version has is a direct
    /// part of each entry that lists it (R124-2), so its graph is an effect of the statement too.
    /// The entries are the other causes of the compiled differences of such bodies.
    fn added_or_removed(&self, entries: &[&str]) -> Option<String> {
        let others: BTreeSet<&str> = self
            .compiled
            .differences
            .iter()
            .filter(|found| self.one_side.contains(found.body.as_str()) && found.causes.iter().any(|cause| entries.contains(&cause.as_str())))
            .flat_map(|found| found.causes.iter().map(String::as_str))
            .filter(|cause| !entries.contains(cause))
            .collect();
        let graphs: Vec<(&str, &str)> = self
            .facts
            .iter()
            .filter(|fact| others.contains(fact.id.as_str()))
            .filter_map(|fact| self.flow.entries.get(&fact.id).map(|graph| (fact.id.as_str(), graph.summary.as_str())))
            .filter(|(_, summary)| !summary.is_empty())
            .collect();
        if graphs.is_empty() {
            return None;
        }
        let ids: Vec<&str> = graphs.iter().map(|(id, _)| *id).collect();
        let summaries: Vec<&str> = graphs.iter().map(|(_, summary)| *summary).collect();
        Some(format!(
            "the bodies that its entries add or remove, in {}: {}",
            ids.join(", "),
            summaries.join(", ")
        ))
    }
}

#[cfg(test)]
#[path = "tests120.rs"]
mod tests;
