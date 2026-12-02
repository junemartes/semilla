//! The lines of the expanded code of a step (`expand::apply`): the line of each changed call
//! site, its owner facts and its cause, the folded lines of each fact, and the proof lines.

use std::collections::{BTreeMap, BTreeSet};

use semilla_core::matcher::Key;
use semilla_core::report::{ExpansionSite, Fact, FlowBody, FlowReport};

use super::{
    Chain, DIFF_LIMIT, ExpandedFact, Expansion, ExpansionUnit, LARGE_EXPANSION, NO_CHANGED_INPUT, NO_PLACE, NOT_KNOWN_RESULT, Site, chain_inputs,
    changed_text, context_only, cut_diff, definition_text, dependency_change, inner_call, input_facts, large_text, line_diff, lock_fact_names,
    lock_identities, macro_text, made_text, moves_with_call, not_known, shown,
};
use crate::inputs::{self, State};
use crate::{StepInput, StepOutcome};

/// The facts of the compare of each pair of expansions, or the cause. The key is the module and the text of each side: the module gives the answers of the made
/// items (R114-5).
type ExpansionFacts = BTreeMap<[(String, String); 2], Result<Vec<ExpandedFact>, String>>;

/// The places that stay for each pair of a call and a definition.
pub(super) type StayPlaces = BTreeMap<(String, String), BTreeSet<(String, usize, usize)>>;

/// The identities of the packages of `Cargo.lock` on each side.
type Locks = [Option<BTreeMap<String, BTreeSet<String>>>; 2];

/// The indexes of the facts that name the package `name` of `Cargo.lock`.
fn lock_facts(facts: &[Fact], name: &str) -> Vec<usize> {
    facts
        .iter()
        .enumerate()
        .filter(|(_, fact)| lock_fact_names(fact, name))
        .map(|(index, _)| index)
        .collect()
}

/// The owner facts and the cause of the line of one call site.
struct Owned {
    owners: Vec<usize>,
    cause: String,
    not_seen: Vec<String>,
}

impl Owned {
    /// Adds a part to the cause, after a semicolon when the cause has a text.
    fn add_cause(&mut self, text: String) {
        self.cause = if self.cause.is_empty() {
            text
        } else {
            format!("{}; {text}", self.cause)
        };
    }
}

/// The result line and the facts of one call site, and true when a doc test of a made item
/// changes (R123-19).
type SiteResult = (&'static str, Vec<String>, bool);

/// The state of one pass over the call sites of a step. The flow report goes back into the
/// outcome at the end of the pass (`Pass::finish`).
pub(super) struct Pass<'p> {
    input: &'p StepInput<'p, 'p>,
    outcome: &'p mut StepOutcome,
    pub(super) flow: FlowReport,
    /// The count of the different configurations of the two sides.
    config_count: usize,
    /// R65.10-1: the identity of each package of a registry or of git in `Cargo.lock`.
    locks: Locks,
    /// R73.1-1: each entry of `Cargo.lock`, also a path package, for the kind of a crate outside
    /// the tree.
    entries: Locks,
    cache: ExpansionFacts,
    /// The fold key, the line, and the item of the call, by the identity of the owner fact.
    by_fact: BTreeMap<String, Vec<(String, String, String)>>,
}

impl<'p> Pass<'p> {
    pub(super) fn new(input: &'p StepInput<'p, 'p>, outcome: &'p mut StepOutcome, units: [&[ExpansionUnit]; 2]) -> Self {
        let [old_units, new_units] = units;
        let all_configs: BTreeSet<&str> = new_units.iter().chain(old_units).map(|unit| unit.config.as_str()).collect();
        let flow = outcome.report.flow.take().unwrap_or_default();
        let locks = [lock_identities(input.before), lock_identities(input.after)];
        let entries = [inputs::lock_entries(input.before), inputs::lock_entries(input.after)];
        Pass {
            input,
            outcome,
            flow,
            config_count: all_configs.len(),
            locks,
            entries,
            cache: BTreeMap::new(),
            by_fact: BTreeMap::new(),
        }
    }

    fn dependency(&self, expansion: &Expansion) -> Option<(String, Option<String>)> {
        dependency_change(expansion, &self.locks)
    }

    /// R65.10-2: the equal calls of each macro of a package whose identity changes: one count
    /// line under the fact of the package.
    pub(super) fn stay_places(&self, equal: &[Site]) -> StayPlaces {
        let mut stay: StayPlaces = BTreeMap::new();
        for site in equal {
            if let Some(new) = site.new
                && let Some((name, Some(_))) = self.dependency(new)
            {
                stay.entry((name, macro_text(new)))
                    .or_default()
                    .insert((new.file.clone(), new.line, new.col));
            }
        }
        stay
    }

    /// Adds the line of one call site: its owners, its cause, the line under the first owner
    /// fact, and the marks of the bodies at the call.
    pub(super) fn site(&mut self, sites: &[Site], site: &Site, compare: &impl Fn(&Expansion, &Expansion, &str) -> Result<Vec<ExpandedFact>, String>) {
        let any = site.new.or(site.old).expect("a site has a side");
        // R73.2-1: the definitions of the chain as inputs, for a changed call.
        let chain = if site.old.is_some() && site.new.is_some() {
            chain_inputs(self.input, self.outcome, [site.old, site.new], &self.entries)
        } else {
            Chain::default()
        };
        let moved = self.moved(site, &chain);
        let Some((result, facts, doc_test)) = self.result(site, moved.as_ref(), compare) else {
            return;
        };
        let at_side = usize::from(site.new.is_some());
        let at = site.at[at_side]
            .as_ref()
            .map_or_else(|| format!("{} (no item)", any.module), std::string::ToString::to_string);
        // R63.9-3: a call with no place in a file of the workspace says so.
        let place = if any.file.is_empty() {
            NO_PLACE.to_string()
        } else {
            format!("{}:{}{}", any.file, if at_side == 0 { "-" } else { "" }, any.line)
        };
        let mut owned = self.chain_owners(sites, site, any, chain);
        self.input_owners(site, any, moved.is_some(), result, &mut owned);
        self.read_owners(site, &mut owned);
        self.holder_owners(site, moved.is_some(), &mut owned);
        // R72.1-3: a pair of two calls by a weak key says so.
        if let Some(key) = site.key.filter(Key::weak).filter(|_| site.old.is_some() && site.new.is_some()) {
            owned.add_cause(format!("the two calls are {}", key.words()));
        }
        let Owned { owners, cause, .. } = owned;
        let configs = if site.configs.len() == self.config_count {
            Vec::new()
        } else {
            site.configs.clone()
        };
        let shown_call = shown(any);
        let summary = facts.join("; ");
        let key = format!(
            "{result}: {}: {summary}{}",
            definition_text(any),
            if cause.is_empty() { String::new() } else { format!("; {cause}") }
        );
        let shown_text = |e: Option<&Expansion>| e.map_or_default(|e| semilla_core::text::without_unique(&e.text));
        let diff = cut_diff(
            &line_diff(&shown_text(site.old), &shown_text(site.new)),
            DIFF_LIMIT,
            &semilla_core::budget::expansion_command(&place, self.outcome.report.step),
        );
        let owner_ids: Vec<String> = owners.iter().map(|index| self.outcome.report.facts[*index].id.clone()).collect();
        if doc_test {
            self.outcome.doc_test_owners(&owners);
        }
        self.fact_line(any, [&at, &place, &shown_call], result, &summary, &owner_ids);
        let bodies = self.body_lines(site, any, &place, &shown_call, result);
        self.flow.expansions.push(ExpansionSite {
            call: shown_call,
            at,
            place,
            definition: definition_text(any),
            result: result.to_string(),
            configs,
            facts,
            cause,
            owners: owner_ids,
            diff,
            key,
            bodies,
        });
    }

    /// R65.1-4: a call whose expansion changes only by its context, on the evidence of the
    /// compiler: the texts with the marks of the context are equal, the call text is equal, the
    /// identities of the definitions are equal, no definition of the workspace in the chain
    /// changes, and no fact has an edit in the input of the call.
    ///
    /// R71.1-3: an edit in the input of the call does not stop the rule when each changed value
    /// of the context moves with the call (a line or a column of the call, or the name of its
    /// item after a rename): the edit has its own fact, and the expansion changes only by the
    /// place. Such a line goes under no fact: the step section has one line for the calls of the
    /// macro.
    fn moved(&self, site: &Site, chain: &Chain) -> Option<String> {
        let names = [0, 1].map(|side| {
            site.at[side]
                .as_ref()
                .map_or_default(|at| at.item.rsplit("::").next().unwrap_or(&at.item).to_string())
        });
        match (site.old, site.new) {
            (Some(old), Some(new))
                if chain.owners.is_empty()
                    && chain.known.is_empty()
                    && (input_facts(self.input, self.outcome, site).is_empty() || moves_with_call(old, new, &names)) =>
            {
                context_only(old, new)
            }
            _ => None,
        }
    }

    /// The result line and the facts of one call site, or `None` for a site with no side.
    fn result(
        &mut self,
        site: &Site,
        moved: Option<&String>,
        compare: &impl Fn(&Expansion, &Expansion, &str) -> Result<Vec<ExpandedFact>, String>,
    ) -> Option<SiteResult> {
        Some(match (site.old, site.new) {
            // R66.11-1: a text with a part that the driver cannot print is never equal to another
            // text. The line names the cause, with no compare and no proof.
            (Some(old), Some(new)) if !not_known(old).is_empty() || !not_known(new).is_empty() => {
                let mut causes = not_known(old);
                for cause in not_known(new) {
                    if !causes.contains(&cause) {
                        causes.push(cause);
                    }
                }
                (
                    NOT_KNOWN_RESULT,
                    causes.iter().map(|cause| format!("not known: {cause}")).collect(),
                    false,
                )
            }
            (Some(old), Some(new)) => {
                if let Some(moved) = moved.cloned() {
                    ("expansion changed", vec![moved], false)
                } else if old.text.len().max(new.text.len()) > LARGE_EXPANSION {
                    // A large text gets no compare: the line gives the changed lines, the sizes,
                    // and the command that prints the full text (R71.1-1).
                    ("expansion changed", vec![large_text(old, new, self.outcome.report.step)], false)
                } else {
                    let found = self
                        .cache
                        .entry([(old.module.clone(), old.text.clone()), (new.module.clone(), new.text.clone())])
                        .or_insert_with(|| compare(old, new, &site.crate_name));
                    let doc_test = found.as_ref().is_ok_and(|list| list.iter().any(|(.., doc_test)| *doc_test));
                    let facts: Vec<String> = match found {
                        Ok(list) if list.is_empty() => vec!["no fact: the two texts differ only in the layout".to_string()],
                        // R63.9-8: a fact of the whole virtual file (`src/lib.rs: changed`) names
                        // a file that the author does not have: the line gives the changed text.
                        Ok(list) if list.iter().all(|(text, ..)| text.starts_with("src/lib.rs:")) => vec![changed_text(&old.text, &new.text)],
                        Ok(list) => list.iter().map(|(text, category, _)| format!("{text} [{}]", category.name())).collect(),
                        Err(error) => vec![format!("not compared: {error}"), changed_text(&old.text, &new.text)],
                    };
                    ("expansion changed", facts, doc_test)
                }
            }
            (None, Some(new)) => ("expansion added", vec![made_text("makes", new)], false),
            (Some(old), None) => ("expansion removed", vec![made_text("made", old)], false),
            (None, None) => return None,
        })
    }

    /// R73.2-1: the owner of the line is the set of the changed inputs that reach it, with the
    /// nearest facts of each one: the definitions of the chain (a changed definition owns a
    /// changed expansion; an added or a removed call belongs to the edit of the call), the input
    /// of the call, and the files that its code reads. This part gives the owners of the chain.
    fn chain_owners(&self, sites: &[Site], site: &Site, any: &Expansion, chain: Chain) -> Owned {
        let Chain {
            mut owners,
            causes,
            known,
            not_seen,
        } = chain;
        // R65.10-2: a changed expansion of a macro of a package whose identity changes in
        // `Cargo.lock` (a new version, source, or checksum): the fact of the package owns it, as a
        // changed definition of the chain.
        let mut causes = causes;
        if let (Some(_), Some(new)) = (site.old, site.new)
            && let Some((name, Some(change))) = self.dependency(new)
        {
            let found: Vec<usize> = lock_facts(&self.outcome.report.facts, &name)
                .into_iter()
                .filter(|index| !owners.contains(index))
                .collect();
            if !found.is_empty() {
                owners.splice(0..0, found);
                causes.insert(0, (name.clone(), format!("the package `{name}` ({change})")));
            }
        }
        // R63.9-4: a changed definition of a call in the input of this call: the cause names
        // that call (`mkfn!(made, add!(4; 5))` changes through `add!(4; 5)`).
        let mut causes: Vec<String> = causes
            .into_iter()
            .map(|(name, cause)| match inner_call(sites, site, &name) {
                Some(call) if name != any.name => format!("{cause} through the inner call `{call}`"),
                _ => cause,
            })
            .collect();
        causes.extend(known);
        let cause = causes
            .iter()
            .map(|cause| {
                if cause.starts_with("the definition of ") {
                    cause.clone()
                } else {
                    format!("from {cause}")
                }
            })
            .collect::<Vec<_>>()
            .join(", ");
        Owned { owners, cause, not_seen }
    }

    /// The facts with an edit in the input of the call. A call that only moves (R71.1-3) has no
    /// owner of its input. A call with no place has an input that Semilla does not see.
    fn input_owners(&self, site: &Site, any: &Expansion, moved: bool, result: &str, owned: &mut Owned) {
        let input_owners: Vec<usize> = if moved {
            Vec::new()
        } else {
            input_facts(self.input, self.outcome, site)
                .into_iter()
                .filter(|index| !owned.owners.contains(index))
                .collect()
        };
        if any.file.is_empty() {
            owned.not_seen.push(format!(
                "the input of the call (its tokens come from a macro with no record: `{}`)",
                any.via
            ));
        }
        if !input_owners.is_empty() {
            let word = match result {
                "expansion added" => "the step adds the call or its input",
                "expansion removed" => "the step removes the call or its input",
                _ => "the input of the call changes",
            };
            owned.add_cause(word.to_string());
        }
        owned.owners.extend(input_owners);
    }

    /// R63.9-6, R73.1-1: a file that the code of the call reads (`include_str!`,
    /// `include_bytes!`, `include!`) is an input: a changed file owns the expansion with the
    /// facts of the file. A file outside the tree is an input that Semilla does not see.
    fn read_owners(&self, site: &Site, owned: &mut Owned) {
        let reads: BTreeSet<&String> = [site.old, site.new].iter().flatten().flat_map(|e| e.reads.iter()).collect();
        for file in reads {
            match inputs::file_state([self.input.before, self.input.after], file) {
                State::Changed => {
                    let found: Vec<usize> = inputs::file_facts(&self.outcome.report.facts, file)
                        .into_iter()
                        .filter(|index| !owned.owners.contains(index))
                        .collect();
                    if !found.is_empty() {
                        inputs::extend(&mut owned.owners, found);
                        owned.add_cause(format!("the code of the call reads `{file}`, which the step changes"));
                    }
                }
                State::NotSeen(text) => owned.not_seen.push(text),
                State::Same => {}
            }
        }
    }

    /// No owner fact (a definition outside the tree with a new identity, a call that moves, or
    /// no changed input): only an indirect fact of the body that holds the call owns the line
    /// (R63.9-7). Each other fact of that body has a different cause. R73.3-1: the negative
    /// sentence shows only with full data; else the cause is not known.
    fn holder_owners(&self, site: &Site, moved: bool, owned: &mut Owned) {
        if !owned.owners.is_empty() {
            return;
        }
        let holder = site.at[1].as_ref().or(site.at[0].as_ref()).map_or_default(|at| at.item.clone());
        owned.owners.extend(
            self.outcome
                .report
                .facts
                .iter()
                .enumerate()
                .filter(|(_, fact)| !holder.is_empty() && fact.part == "indirect change" && fact.affected.contains(&holder))
                .map(|(index, _)| index),
        );
        if moved {
            owned.cause = "the context of the call changes".to_string();
        } else if owned.cause.is_empty() {
            // R73.3-1: the text of the call is an input too. A call of one side only, or two call
            // texts that differ, is a changed input with no fact at its place (a pair of two
            // different calls): never the negative sentence.
            owned.cause = match (site.old, site.new) {
                (None, Some(_)) => "the call is only in the tree after the step, and no fact has its place".to_string(),
                (Some(_), None) => "the call is only in the tree before the step, and no fact has its place".to_string(),
                (Some(old), Some(new)) if old.call != new.call => format!(
                    "the text of the call changes ({}), and no fact has its place",
                    changed_text(&old.call, &new.call)
                ),
                _ => inputs::no_owner_cause(&owned.not_seen, NO_CHANGED_INPUT),
            };
        }
    }

    /// R63.9-7: the line goes under one fact, the first owner (a changed definition of the chain,
    /// else an edit of the input, else a changed file that the code reads). The line names the
    /// other owners; their own lines do not repeat it.
    ///
    /// R65.2-2: an added or a removed expansion that makes no item is code of the edit of the
    /// call, which the fact of the call shows: the line is only in the step section. An added or
    /// a removed expansion that makes items, and each changed expansion, go under the fact.
    fn fact_line(&mut self, any: &Expansion, texts: [&String; 3], result: &str, summary: &str, owner_ids: &[String]) {
        let [at, place, shown_call] = texts;
        let under_fact = result == "expansion changed" || result == NOT_KNOWN_RESULT || !any.items.is_empty();
        let Some((first, others)) = owner_ids.split_first().filter(|_| under_fact) else {
            return;
        };
        let prefix = if any.kind == "derive" {
            format!("derived `{}` of `{at}`", any.name)
        } else if any.file.is_empty() {
            format!("{shown_call} ({place})")
        } else {
            format!("{shown_call} at `{at}` ({place})")
        };
        let also = if others.is_empty() {
            String::new()
        } else {
            let limit = semilla_core::report::REACH_FOLD_NAMES;
            let more = if others.len() > limit {
                format!(", and {} more", others.len() - limit)
            } else {
                String::new()
            };
            format!(
                " (also the change of {}{more})",
                others.iter().take(limit).cloned().collect::<Vec<_>>().join(", ")
            )
        };
        let line = format!("{prefix}: {result}: {summary}{also}");
        let fold = format!("{}|{result}|{summary}{also}", any.name);
        self.by_fact.entry(first.clone()).or_default().push((fold, line, at.clone()));
    }

    /// The compiled check of the expanded code (R63.3-9): the line of each body that holds the
    /// call or that the expansion makes, from the control flow section (60, 61). A body line
    /// with no edit names the changed expansion at its place.
    fn body_lines(&mut self, site: &Site, any: &Expansion, place: &str, shown_call: &str, result: &str) -> Vec<String> {
        let at_side = usize::from(site.new.is_some());
        let holder = site.at[at_side].as_ref().map_or_default(|at| at.item.clone());
        // [R128-15] The body of the holder by its place: the compiler gives the place of the body,
        // and the item tree gives the lines of the holder. A function with the name of a module
        // has a number in the item tree and none in the compiled code.
        let lines = [self.input.before, self.input.after][at_side]
            .items
            .get(&holder)
            .filter(|item| {
                matches!(
                    item.kind,
                    semilla_syntax::ItemKind::Fn | semilla_syntax::ItemKind::Const | semilla_syntax::ItemKind::Static
                )
            })
            .map(|item| (item.file.clone(), item.line_start..=item.line_end));
        let in_holder = |body: &FlowBody| {
            !body.name.contains("::{")
                && body.place.rsplit_once(':').is_some_and(|(file, line)| {
                    let line = line.trim_start_matches('-').parse::<usize>().ok();
                    lines
                        .as_ref()
                        .is_some_and(|(own, range)| own == file && line.is_some_and(|line| range.contains(&line)))
                })
        };
        // A body of a derive is a method of the impl of its trait (`<shop::Point as
        // std::fmt::Debug>::fmt`); two derives of one type have one place.
        let at_call = |body: &FlowBody| {
            if any.kind == "derive" {
                body.place == place && body.name.contains(&format!("::{}>", any.name))
            } else {
                body.name == holder || body.place == place || in_holder(body)
            }
        };
        let bodies: Vec<String> = self
            .flow
            .bodies
            .iter()
            .filter(|body| at_call(body))
            .map(|body| format!("{} ({}): {}", body.name, body.place, body.line))
            .collect();
        if result == "expansion changed" || result == NOT_KNOWN_RESULT {
            let mark = format!(
                "; the expansion of {shown_call} changes ({})",
                semilla_core::budget::expansion_command(place, self.outcome.report.step)
            );
            for body in self.flow.bodies.iter_mut().filter(|body| {
                let no_edit = body.line.contains("no edit in the body") || body.line.contains("(R124-9)");
                at_call(body) && no_edit && !body.line.contains("; the expansion of ")
            }) {
                body.line.push_str(&mark);
            }
        }
        bodies
    }

    /// The lines of each fact (R63.3-3): equal changes of one macro fold into one line with the
    /// count (R63.3-4). R76.1-1: a count names the command of the step: the expansion section of
    /// its full text has each call.
    pub(super) fn fact_lines(&mut self) {
        let full_step = semilla_core::budget::step_text_command(self.outcome.report.step);
        for (id, lines) in std::mem::take(&mut self.by_fact) {
            let mut folded: Vec<(String, Vec<(String, String)>)> = Vec::new();
            for (fold, line, at) in lines {
                match folded.iter_mut().find(|(key, _)| *key == fold) {
                    Some((_, list)) => list.push((line, at)),
                    None => folded.push((fold, vec![(line, at)])),
                }
            }
            let mut out: Vec<String> = folded.into_iter().map(|(fold, list)| fold_line(&fold, &list, &full_step)).collect();
            let more = out.len().saturating_sub(crate::flow::FACT_LINES);
            out.truncate(crate::flow::FACT_LINES);
            if more > 0 {
                out.push(format!("… {more} more ({full_step})"));
            }
            self.flow.expansion_lines.insert(id, out);
        }
    }

    /// R65.10-2: the count of the equal calls of each macro of a package whose identity changes,
    /// under the fact of the package.
    pub(super) fn stay_lines(&mut self, stay: &StayPlaces) {
        for ((name, shown), calls) in stay {
            let Some(&first) = lock_facts(&self.outcome.report.facts, name).first() else {
                continue;
            };
            let id = self.outcome.report.facts[first].id.clone();
            let line = format!(
                "{} expansion{} of {shown} stay{} the same",
                calls.len(),
                if calls.len() == 1 { "" } else { "s" },
                if calls.len() == 1 { "s" } else { "" }
            );
            self.flow.expansion_lines.entry(id).or_default().push(line);
        }
    }

    /// A changed definition whose calls all have an equal expansion (R63.3-6): the proof line.
    pub(super) fn proof_lines(&mut self, new_units: &[ExpansionUnit], equal: &BTreeSet<(String, usize, usize)>) {
        for fact in &self.outcome.report.facts {
            if self.flow.expansion_lines.contains_key(&fact.id) {
                continue;
            }
            let Some(item) = fact.at.as_ref().map(|at| at.item.as_str()) else {
                continue;
            };
            let Some(name) = item.rsplit("::").next().and_then(|short| short.strip_suffix('!')) else {
                continue;
            };
            // The definition of the fact: a macro of the workspace in the file of the fact.
            let ours = |def: &str| !def.starts_with("crate ") && fact.file.as_deref().is_none_or(|file| def.starts_with(&format!("{file}:")));
            let users: Vec<&Expansion> = new_units
                .iter()
                .flat_map(|unit| unit.list.iter())
                .filter(|e| e.outer.is_none() && ((e.name == name && ours(&e.def)) || e.uses.iter().any(|[used, def]| used == name && ours(def))))
                .collect();
            if users.is_empty() {
                continue;
            }
            let tops: BTreeSet<(&str, usize, usize)> = users.iter().map(|e| (e.file.as_str(), e.line, e.col)).collect();
            if tops.iter().all(|(file, line, col)| equal.contains(&(file.to_string(), *line, *col))) && !tops.is_empty() {
                let text = if tops.len() == 1 {
                    format!("the call that uses `{name}!` has an equal expansion")
                } else {
                    format!("each of the {} calls that use `{name}!` has an equal expansion", tops.len())
                };
                self.flow.expansion_lines.insert(fact.id.clone(), vec![text]);
            }
        }
    }

    /// Puts the flow report back into the outcome.
    pub(super) fn finish(self) {
        self.outcome.report.flow = Some(self.flow);
    }
}

/// The line of one fold key: the line itself for one call, else the count line of the calls.
fn fold_line(fold: &str, list: &[(String, String)], full_step: &str) -> String {
    if list.len() == 1 {
        return list[0].0.clone();
    }
    let mut parts = fold.splitn(3, '|');
    let (name, result, summary) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""), parts.next().unwrap_or(""));
    let places: Vec<String> = list
        .iter()
        .take(semilla_core::report::REACH_FOLD_NAMES)
        .map(|(_, at)| format!("`{at}`"))
        .collect();
    let more = if list.len() > semilla_core::report::REACH_FOLD_NAMES {
        format!(", and {} more", list.len() - semilla_core::report::REACH_FOLD_NAMES)
    } else {
        String::new()
    };
    format!(
        "{} calls of `{name}`: {result}: {summary}: {}{more} ({full_step})",
        list.len(),
        places.join(", ")
    )
}
