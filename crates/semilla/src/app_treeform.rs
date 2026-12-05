//! [R138-2] [R138-5] [R139-1] The form of each stored step with a tree intent file in the result
//! of a check (design 138, 139). A reader checks such a step from what is stored: the two trees and
//! the text of the file. The check of the library runs again on them. Its result line, the frame of
//! its review view, and the judgment of each statement (the compiled level, given to the
//! statements by the pairs of the check at the places that the records of the driver give each
//! body) replace the typed result of the step: the step has no fact, no typed statement, no
//! proposal, and no map of Semilla.

use std::collections::BTreeMap;
use std::sync::Arc;

use anyhow::Result;
use semilla_core::treeform::{TreeForm, TreePairLine, TreeStatement, ViewBlock};
use semilla_core::treeimages::{NodeAt, NodeImages};
use semilla_core::treejudge::{Judge, Lines, PairPlaces};
use semilla_core::treeorigins::{TokenOrigin, TokenOrigins};
use semilla_core::{ChangeSet, IntentFile, Step, StepReport};

use super::App;
use crate::oracle::NormalOracle;

/// The key of a checked tree intent file: the old tree, the new tree, and the text of the file.
type FormKey = (String, String, String);

/// A checked tree intent file: its form, the pairs that are not kept (the map of the judgment),
/// each pair (the pairs of the bodies, R140-1), the image map of the library (R148-1), and the
/// origin of each token of the new tree (R147-1).
type Checked = (TreeForm, Vec<PairPlaces>, Arc<Vec<PairPlaces>>, Arc<NodeImages>, Arc<TokenOrigins>);

/// The checked tree intent files of this process, by their key.
#[derive(Default)]
pub(crate) struct TreeForms(BTreeMap<FormKey, Checked>);

impl App {
    /// Replaces the result of each step with a tree intent file by its form. A step whose stored
    /// file no longer gives `EQUAL` on its stored trees is an error of the store.
    pub(crate) fn put_tree_forms<'r>(&mut self, set: &ChangeSet, mut reports: impl Iterator<Item = &'r mut StepReport>) -> Result<()> {
        reports.try_for_each(|report| match set.steps.iter().find(|step| step.index == report.step) {
            Some(step) => self.put_tree_form(step, report).map(|_| ()),
            None => Ok(()),
        })
    }

    /// Replaces the result of one step by its form when the step has a tree intent file. True
    /// when it has one.
    pub(crate) fn put_tree_form(&mut self, step: &Step, report: &mut StepReport) -> Result<bool> {
        let Some(file) = &step.agent.tree_intent else {
            return Ok(false);
        };
        let (mut form, pairs, ..) = self.tree_form(step, file)?;
        form.changed_lines = report.changed_lines;
        form.judgment = Judge {
            report,
            pairs: &pairs,
            statements: &form.statements,
        }
        .judgment();
        *report = TreeStep { report }.reduced(form);
        Ok(true)
    }

    /// [R140-1] Gives the oracle the pairs of each step with a tree intent file: they pair the
    /// bodies of the compare of the step. [R147-1] The origins of the tokens pair the macro calls.
    pub(crate) fn put_tree_pairs(&mut self, set: &ChangeSet, oracle: &NormalOracle) -> Result<()> {
        set.steps.iter().try_for_each(|step| {
            let Some(file) = &step.agent.tree_intent else {
                return Ok(());
            };
            let (_, _, all, images, origins) = self.tree_form(step, file)?;
            oracle.put_tree_pairs(
                (step.tree_before.clone(), step.tree_after.clone(), file.text.clone()),
                all,
                images,
                origins,
            );
            Ok(())
        })
    }

    /// The form and the pairs of one step, from the memo of this process or from a new check.
    pub(crate) fn tree_form(&mut self, step: &Step, file: &IntentFile) -> Result<Checked> {
        let key = (step.tree_before.clone(), step.tree_after.clone(), file.text.clone());
        if let Some(checked) = self.tree_forms.0.get(&key) {
            return Ok(checked.clone());
        }
        let (old, new) = (self.tree_files(&step.tree_before)?, self.tree_files(&step.tree_after)?);
        let verdict = semilla_transform::Mapping {
            old: &old,
            new: &new,
            text: &file.text,
        }
        .check();
        let (true, Some(frame), Some(pairs)) = (verdict.accepted(), verdict.frame(), verdict.pairs()) else {
            return Err(TreeStep::not_valid(step, file, &verdict));
        };
        let form = TreeForm {
            path: file.path.clone(),
            result: verdict.result_line().to_string(),
            statements: TreeStep::numbers(&frame),
            view: ViewBlock::cut(&verdict.review().unwrap_or_default(), &frame),
            frame,
            items: TreeStep::items(&pairs),
            ..TreeForm::default()
        };
        let all = TreeStep::with_copies(pairs.iter().map(TreeStep::all_places).collect());
        let changed = self.repo.changed_files(&step.tree_before, &step.tree_after)?;
        let checked = (
            form,
            TreeStep::with_copies(pairs.iter().filter_map(TreeStep::places).collect()),
            Arc::new(all),
            Arc::new(TreeStep::images(verdict.node_map())),
            Arc::new(TreeStep::origins(&verdict, &new, &changed)),
        );
        self.tree_forms.0.insert(key, checked.clone());
        Ok(checked)
    }

    /// [R152-3] Puts the review view with the folds of `fold` in the form of each step with a
    /// tree intent file.
    pub(crate) fn put_tree_views(&self, set: &ChangeSet, report: &mut semilla_core::Report, fold: semilla_transform::ViewFold) -> Result<()> {
        report.steps.iter_mut().try_for_each(|report| {
            let found = set.steps.iter().find(|step| step.index == report.step);
            let (Some(form), Some(step)) = (report.tree.as_mut(), found) else {
                return Ok(());
            };
            let Some(file) = &step.agent.tree_intent else {
                return Ok(());
            };
            form.view = self.tree_view(step, file, fold)?;
            Ok(())
        })
    }

    /// [R152-3] The review view of one stored step with the folds of `fold`, cut at each
    /// statement. The check of the library runs again on the stored trees.
    pub(crate) fn tree_view(&self, step: &Step, file: &IntentFile, fold: semilla_transform::ViewFold) -> Result<Vec<ViewBlock>> {
        let (old, new) = (self.tree_files(&step.tree_before)?, self.tree_files(&step.tree_after)?);
        let verdict = semilla_transform::Mapping {
            old: &old,
            new: &new,
            text: &file.text,
        }
        .check();
        let (Some(review), Some(frame)) = (verdict.review_with(fold), verdict.frame()) else {
            return Err(TreeStep::not_valid(step, file, &verdict));
        };
        Ok(ViewBlock::cut(&review, &frame))
    }
}

/// [R140-2] The kinds of the statements that write only comments and docs.
const NO_CODE: [&str; 3] = ["comment", "text", "doc"];

/// The result of a check of one step with a tree intent file.
struct TreeStep<'r> {
    report: &'r StepReport,
}

impl TreeStep<'_> {
    /// [R138-5] The error of a stored step whose file no longer gives `EQUAL` on its stored
    /// trees.
    fn not_valid(step: &Step, file: &IntentFile, verdict: &semilla_transform::Verdict<'_>) -> anyhow::Error {
        anyhow::anyhow!(
            "the store is not valid: step {} has the tree intent file `{}`, and its check on the stored trees no longer gives `EQUAL`: {}",
            step.index,
            file.path,
            verdict.result_line()
        )
    }

    /// The result with the form: the parts of the step that do not come from a map (the errors,
    /// the line diff) stay; each fact, statement, proposal, and line of a map goes.
    fn reduced(&self, form: TreeForm) -> StepReport {
        let report = self.report;
        StepReport {
            step: report.step,
            intent: report.intent.clone(),
            errors: report.errors.clone(),
            changed_lines: report.changed_lines,
            hunks: report.hunks.clone(),
            own_diff: report.own_diff,
            diff_trees: report.diff_trees.clone(),
            names_gap: report.names_gap.clone(),
            tree: Some(form),
            ..StepReport::default()
        }
    }

    /// [R140-2] The number of each statement of the file: the contents of the frame name each
    /// statement as `[N]` at the start of its line.
    fn numbers(frame: &str) -> Vec<usize> {
        let numbers: std::collections::BTreeSet<usize> = frame
            .lines()
            .filter_map(|line| line.trim_start().strip_prefix('[')?.split_once("] ")?.0.parse().ok())
            .collect();
        numbers.into_iter().collect()
    }

    /// The statements and the places of a pair that is not kept, for the judgment. A statement
    /// that writes only comments and docs (`comment`, `text`, `doc`) has no code: its pairs are
    /// never the place of a compiled difference and never a cause.
    fn places(pair: &semilla_transform::Pair) -> Option<PairPlaces> {
        let code: Vec<usize> = pair
            .statements
            .iter()
            .filter(|statement| !NO_CODE.contains(&statement.kind.as_str()))
            .map(|statement| statement.number)
            .chain(pair.with_file)
            .filter(|number| *number > 0)
            .collect();
        let all = PairPlaces {
            statements: code,
            ..TreeStep::all_places(pair)
        };
        (pair.kind != semilla_transform::PairKind::Kept && !all.statements.is_empty()).then_some(all)
    }

    /// [R142-4] Each statement with the pairs that are not kept, in the order of the numbers.
    fn items(pairs: &[semilla_transform::Pair]) -> Vec<TreeStatement> {
        let mut items: BTreeMap<usize, TreeStatement> = BTreeMap::new();
        let side = |places: &[semilla_transform::Place]| -> Vec<String> {
            places
                .iter()
                .map(|place| format!("{}:{}-{} {}", place.file, place.lines.0, place.lines.1, place.label))
                .collect()
        };
        pairs
            .iter()
            .filter(|pair| pair.kind != semilla_transform::PairKind::Kept)
            .flat_map(|pair| {
                pair.statements
                    .iter()
                    .filter(|statement| statement.number > 0)
                    .map(move |statement| (pair, statement))
            })
            .for_each(|(pair, statement)| {
                let item = items.entry(statement.number).or_insert_with(|| TreeStatement {
                    number: statement.number,
                    step: statement.step.clone(),
                    text: statement.text.lines().next().unwrap_or_default().to_string(),
                    pairs: Vec::new(),
                });
                item.pairs.push(TreePairLine {
                    kind: format!("{:?}", pair.kind).to_lowercase(),
                    old: side(&pair.old),
                    new: side(&pair.new),
                });
            });
        items.into_values().collect()
    }

    /// [R147-1] The origin of each token of each changed Rust file of the new tree, from the
    /// check of the library. A comment and a trailing `,` that the compare does not count are no
    /// token of a macro call. A file with no answer of the library has no token with an origin.
    fn origins(verdict: &semilla_transform::Verdict<'_>, new: &semilla_transform::Files, changed: &[String]) -> TokenOrigins {
        let files = changed
            .iter()
            .filter(|path| std::path::Path::new(path).extension().is_some_and(|extension| extension == "rs"))
            .filter_map(|path| Some((path, new.text(path)?.len())))
            .map(|(path, len)| {
                let tokens = verdict.range_origin(path, (0, len)).map_or_else(Vec::new, |range| {
                    range
                        .tokens
                        .into_iter()
                        .filter(|(token, _)| !token.comment)
                        .filter_map(|(token, origin)| {
                            let origin = match origin {
                                semilla_transform::TokenOrigin::Old { token: old, .. } => TokenOrigin::Old {
                                    file: old.file,
                                    bytes: old.bytes,
                                },
                                semilla_transform::TokenOrigin::Made(number) => TokenOrigin::Made(number),
                                semilla_transform::TokenOrigin::Free => return None,
                            };
                            Some((token.bytes, origin))
                        })
                        .collect()
                });
                (path.clone(), tokens)
            })
            .collect();
        TokenOrigins { files }
    }

    /// [R141-5] Marks each pair inside the new places of a copied pair as a pair of the copy.
    /// [R143-5] A pair of a copy keeps only its new places: its old side is the source of the
    /// copy, which the copy does not change, so it holds no changed node, no body, and no
    /// spotlight.
    fn with_copies(all: Vec<PairPlaces>) -> Vec<PairPlaces> {
        let copies: Vec<Lines> = all
            .iter()
            .filter(|pair| pair.copy)
            .flat_map(|pair| pair.places.iter().filter(|place| !place.old).cloned())
            .collect();
        all.into_iter()
            .map(|pair| {
                let mut new = pair.places.iter().filter(|place| !place.old).peekable();
                let copy = pair.copy || new.peek().is_some() && new.all(|place| copies.iter().any(|copy| place.inside(copy)));
                if !copy {
                    return pair;
                }
                let (places, bytes) = pair.places.into_iter().zip(pair.bytes).filter(|(place, _)| !place.old).unzip();
                PairPlaces { places, bytes, copy, ..pair }
            })
            .collect()
    }

    /// [R148-1] The image map of the library: the functions, the closures, the constants, the
    /// statics, and the modules of the two trees, each old one with its image.
    fn images(map: Option<&semilla_transform::NodeMap>) -> NodeImages {
        use semilla_transform::{Fate, Node, NodeKind};
        let at = |node: &Node| {
            let kind = match node.kind {
                NodeKind::Fn => "fn",
                NodeKind::Closure => "closure",
                NodeKind::Const => "const",
                NodeKind::Static => "static",
                NodeKind::Module => "module",
                NodeKind::Impl | NodeKind::Body => return None,
            };
            Some(NodeAt {
                file: node.file.clone(),
                bytes: node.bytes,
                kind,
            })
        };
        let Some(map) = map else {
            return NodeImages::default();
        };
        NodeImages {
            old: map
                .old
                .iter()
                .filter_map(|(node, fate)| {
                    let image = match fate {
                        Fate::Image(image) => at(image),
                        Fate::Removed(_) | Fate::Inlined { .. } => None,
                    };
                    Some((at(node)?, image))
                })
                .collect(),
            new: map.new.iter().filter_map(|(node, _)| at(node)).collect(),
        }
    }

    /// The statements and the places of a pair.
    fn all_places(pair: &semilla_transform::Pair) -> PairPlaces {
        // [R142-5] A pair that moves with its file belongs also to the statement that moves the
        // file.
        let statements: Vec<usize> = pair
            .statements
            .iter()
            .map(|statement| statement.number)
            .chain(pair.with_file)
            .filter(|number| *number > 0)
            .collect();
        let side = |old: bool, places: &[semilla_transform::Place]| -> Vec<Lines> {
            places
                .iter()
                .map(|place| Lines {
                    old,
                    file: place.file.clone(),
                    first: place.lines.0,
                    last: place.lines.1,
                })
                .collect()
        };
        // A changed pair whose own tokens do not change only holds the changed pairs inside it.
        let container = pair.kind == semilla_transform::PairKind::Changed && !pair.own;
        let code = pair.kind != semilla_transform::PairKind::Kept
            && !container
            && pair
                .statements
                .iter()
                .any(|statement| statement.number > 0 && !NO_CODE.contains(&statement.kind.as_str()));
        PairPlaces {
            statements,
            places: side(true, &pair.old).into_iter().chain(side(false, &pair.new)).collect(),
            copy: pair.kind == semilla_transform::PairKind::Copied,
            bytes: pair.old.iter().chain(&pair.new).map(|place| place.bytes).collect(),
            code,
        }
    }
}
