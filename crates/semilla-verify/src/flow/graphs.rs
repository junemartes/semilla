//! The graph compare of the bodies of a step (`apply_graphs`): the outcome of each graph pair,
//! the result of each body over its configurations, the lines of the step section, the graph
//! changes for the map of design 98, and the equivalence checks.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use semilla_core::report::{ChangePlace, FlowBody, FlowReport};

use crate::MirPlace;

use super::elements::elements;
use super::works::works;
use super::{
    BodyChanges, BodyResult, CANNOT_COMPARE, FirstGraphs, FlowGraph, FlowResult, FlowSide, GraphPair, Lines, NOT_COMPARED, Outcome, STATIC_READ,
    Work, chart, coroutine_rank, count, graph_diff, summary, unit_moves, whole, whole_chart,
};

/// The graph compare of the bodies of the step: the flow report and the graph changes. It gives
/// the equivalence checks of the bodies (design 61).
pub(super) fn apply_graphs(input: &crate::StepInput, outcome: &mut crate::StepOutcome) -> Vec<crate::equiv::BodyCheck> {
    let (before, after) = (input.before, input.after);
    let index = crate::checks::BodyIndex::new(&outcome.bodies, after, before);
    let reverse: BTreeMap<&String, &String> = outcome.renames.items.iter().map(|(old, new)| (new, old)).collect();
    // [R142-1] The changed nodes of a step with a tree intent file are the pairs of the file.
    let mut map = crate::mirmap::PairMap::of_pairs(before, after, outcome.report.tree_pairs.as_ref().map_or(&[], |pairs| &pairs[..]));
    let mut lines = Lines::new(before, after);
    let mut results: Vec<BodyResult> = Vec::new();
    let works = works(outcome, &index, &mut lines, [before, after], &reverse);
    for body in &works {
        let item = body.item.clone();
        let old_item = item
            .as_ref()
            .map(|item| reverse.get(item).map_or_else(|| item.clone(), |old| (*old).clone()));
        let edit = match (&item, &old_item) {
            (Some(item), Some(old)) => map.pair_in_body(item, old),
            _ => false,
        };
        let mut pass = BodyPass {
            body,
            map: &mut map,
            lines: &mut lines,
            outcomes: Vec::new(),
            firsts: BTreeMap::new(),
        };
        for pair in &body.graphs {
            if let Some(found) = pass.pair_outcome(pair) {
                pass.add_outcome(found, &pair.config);
            }
        }
        if let Some(result) = pass.into_result(item, old_item, edit) {
            results.push(result);
        }
    }
    unit_moves(&mut results);
    let mut report = FlowReport::default();
    let step = StepLines::new(&results, semilla_core::budget::step_text_command(outcome.report.step));
    for result in &results {
        report.bodies.push(step.flow_body(result, &mut lines));
    }
    // [R98.2-1] The graph changes of each body go to the entries of the map of design 98 after
    // the map is complete (`flowmap::apply`): the step keeps them here.
    outcome.flow_changes = flow_changes(&results);
    outcome.report.flow = Some(report);
    body_checks(&results)
}

/// The compare of the graph pairs of one body: the distinct outcomes over its configurations,
/// and the graphs of each configuration for the first result (R71.2-1).
struct BodyPass<'p, 'a> {
    body: &'p Work,
    /// [R125-6] The edits of pass A, for the reason of a point pair.
    map: &'p mut crate::mirmap::PairMap<'a>,
    lines: &'p mut Lines<'a>,
    outcomes: Vec<Outcome>,
    firsts: BTreeMap<String, FirstGraphs>,
}

impl BodyPass<'_, '_> {
    /// The outcome of one graph pair. Two sides with no body give no outcome.
    fn pair_outcome(&mut self, pair: &GraphPair) -> Option<Outcome> {
        if pair.same {
            return Some(plain("same graph", String::new(), FlowResult::Same));
        }
        let found = match (&pair.old, &pair.new) {
            (FlowSide::Graph(old), FlowSide::Graph(new)) if old.coroutine || new.coroutine => plain(
                "graph not shown: coroutine",
                "the MIR of the driver is the state machine of the coroutine, not the source".into(),
                coroutine_rank(&self.body.status),
            ),
            (FlowSide::Graph(old), FlowSide::Graph(new)) => self.graph_outcome(pair, old, new),
            (FlowSide::NoBody, FlowSide::Graph(graph)) | (FlowSide::Graph(graph), FlowSide::NoBody) => self.one_side_outcome(pair, graph),
            (FlowSide::NoBody, FlowSide::NoBody) => return None,
            (FlowSide::NotCompared, _) | (_, FlowSide::NotCompared) => plain("not compared", NOT_COMPARED.into(), FlowResult::Changes),
            // Two records with no graph (the main function of a test harness, a constant of the
            // build configuration) and an equal MIR text: the body needs no line, as a body with
            // the same graph. With a different text, the body has a line.
            (FlowSide::NoGraph, FlowSide::NoGraph) if matches!(self.body.status, crate::BodyStatus::Equal { .. }) => {
                plain("no graph data", "a record of the driver has no graph".into(), FlowResult::Same)
            }
            _ => plain("no graph data", "a record of the driver has no graph".into(), FlowResult::Changes),
        };
        Some(found)
    }

    /// The outcome of two graphs that are not coroutine graphs.
    fn graph_outcome(&mut self, pair: &GraphPair, old: &FlowGraph, new: &FlowGraph) -> Outcome {
        // [R98.1-1] The pairs of the points come from the MIR alignment.
        let reasons = &mut super::reasons::Reasons { map: &mut *self.map };
        let (found, graph_links, cause) = graph_diff(old, new, &self.body.tables, &self.body.status, Some(reasons));
        let rank = found.result();
        let word = match rank {
            FlowResult::Same => "same graph",
            FlowResult::SameStructure => "same structure",
            FlowResult::Changes => "graph changes",
        };
        let chart = (rank == FlowResult::Changes).then(|| chart(old, new, &found, self.lines)).flatten();
        let elements = elements(old, new, &found, self.lines, &graph_links);
        self.firsts
            .entry(pair.config.clone())
            .or_insert_with(|| FirstGraphs::Diff(old.clone(), new.clone(), Box::new(found.clone())));
        let mut summary = summary(old, new, &found);
        if let Some(cause) = cause.filter(|_| rank != FlowResult::Same) {
            let _ = write!(summary, "; {cause}");
        }
        Outcome {
            points: [old.points.len(), new.points.len()],
            word: word.into(),
            summary,
            elements,
            configs: Vec::new(),
            rank,
            chart,
        }
    }

    /// The outcome of a graph that only one side has.
    fn one_side_outcome(&mut self, pair: &GraphPair, graph: &FlowGraph) -> Outcome {
        let side = usize::from(matches!(pair.old, FlowSide::NoBody));
        let word = if side == 1 { "graph added" } else { "graph removed" };
        if graph.coroutine {
            return plain(&format!("{word}; graph not shown: coroutine"), String::new(), FlowResult::Changes);
        }
        self.firsts
            .entry(pair.config.clone())
            .or_insert_with(|| FirstGraphs::Whole(graph.clone(), side));
        Outcome {
            points: [0, 0],
            word: word.into(),
            summary: format!("{}, {}", count(graph.points.len(), "point"), count(graph.arrows.len(), "arrow")),
            elements: whole(graph, side, self.lines),
            configs: Vec::new(),
            rank: FlowResult::Changes,
            chart: whole_chart(graph, side, self.lines),
        }
    }

    /// Adds an outcome of one configuration: an equal outcome of an other configuration gets the
    /// configuration in its list.
    fn add_outcome(&mut self, found: Outcome, config: &String) {
        // The full texts too: two short texts can be equal.
        let texts: Vec<(&String, &Vec<String>)> = found.elements.iter().map(|element| (&element.text, &element.details)).collect();
        match self.outcomes.iter_mut().find(|known| {
            known.word == found.word
                && known.summary == found.summary
                && known.elements.iter().map(|element| (&element.text, &element.details)).collect::<Vec<_>>() == texts
        }) {
            // A configuration with two targets (a library and its test build) names the
            // configuration one time.
            Some(known) if known.configs.contains(config) => {}
            Some(known) => known.configs.push(config.clone()),
            None => self.outcomes.push(Outcome {
                configs: vec![config.clone()],
                ..found
            }),
        }
    }

    /// The result of the body, or none for a body that needs no line.
    fn into_result(self, item: Option<String>, old_item: Option<String>, edit: bool) -> Option<BodyResult> {
        let BodyPass {
            body, mut outcomes, firsts, ..
        } = self;
        if outcomes.is_empty() {
            return None;
        }
        // The constants that the body reads with a changed value (design 64, part D).
        let consts = distinct(&body.graphs, |pair| &pair.consts);
        // R73.2-1: the statics with interior mutability that the body reads with a changed
        // initial value.
        let statics = distinct(&body.graphs, |pair| &pair.statics);
        // [R128-9] The layouts that the body reads with a changed digest: its result can change
        // with an equal MIR text, as for a changed constant.
        let layouts = distinct(&body.graphs, |pair| &pair.layouts);
        // [R128-10] A changed drop glue that the graph does not show (a `Vec<T>` of a changed
        // type of the workspace) changes the code that the body runs with an equal text.
        let glue = distinct(&body.graphs, |pair| &pair.glue);
        // A body with no edit and the same graph needs no line (design 60, B6), except a body
        // that reads a changed constant: its result can change (R64.5-1), or a static whose
        // initial value changes (R73.2-1).
        // [R98.1-1] The line of a body does not depend on the pairs of the graph compare (design
        // 98): a body whose MIR is not equal keeps its line and its check (the equal-MIR check of
        // design 84 and the coverage of the changed bodies read the line).
        let mir_changes = !matches!(&body.status, crate::BodyStatus::Equal { .. });
        let only_statics = !edit
            && consts.is_empty()
            && layouts.is_empty()
            && glue.is_empty()
            && outcomes.iter().all(|known| known.rank == FlowResult::Same)
            && !mir_changes;
        if only_statics && statics.is_empty() {
            return None;
        }
        outcomes.sort_by(|a, b| b.rank.cmp(&a.rank).then(b.configs.len().cmp(&a.configs.len())));
        // The pairs for the equivalence check (design 61): two records with a graph that is not
        // a coroutine graph.
        let mut pairs = Vec::new();
        // A body whose only change is the initial value of a static that the check reads from
        // the world gets no check: the line names the static (R73.2-1).
        for pair in body.graphs.iter().filter(|_| !only_statics) {
            if let (FlowSide::Graph(old), FlowSide::Graph(new)) = (&pair.old, &pair.new)
                && !old.coroutine
                && !new.coroutine
                && let (Some(a), Some(b)) = (&old.key, &new.key)
            {
                pairs.push((pair.config.clone(), a.clone(), b.clone()));
            }
        }
        let first = outcomes[0].configs.first().and_then(|config| firsts.get(config)).cloned();
        let level = match &body.status {
            crate::BodyStatus::Equal { level, .. } => Some(level.clone()),
            _ => None,
        };
        // A body with no edit that has its line only for its changed MIR (no changed constant, no
        // changed static, the same graph).
        let kept = !edit
            && mir_changes
            && consts.is_empty()
            && statics.is_empty()
            && layouts.is_empty()
            && glue.is_empty()
            && outcomes.iter().all(|known| known.rank == FlowResult::Same);
        Some(BodyResult {
            level,
            aligned: !body.tables.is_empty(),
            kept,
            item,
            old_item,
            pairs,
            name: body.name.clone(),
            shown: body.shown.clone(),
            place: body.place.clone(),
            edit,
            outcomes,
            consts,
            statics,
            layouts,
            glue,
            first,
        })
    }
}

/// An outcome with no points, no elements, and no chart.
fn plain(word: &str, summary: String, rank: FlowResult) -> Outcome {
    Outcome {
        points: [0, 0],
        word: word.into(),
        summary,
        elements: Vec::new(),
        configs: Vec::new(),
        rank,
        chart: None,
    }
}

/// The distinct values of one list of each graph pair, in the order of the pairs.
fn distinct(graphs: &[GraphPair], list: impl Fn(&GraphPair) -> &Vec<(String, String, String)>) -> Vec<(String, String, String)> {
    let mut out: Vec<(String, String, String)> = Vec::new();
    for pair in graphs {
        for found in list(pair) {
            if !out.contains(found) {
                out.push(found.clone());
            }
        }
    }
    out
}

/// The facts of the step that the line of each body reads.
struct StepLines<'r> {
    /// R76.1-1: a count of lines or of results names the command of the step: the control flow
    /// section of its full text has each line.
    full_step: String,
    all_configs: BTreeSet<&'r String>,
    /// The bodies that do not keep their graph. A closure or a coroutine body `f::{closure#0}`
    /// is a part of the item of `f`, so an edit in it is an edit of `f` too.
    changed: Vec<&'r String>,
}

impl<'r> StepLines<'r> {
    fn new(results: &'r [BodyResult], full_step: String) -> StepLines<'r> {
        let all_configs: BTreeSet<&String> = results
            .iter()
            .flat_map(|result| result.outcomes.iter().flat_map(|known| known.configs.iter()))
            .collect();
        let changed: Vec<&String> = results
            .iter()
            .filter(|result| result.outcomes[0].rank != FlowResult::Same || result.outcomes[0].word != "same graph")
            .map(|result| &result.name)
            .collect();
        StepLines {
            full_step,
            all_configs,
            changed,
        }
    }

    /// The step section entry of one body.
    fn flow_body(&self, result: &BodyResult, lines: &mut Lines) -> FlowBody {
        let first = &result.outcomes[0];
        let line = self.line(result);
        let (details, at) = self.rows(&result.outcomes).into_iter().unzip();
        let list = places(first, lines);
        FlowBody {
            name: result.shown.clone(),
            place: result.place.clone(),
            line,
            details,
            at,
            chart: first.chart.clone(),
            list,
        }
    }

    /// The line of one body: its first result, the count of the other results, and the changed
    /// constants and statics that it reads.
    fn line(&self, result: &BodyResult) -> String {
        let first = &result.outcomes[0];
        // "The edit keeps the control flow" only if each body of the item keeps its graph.
        let inner_change = self.changed.iter().any(|name| name.starts_with(&format!("{}::{{", result.name)));
        let mut line = if first.summary.is_empty() {
            if first.rank == FlowResult::Same && first.word == "same graph" && result.edit && !inner_change {
                format!("{} (the edit keeps the control flow)", first.word)
            } else {
                first.word.clone()
            }
        } else {
            format!("{}: {}", first.word, first.summary)
        };
        if result.outcomes.len() > 1 {
            let _ = write!(
                line,
                " (in {}; {} more result(s) in other configurations: {})",
                first.configs.join(", "),
                result.outcomes.len() - 1,
                self.full_step
            );
        }
        // [R128-9] [R128-10] A body with no edit whose line comes from a changed layout or a
        // changed drop glue that the graph does not show says so too.
        let hidden = !result.layouts.is_empty() || !result.glue.is_empty();
        if !result.edit && (first.rank != FlowResult::Same || result.kept || hidden) {
            line.push_str("; no edit in the body");
        }
        if !result.edit && !result.consts.is_empty() {
            const_words(result, &mut line);
        }
        if !result.edit && !result.layouts.is_empty() {
            let list: Vec<String> = result
                .layouts
                .iter()
                .map(|(ty, old, new)| format!("`{ty}` ({})", layout_pair(old, new)))
                .collect();
            let _ = write!(line, "; reads a changed layout: {}", list.join(", "));
        }
        if !result.statics.is_empty() {
            let shown = semilla_core::text::without_unique;
            let list: Vec<String> = result
                .statics
                .iter()
                .map(|(path, old, new)| format!("`{path}` ({})", semilla_core::budget::value_pair(&shown(old), &shown(new))))
                .collect();
            let _ = write!(line, "; {STATIC_READ}: {} (the check reads the static from the world)", list.join(", "));
        }
        line
    }

    /// The detail lines of each result of one body, each with its places ([R154-1]): a result
    /// line has none; each line of an element has the places of the element.
    fn rows(&self, outcomes: &[Outcome]) -> Vec<(String, Vec<ChangePlace>)> {
        let place = |(side, (file, start, end)): &(usize, MirPlace)| ChangePlace {
            old: *side == 0,
            file: file.clone(),
            bytes: (*start, *end),
        };
        outcomes
            .iter()
            .flat_map(|known| {
                let in_configs = if self.all_configs.len() > 1 {
                    format!(" (in {})", known.configs.join(", "))
                } else {
                    String::new()
                };
                let summary = if known.summary.is_empty() {
                    String::new()
                } else {
                    format!(": {}", known.summary)
                };
                let head = (format!("{}{summary}{in_configs}", known.word), Vec::new());
                let elements = known.elements.iter().flat_map(move |element| {
                    let places: Vec<ChangePlace> = element.places.iter().map(place).collect();
                    element.details.iter().map(move |line| (format!("  {line}"), places.clone()))
                });
                std::iter::once(head).chain(elements)
            })
            .collect()
    }
}

/// [R128-9] The text of a changed layout: the size and the alignment before and after; the
/// digest of the other parts (the offsets of the fields, the variants, the discriminant values)
/// shows only as words.
fn layout_pair(old: &str, new: &str) -> String {
    let short = |digest: &str| digest.split(" parts ").next().unwrap_or(digest).to_string();
    if short(old) == short(new) {
        format!("{}; other offsets, variants, or discriminant values", short(new))
    } else {
        format!("{} → {}", short(old), short(new))
    }
}

/// Adds the changed constants that a body with no edit reads to its line.
fn const_words(result: &BodyResult, line: &mut String) {
    // [R66.11-4] Only two known values that differ are a changed constant. A value with a part
    // that the driver cannot compute (R66.10-1) is not known to change: the line names the
    // constant and the cause, with no unique word.
    let shown = semilla_core::text::without_unique;
    let (mut changed, mut unknown) = (Vec::new(), Vec::new());
    for (path, old, new) in &result.consts {
        let mut causes = semilla_core::text::unknown_causes(old);
        for cause in semilla_core::text::unknown_causes(new) {
            if !causes.contains(&cause) {
                causes.push(cause);
            }
        }
        // One text for each constant: the values of each configuration have their own unique
        // words, and one cause.
        let (list, text) = if causes.is_empty() {
            (
                &mut changed,
                format!("`{path}` ({})", semilla_core::budget::value_pair(&shown(old), &shown(new))),
            )
        } else {
            (&mut unknown, format!("`{path}` ({})", causes.join(", ")))
        };
        if !list.contains(&text) {
            list.push(text);
        }
    }
    if !changed.is_empty() {
        let _ = write!(line, "; reads a changed constant: {}", changed.join(", "));
    }
    if !unknown.is_empty() {
        let _ = write!(line, "; {CANNOT_COMPARE}: {}", unknown.join(", "));
    }
}

/// The place and the text of each element of the first result of a body.
fn places(first: &Outcome, lines: &mut Lines) -> Vec<(String, String)> {
    first
        .elements
        .iter()
        .map(|element| {
            let place = element
                .places
                .first()
                .and_then(|(side, place)| {
                    lines
                        .span(*side, place)
                        .map(|(file, start, _)| format!("{file}:{}{start}", if *side == 0 { "-" } else { "" }))
                })
                .unwrap_or_else(|| "no place".to_string());
            (place, element.text.clone())
        })
        .collect()
}

/// The graph changes of each body for the map of design 98.
fn flow_changes(results: &[BodyResult]) -> Vec<BodyChanges> {
    results
        .iter()
        .map(|result| BodyChanges {
            name: result.name.clone(),
            shown: result.shown.clone(),
            place: result.place.clone(),
            item: result.item.clone(),
            old_item: result.old_item.clone(),
            edit: result.edit,
            level: result.level.clone(),
            aligned: result.aligned,
            word: result.outcomes[0].word.clone(),
            elements: result.outcomes[0].elements.clone(),
            points: result.outcomes[0].points,
        })
        .collect()
}

/// The equivalence checks of the bodies with a graph pair on each side (design 61).
fn body_checks(results: &[BodyResult]) -> Vec<crate::equiv::BodyCheck> {
    results
        .iter()
        .enumerate()
        .filter(|(_, result)| !result.pairs.is_empty())
        .map(|(index, result)| crate::equiv::BodyCheck {
            index,
            item: result.item.clone(),
            name: result.name.clone(),
            pairs: result.pairs.clone(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn outcome(word: &str, configs: &[&str], elements: Vec<super::super::Element>) -> Outcome {
        Outcome {
            word: word.into(),
            points: [0, 0],
            summary: String::new(),
            elements,
            configs: configs.iter().map(|config| (*config).to_string()).collect(),
            rank: FlowResult::Changes,
            chart: None,
        }
    }

    fn element(details: &[&str], places: Vec<(usize, MirPlace)>) -> super::super::Element {
        super::super::Element {
            places,
            text: String::new(),
            arrows: Vec::new(),
            details: details.iter().map(|line| (*line).to_string()).collect(),
            all: false,
            point: None,
            anchor: super::super::Anchor::default(),
            parts: Vec::new(),
        }
    }

    #[test]
    fn each_detail_line_has_the_places_of_its_element() {
        let (a, b) = (String::from("a"), String::from("b"));
        let configs: BTreeSet<&String> = [&a, &b].into_iter().collect();
        let lines = StepLines {
            full_step: String::new(),
            all_configs: configs,
            changed: Vec::new(),
        };
        let old = (0, ("src/lib.rs".to_string(), 3, 9));
        let new = (1, ("src/lib.rs".to_string(), 4, 12));
        let outcomes = [
            outcome(
                "graph changes",
                &["a"],
                vec![element(&["~ call", "+ arrow"], vec![old.clone(), new.clone()])],
            ),
            outcome("same structure", &["b"], vec![element(&["+ call"], vec![new])]),
        ];
        let rows = lines.rows(&outcomes);
        let texts: Vec<&str> = rows.iter().map(|(line, _)| line.as_str()).collect();
        assert_eq!(
            texts,
            ["graph changes (in a)", "  ~ call", "  + arrow", "same structure (in b)", "  + call"]
        );
        let counts: Vec<usize> = rows.iter().map(|(_, places)| places.len()).collect();
        assert_eq!(counts, [0, 2, 2, 0, 1]);
        assert_eq!(
            rows[1].1[0],
            ChangePlace {
                old: true,
                file: "src/lib.rs".into(),
                bytes: (3, 9)
            }
        );
        assert!(!rows[4].1[0].old);
    }
}
