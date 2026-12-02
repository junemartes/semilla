//! [R130-5] The form that confirms a proposal of Semilla (design 130). For an edit inside a body
//! Semilla prints the pair of code of the edit (`s.rewritten_in`): the old code and the new code
//! of the lowest node that holds the edit on each side, with a hole for each free local. Before
//! it prints a form, Semilla checks it with the fit of the syntax (design 116), the same check
//! that a pasted form gets, together with the statements of the intent files and the other
//! forms of the step. A form that does not hold is never printed: the next form of the list is
//! checked, and the last one is `s.new_construct` with the words of the entry.

use std::collections::{BTreeMap, BTreeSet};

use ast::{HasGenericArgs, HasName};
use semilla_core::{Anchor, IntentFile};
use semilla_syntax::rs::{AstNode, NodeOrToken, SyntaxElement, SyntaxKind, SyntaxNode, TextRange, ast};
use semilla_syntax::tt::compare_text;

use super::fit::{self, Code, Named, Versions};
use crate::{StepInput, StepOutcome};

/// [R130-6] The rule of the holes: when the two closure bodies have more than this count of
/// characters together, each long sub-tree that is equal on the two sides becomes a hole.
const SHORT: usize = 80;
/// [R130-6] The least count of characters of an equal sub-tree that becomes a hole.
const LEAST: usize = 8;
/// The most characters of the place and the words of a new construct together: the statement
/// is one part of an output line, and it is never cut in the middle.
const WORDS: usize = 190;
/// The fewest characters that the words of a new construct keep, also with a long place.
const FEWEST: usize = 60;
/// [R132-9] The most characters of a printed statement: a statement is never cut, and a line of
/// its own (the lead `to confirm it:` with an indent of six spaces and two backquotes, the
/// longest lead of a statement line) stays inside the limit of a line of the text output
/// (design 38.5).
pub(crate) const STATEMENT: usize = crate::views::LINE_MAX - "      to confirm it: ``".len();
/// The path of the intent file of the check of the forms: no file of the tree has it.
const FILE: &str = ".semilla/intent/semilla-proposals.rs";
/// The most rounds of the check of the forms of a step.
const ROUNDS: usize = 6;

/// One part of the statement of a proposal: the edits of one item, its forms (the best one
/// first), the form in use, and the new construct of the part. The first `fit` forms are pairs
/// of code that the fit checks; each later form has a check of its own that holds (R132-1).
struct Part {
    fact: usize,
    edits: BTreeSet<usize>,
    forms: Vec<String>,
    fit: usize,
    at: usize,
    construct: String,
}

impl Part {
    fn text(&self) -> &str {
        self.forms.get(self.at).unwrap_or(&self.construct)
    }

    /// Takes the next form, or after the last round the first form with a check of its own (or
    /// the new construct).
    fn next(&mut self, last: bool) {
        self.at = if last { self.fit } else { self.at + 1 };
    }

    /// The full pair of code with no scope: the last form that the fit checks.
    fn full(&self) -> Option<&String> {
        self.forms[..self.fit].last()
    }

    /// [R132-9] True for a form that a statement can hold. A longer form is no form of its
    /// part: the next form of the part holds the edit.
    fn fits(form: &str) -> bool {
        form.chars().count() <= STATEMENT
    }

    /// The statement of the parts of one fact: each text once, in the order of the parts.
    fn joined(parts: &[&mut Part]) -> String {
        let mut seen = BTreeSet::new();
        parts
            .iter()
            .map(|part| part.text())
            .filter(|text| seen.insert(*text))
            .collect::<Vec<&str>>()
            .join(" ")
    }

    /// [R132-9] The parts of a fact whose statement is longer than [`STATEMENT`] take their new
    /// construct, the longest part first, until the statement fits. A part that leaves a form
    /// frees its nodes, so each form that stays keeps its sites (R130-5). The new construct of
    /// a fact is one text for each part, so the last statement is the construct alone.
    fn fit_statement(parts: &mut [&mut Part]) {
        while Self::joined(parts).chars().count() > STATEMENT {
            let Some(longest) = parts
                .iter_mut()
                .filter(|part| part.at < part.forms.len())
                .max_by_key(|part| part.text().chars().count())
            else {
                return;
            };
            longest.at = longest.forms.len();
        }
    }

    /// The function of the part in the intent file of the check.
    fn function(index: usize) -> String {
        format!("p{index}")
    }
}

/// The two closures of a pair of code, each with its parameters.
#[derive(Clone, PartialEq, Eq)]
struct Closures {
    params: [Vec<String>; 2],
    bodies: [String; 2],
}

impl Closures {
    fn length(&self) -> usize {
        self.bodies.iter().map(String::len).sum()
    }

    fn statement(&self, scope: Option<&str>) -> String {
        let [old, new] = [0, 1].map(|side| format!("|{}| {}", self.params[side].join(", "), self.bodies[side]));
        match scope {
            Some(scope) => format!("s.rewritten_in({scope}, {old}, {new}, \"\");"),
            None => format!("s.rewritten({old}, {new}, \"\");"),
        }
    }
}

/// The byte range of a node in its file: its start and its end.
type Span = (u32, u32);

/// The span of a range.
fn span(range: TextRange) -> Span {
    (range.start().into(), range.end().into())
}

/// True when the span `outer` holds the span `inner`.
fn holds(outer: Span, inner: Span) -> bool {
    outer.0 <= inner.0 && inner.1 <= outer.1
}

/// A change of the text of a node: a hole, or a path with the facade of its version.
#[derive(Clone)]
enum Swap {
    Hole(String),
    Text(String),
}

/// The node of one side of a pair of code, with its item and its version.
struct Side<'c> {
    code: &'c Code<'c>,
    item: String,
    node: SyntaxNode,
    version: usize,
    crates: &'c BTreeSet<String>,
}

/// [R130-5] The forms of the proposals of one step.
pub(crate) struct Proposals<'a> {
    intent: &'a [IntentFile],
    outcome: &'a StepOutcome,
    versions: Versions<'a>,
    indices: Vec<usize>,
    crates: [BTreeSet<String>; 2],
}

impl<'a> Proposals<'a> {
    pub(crate) fn new(input: &'a StepInput<'_, 'a>, outcome: &'a StepOutcome) -> Proposals<'a> {
        let trees = [input.before, input.after];
        Proposals {
            intent: &input.step.agent.intent,
            outcome,
            versions: Versions::new(trees),
            indices: (0..outcome.edits.len()).filter(|index| super::is_node(&outcome.edits[*index])).collect(),
            crates: trees.map(|tree| tree.crates.iter().map(|info| info.name.clone()).collect()),
        }
    }

    /// [R130-5] The statement that confirms each fact of `facts` (an index of the facts of the
    /// report): the checked forms of its parts, else the new construct of a part.
    pub(crate) fn statements(&self, facts: &[usize]) -> BTreeMap<usize, String> {
        let mut parts: Vec<Part> = facts.iter().flat_map(|fact| self.parts(*fact)).collect();
        // [R130-7] The same edit in the parts of two entries: one form with no scope first.
        let mut count: BTreeMap<String, usize> = BTreeMap::new();
        parts
            .iter()
            .filter_map(Part::full)
            .for_each(|form| *count.entry(form.clone()).or_default() += 1);
        let shared = parts.iter_mut().filter_map(|part| {
            let form = part.full().filter(|form| count.get(*form).is_some_and(|known| *known > 1)).cloned()?;
            Some((part, form))
        });
        for (part, form) in shared {
            part.forms.insert(0, form);
            part.fit += 1;
        }
        self.settle(&mut parts);
        let mut by_fact: BTreeMap<usize, Vec<&mut Part>> = BTreeMap::new();
        for part in &mut parts {
            by_fact.entry(part.fact).or_default().push(part);
        }
        by_fact
            .into_values()
            .map(|mut list| {
                Part::fit_statement(&mut list);
                (list[0].fact, Part::joined(&list))
            })
            .collect()
    }

    /// The parts of a fact: one for each item of its edits, or one form `s.rewritten` for the
    /// same edit in each item.
    fn parts(&self, fact: usize) -> Vec<Part> {
        let edits: Vec<usize> = self
            .indices
            .iter()
            .copied()
            .filter(|index| self.outcome.fact_of.get(*index).copied().flatten() == Some(fact))
            .collect();
        let construct = self.construct(fact);
        let mut groups: BTreeMap<String, BTreeSet<usize>> = BTreeMap::new();
        let items = edits.iter().map(|index| {
            let edit = &self.outcome.edits[*index];
            (
                edit.after.as_ref().or(edit.before.as_ref()).map_or_default(|anchor| anchor.item.clone()),
                *index,
            )
        });
        for (item, index) in items {
            groups.entry(item).or_default().insert(index);
        }
        let short = |form: &String| Part::fits(form);
        let part = |edits: BTreeSet<usize>, forms: Vec<String>, tree: Vec<String>| {
            let forms: Vec<String> = forms.into_iter().filter(short).collect();
            Part {
                fact,
                edits,
                fit: forms.len(),
                forms: forms.into_iter().chain(tree.into_iter().filter(short)).collect(),
                at: 0,
                construct: construct.clone(),
            }
        };
        // [R132-6] The doc test forms of the fact come after the forms of its nodes.
        let docs = self.doc_forms(fact);
        if groups.is_empty() {
            return vec![part(BTreeSet::new(), Vec::new(), docs)];
        }
        // [R130-7] The same edit in each item: one form with no scope.
        let full: Vec<Option<Closures>> = groups.values().map(|edits| self.closures(edits, false)).collect();
        if groups.len() > 1 && full.iter().all(|found| found.is_some() && *found == full[0]) {
            let one = full[0].as_ref().map(|closures| closures.statement(None)).into_iter().collect();
            return vec![part(edits.into_iter().collect(), one, Vec::new())];
        }
        groups
            .into_iter()
            .map(|(item, edits)| {
                let forms = self.forms(&item, &edits);
                let tree = self.tree_forms(&edits).into_iter().chain(docs.iter().cloned()).collect();
                part(edits, forms, tree)
            })
            .collect()
    }

    /// The forms of the edits of one item, the best first: the short form and the full form
    /// with the item as the scope, then the two with no scope.
    fn forms(&self, item: &str, edits: &BTreeSet<usize>) -> Vec<String> {
        let Some(full) = self.closures(edits, false) else {
            return Vec::new();
        };
        let short = self.closures(edits, true).filter(|short| *short != full);
        let scope = self.scope(item);
        let both: Vec<&Closures> = short.iter().chain(std::iter::once(&full)).collect();
        scope
            .iter()
            .map(|scope| Some(scope.as_str()))
            .chain(std::iter::once(None))
            .flat_map(|scope| both.iter().map(move |closures| closures.statement(scope)))
            .collect()
    }

    /// The scope of a form: the path of the item in the new version, when it is a Rust path.
    fn scope(&self, item: &str) -> Option<String> {
        let plain = !item.is_empty() && item.chars().all(|c| c.is_alphanumeric() || c == '_' || c == ':');
        (plain && self.versions.trees()[1].items.contains_key(item)).then(|| format!("after::{item}"))
    }

    /// [R130-4] The new construct of a fact: its place and the words of its entry, which name
    /// the kind of the edit and its old and new code.
    fn construct(&self, fact: usize) -> String {
        let fact = &self.outcome.report.facts[fact];
        // The place is the item of the entry when a tree has it, else its file. A `use` line is
        // no place of a statement: its file is.
        let trees = self.versions.trees();
        let file = || fact.file.clone().or_else(|| fact.positions.first().map(|position| position.file.clone()));
        let place = fact
            .at
            .as_ref()
            .map(|at| at.item.clone())
            .filter(|item| {
                trees
                    .iter()
                    .any(|tree| tree.items.get(item).is_some_and(|found| found.kind != semilla_syntax::ItemKind::Use))
            })
            .or_else(file)
            .unwrap_or_default();
        // A printed statement is one span between two backticks of its output line: its words
        // quote code with `'`.
        let words = fact.description.split(" (the public API").next().unwrap_or_default().replace('`', "'");
        // A long text of code is cut: the entry above the statement has it in full.
        let most = WORDS.saturating_sub(place.chars().count()).max(FEWEST);
        let words = semilla_core::text::flat_text(&match words.char_indices().nth(most) {
            Some((at, _)) => format!("{}…", &words[..at]),
            None => words,
        });
        // [R132-9] The statement of a construct fits a line of its own: the words give way to a
        // long place.
        let fixed = format!("s.new_construct({place:?}, \"…\", \"\");").chars().count();
        let room = STATEMENT.saturating_sub(fixed);
        let words = if format!("{words:?}").chars().count() > room + 2 {
            format!("{}…", words.chars().take(room / 2).collect::<String>())
        } else {
            words
        };
        format!("s.new_construct({place:?}, {words:?}, \"\");")
    }

    /// [R130-5] Checks the forms of the parts together with the statements of the intent files,
    /// in the order of the output. A part whose form has no site with one of its edits takes its
    /// next form; with no form left, its new construct. A form that a round keeps never loses a
    /// site in a later round: a later round has fewer forms, so each node that it frees only adds
    /// sites.
    fn settle(&self, parts: &mut [Part]) {
        for round in 1..=ROUNDS {
            let open: Vec<usize> = (0..parts.len()).filter(|index| parts[*index].at < parts[*index].fit).collect();
            if open.is_empty() {
                return;
            }
            let failed = self.failed(parts, &open);
            if failed.is_empty() {
                return;
            }
            for index in failed {
                parts[index].next(round == ROUNDS);
            }
        }
    }

    /// The parts of `open` whose form does not hold at one of its edits.
    fn failed(&self, parts: &[Part], open: &[usize]) -> Vec<usize> {
        // One text is one statement of the file: a part with the text of an earlier part reads
        // the sites of that statement.
        let first: BTreeMap<&str, usize> = open.iter().rev().map(|index| (parts[*index].text(), *index)).collect();
        let text: String = open
            .iter()
            .filter(|index| first.get(parts[**index].text()) == Some(*index))
            .map(|index| {
                // The agent writes the reason of a printed form: the check gives each form one.
                let form = parts[*index].text().replace(", \"\");", ", \"The reason.\");");
                format!("/// A proposal.\nfn {}(s: &mut Step) {{\n    {form}\n}}\n", Part::function(*index))
            })
            .collect::<Vec<String>>()
            .concat();
        let files: Vec<IntentFile> = self
            .intent
            .iter()
            .cloned()
            .chain([IntentFile {
                path: FILE.to_string(),
                text,
            }])
            .collect();
        let placed = fit::sites(
            &files,
            self.versions.trees(),
            &self.outcome.edits,
            &self.indices,
            self.outcome.macros.as_deref(),
        );
        open.iter()
            .copied()
            .filter(|index| {
                let prefix = format!("{}__", Part::function(first[parts[*index].text()]));
                !placed.iter().any(|found| {
                    found.name.0 == FILE
                        && found.name.1.starts_with(&prefix)
                        && found.miss.is_none()
                        && found.sites.iter().flatten().any(|node| parts[*index].edits.contains(node))
                })
            })
            .collect()
    }

    /// [R130-5] The closures of the edits of one item: the lowest node that holds the edits on
    /// each side. [R130-6] With `short`, each long sub-tree that is equal on the two sides is a
    /// hole.
    fn closures(&self, edits: &BTreeSet<usize>, short: bool) -> Option<Closures> {
        let [old, new] = self.nodes(edits)?;
        let sides = [old, new].map(|(side, item, node)| Side {
            code: self.versions.code(side),
            item,
            node,
            version: side,
            crates: &self.crates[side],
        });
        let mut swaps: [BTreeMap<Span, Swap>; 2] = [sides[0].swaps(), sides[1].swaps()];
        // A pair of equal code does not say what the edit is (the edit is outside the node, for
        // example a `;` after a tail expression): the entry has no form.
        let mut closures = Self::render(&sides, &swaps).filter(|found| found.bodies[0] != found.bodies[1])?;
        let trees = if short { Side::equal_trees(&sides) } else { Vec::new() };
        let _ = trees.into_iter().enumerate().try_for_each(|(at, ranges)| {
            if closures.length() <= SHORT {
                return std::ops::ControlFlow::Break(());
            }
            let name = format!("e{}", at + 1);
            for (side, range) in ranges {
                Self::hole_at(&mut swaps[side], range, &name);
            }
            if let Some(next) = Self::render(&sides, &swaps) {
                closures = next;
            }
            std::ops::ControlFlow::Continue(())
        });
        Some(closures)
    }

    /// [R130-6] Puts the hole `name` at the span `range`, in place of each swap inside it.
    fn hole_at(swaps: &mut BTreeMap<Span, Swap>, range: Span, name: &str) {
        swaps.retain(|known, _| !holds(range, *known));
        swaps.insert(range, Swap::Hole(name.to_string()));
    }

    /// The two closures of two sides with their swaps. `None`: a text with a line break (a
    /// string of two lines).
    fn render(sides: &[Side<'_>; 2], swaps: &[BTreeMap<Span, Swap>; 2]) -> Option<Closures> {
        let bodies = [0, 1].map(|side| sides[side].text(&swaps[side]));
        if bodies.iter().any(|body| body.contains('\n')) {
            return None;
        }
        let params = [0, 1].map(|side| {
            let mut seen = BTreeSet::new();
            let mut names = Side::holes(&swaps[side]);
            names.retain(|name| seen.insert(name.clone()));
            names
                .into_iter()
                .map(|name| format!("{name}: {}", sides[side].hole_type(&name).unwrap_or_else(|| "_".to_string())))
                .collect()
        });
        Some(Closures { params, bodies })
    }

    /// The node of each side that holds the edits: the lowest common node of the anchors of the
    /// side; for edits of one side only, the node that holds them, at the same place on the two
    /// sides.
    fn nodes(&self, edits: &BTreeSet<usize>) -> Option<[(usize, String, SyntaxNode); 2]> {
        let anchors = [0, 1].map(|side| {
            edits
                .iter()
                .filter_map(|index| {
                    let edit = &self.outcome.edits[*index];
                    if side == 0 { edit.before.as_ref() } else { edit.after.as_ref() }
                })
                .collect::<Vec<&Anchor>>()
        });
        let common = anchors.clone().map(|list| common(&list));
        match common {
            [Some(old), Some(new)] => Some([self.lift(0, &old)?, self.lift(1, &new)?]),
            [Some(one), None] | [None, Some(one)] => {
                let holder = Anchor {
                    item: one.item.clone(),
                    path: one.path[..one.path.len().checked_sub(1)?].to_vec(),
                };
                self.lift_both(&holder)
            }
            [None, None] => None,
        }
    }

    /// The lowest node of a side at the anchor or above it that a closure can state.
    fn lift(&self, side: usize, anchor: &Anchor) -> Option<(usize, String, SyntaxNode)> {
        (1..=anchor.path.len())
            .rev()
            .find_map(|length| self.node_at(side, &anchor.item, &anchor.path[..length]))
            .map(|node| (side, anchor.item.clone(), node))
    }

    /// The lowest node at the anchor or above it that a closure can state on the two sides.
    fn lift_both(&self, anchor: &Anchor) -> Option<[(usize, String, SyntaxNode); 2]> {
        (1..=anchor.path.len()).rev().find_map(|length| {
            let path = &anchor.path[..length];
            let old = self.node_at(0, &anchor.item, path)?;
            let new = self.node_at(1, &anchor.item, path)?;
            Some([(0, anchor.item.clone(), old), (1, anchor.item.clone(), new)])
        })
    }

    /// The parser node at a path of an item of a side: an expression, or a `let` statement (an
    /// expression statement gives its expression).
    fn node_at(&self, side: usize, item: &str, path: &[semilla_core::Segment]) -> Option<SyntaxNode> {
        let anchor = Anchor {
            item: item.to_string(),
            path: path.to_vec(),
        };
        let node = semilla_syntax::resolve_node(self.versions.trees()[side], &anchor)?;
        self.versions
            .code(side)
            .at(item, node)
            .nodes()
            .into_iter()
            .find_map(|found| match found.kind() {
                SyntaxKind::EXPR_STMT => ast::ExprStmt::cast(found)?.expr().map(|expr| expr.syntax().clone()),
                SyntaxKind::LET_STMT => Some(found),
                kind if ast::Expr::can_cast(kind) => Some(found),
                _ => None,
            })
    }
}

/// The longest common path of anchors of one item, or `None` (no anchor, or two items).
fn common(anchors: &[&Anchor]) -> Option<Anchor> {
    let first = anchors.first()?;
    if anchors.iter().any(|anchor| anchor.item != first.item) {
        return None;
    }
    let length = anchors.iter().fold(first.path.len(), |length, anchor| {
        first.path[..length]
            .iter()
            .zip(&anchor.path)
            .take_while(|(left, right)| left == right)
            .count()
    });
    Some(Anchor {
        item: first.item.clone(),
        path: first.path[..length].to_vec(),
    })
}

impl Side<'_> {
    /// The names that the node binds (a `let`, an arm pattern, a closure parameter): the locals of
    /// the closure.
    fn bound(&self) -> BTreeSet<String> {
        self.node
            .descendants()
            .filter_map(ast::IdentPat::cast)
            .filter_map(|pat| Some(pat.name()?.text().to_string()))
            .collect()
    }

    /// [R130-5] The swaps of the paths of the node: a free local is a hole with its name (`self`
    /// is the hole `this`); a path that names a definition of a crate of the workspace gets the
    /// facade of its version and the def path that the name record gives. Each other path keeps
    /// its text: the fit compares it by its text (R116-4).
    fn swaps(&self) -> BTreeMap<Span, Swap> {
        let bound = self.bound();
        self.node
            .descendants()
            .filter_map(ast::Path::cast)
            .filter(|path| {
                path.syntax()
                    .parent()
                    .is_some_and(|parent| parent.kind() != SyntaxKind::PATH && parent.kind() != SyntaxKind::MACRO_CALL)
            })
            .filter_map(|path| Some((span(path.syntax().text_range()), self.swap(&path, &bound)?)))
            .collect()
    }

    fn swap(&self, path: &ast::Path, bound: &BTreeSet<String>) -> Option<Swap> {
        let name = path.segment()?.name_ref()?;
        let single = path.qualifier().is_none() && path.segment()?.generic_arg_list().is_none();
        let in_expression = path.syntax().parent().is_some_and(|parent| parent.kind() == SyntaxKind::PATH_EXPR);
        if single && in_expression && name.text() == "self" {
            return Some(Swap::Hole("this".to_string()));
        }
        if single && bound.contains(&name.text().to_string()) {
            return None;
        }
        match self.code.resolved(&self.item, name.syntax().text_range()) {
            Named::Local if single && in_expression => Some(Swap::Hole(name.text().to_string())),
            Named::Def(definition) => {
                let first = definition.path.split("::").next().unwrap_or_default();
                let plain = !definition.path.contains(['{', '<', ' ', '#'])
                    && !path.syntax().descendants().any(|node| node.kind() == SyntaxKind::GENERIC_ARG_LIST);
                (plain && self.crates.contains(first)).then(|| Swap::Text(format!("{}{}", super::facade(self.version), definition.path)))
            }
            _ => None,
        }
    }

    /// [R130-6] The long sub-trees that are equal on the two sides, the longest first: each one
    /// with the ranges of its nodes on each side. A sub-tree that binds a name is no hole.
    fn equal_trees(sides: &[Side<'_>; 2]) -> Vec<Vec<(usize, Span)>> {
        let trees = |side: &Side<'_>| -> Vec<(String, Span)> {
            side.node
                .descendants()
                .filter(|node| *node != side.node && ast::Expr::can_cast(node.kind()))
                .filter(|node| !matches!(node.kind(), SyntaxKind::PATH_EXPR | SyntaxKind::LITERAL))
                .filter(|node| !node.descendants().any(|inner| inner.kind() == SyntaxKind::IDENT_PAT))
                .map(|node| (compare_text(&node), span(node.text_range())))
                .filter(|(text, _)| text.len() >= LEAST)
                .collect()
        };
        let [old, new] = [trees(&sides[0]), trees(&sides[1])];
        let mut texts: Vec<&String> = old
            .iter()
            .map(|(text, _)| text)
            .filter(|text| new.iter().any(|(other, _)| other == *text))
            .collect();
        texts.sort_by_key(|text| std::cmp::Reverse(text.len()));
        texts.dedup();
        let mut taken: [Vec<Span>; 2] = Default::default();
        texts
            .into_iter()
            .filter_map(|text| {
                let ranges: Vec<(usize, Span)> = [(0, &old), (1, &new)]
                    .into_iter()
                    .flat_map(|(side, list)| list.iter().filter(|(own, _)| own == text).map(move |(_, range)| (side, *range)))
                    .filter(|(side, range)| !taken[*side].iter().any(|known| holds(*known, *range) || holds(*range, *known)))
                    .collect();
                let both = ranges.iter().any(|(side, _)| *side == 0) && ranges.iter().any(|(side, _)| *side == 1);
                both.then(|| {
                    taken[0].extend(ranges.iter().filter(|(side, _)| *side == 0).map(|(_, range)| *range));
                    taken[1].extend(ranges.iter().filter(|(side, _)| *side == 1).map(|(_, range)| *range));
                    ranges
                })
            })
            .collect()
    }

    /// The text of the node with its swaps: the tokens with no comment, each run of white space
    /// one space. A `let` statement is the block of the statement.
    fn text(&self, swaps: &BTreeMap<Span, Swap>) -> String {
        let mut out = String::new();
        Self::push(&SyntaxElement::Node(self.node.clone()), swaps, &mut out);
        let text = out.trim().to_string();
        if self.node.kind() == SyntaxKind::LET_STMT {
            let end = if text.ends_with(';') { "" } else { ";" };
            format!("{{ {text}{end} }}")
        } else {
            text
        }
    }

    fn push(element: &SyntaxElement, swaps: &BTreeMap<Span, Swap>, out: &mut String) {
        if let Some(swap) = swaps.get(&span(element.text_range())) {
            out.push_str(match swap {
                Swap::Hole(name) | Swap::Text(name) => name,
            });
            return;
        }
        match element {
            NodeOrToken::Node(node) => node.children_with_tokens().for_each(|child| Self::push(&child, swaps, out)),
            NodeOrToken::Token(token) if token.kind() == SyntaxKind::WHITESPACE || token.kind() == SyntaxKind::COMMENT => {
                if !out.ends_with(' ') {
                    out.push(' ');
                }
            }
            NodeOrToken::Token(token) => out.push_str(token.text()),
        }
    }

    /// The holes of the text, in their order.
    fn holes(swaps: &BTreeMap<Span, Swap>) -> Vec<String> {
        swaps
            .values()
            .filter_map(|swap| match swap {
                Swap::Hole(name) => Some(name.clone()),
                Swap::Text(_) => None,
            })
            .collect()
    }
}

#[path = "forms_types.rs"]
mod types;

#[path = "forms_tree.rs"]
mod tree;

#[cfg(test)]
#[path = "forms_tests.rs"]
mod tests;
