//! The public interface of the check: the two trees and the text of an intent file give the
//! verdict, the result files, and the inventory as data. The printed texts are the texts of the
//! commands of the binary.

use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet};

use crate::coarse::{Checked, Checker};
use crate::files::{Files, Outcome};
use crate::imagemap::{Fate, Node, NodeMap, Origin};
use crate::intent::Parser;
use crate::inventory::Inventory;
use crate::moveforms::WarningKey;
use crate::narrow::Narrow;
use crate::notes::{Note, NoteBlock, Notes};
use crate::originprops::OriginProperties;
use crate::origins::{OriginIndex, Origins, RangeOrigin, Token, TokenFate, TokenOrigin};
use crate::pairlines::{PairLine, PairLines};
use crate::pairlist::{Frame, Pair, Statement};
use crate::pairtext::PairText;
use crate::review::Review;
use crate::shown::Shown as _;
use crate::viewcover::ViewLines;
use crate::warnings::Warning;

/// The words of the answers that refuse a true statement.
const REFUSALS: [&str; 4] = ["COARSE", "HOLE", "SIMILAR", "UNLIKE"];

/// The old tree, the new tree, and the text of an intent file.
#[derive(Clone, Copy)]
pub struct Mapping<'a> {
    pub old: &'a Files,
    pub new: &'a Files,
    pub text: &'a str,
}

/// The result of a check of an intent file.
pub struct Verdict<'a> {
    mapping: Mapping<'a>,
    checked: Checked,
    nodes: OnceCell<Option<NodeMap>>,
    origin_index: OnceCell<OriginIndex>,
    /// The quality notes, and the report with their count in the result line.
    notes: OnceCell<(Vec<Note>, String)>,
}

/// The inventory text and the count of its entries.
pub struct Inventoried {
    pub text: String,
    pub count: usize,
}

impl<'a> Mapping<'a> {
    /// The check with the granularity rule.
    #[must_use]
    pub fn check(&self) -> Verdict<'a> {
        let (old, new) = Narrow {
            old: self.old,
            new: self.new,
            text: self.text,
        }
        .files();
        let checked = Checker {
            old: &old,
            new: &new,
            text: self.text,
        }
        .run();
        Verdict {
            mapping: *self,
            checked,
            nodes: OnceCell::new(),
            origin_index: OnceCell::new(),
            notes: OnceCell::new(),
        }
    }

    /// The check of [`Mapping::check`] where each open warning of the similarity is an error
    /// (`check --deny-warnings`, as `-D warnings` of the Rust compiler).
    #[must_use]
    pub fn check_denying(&self) -> Verdict<'a> {
        self.check_as(crate::coarse::Forms::Deny)
    }

    /// The check of [`Mapping::check`] that also tries the exact form of each statement with a
    /// mixed hole (see "The mixed holes" in `README.md`) and the converted form of each
    /// statement with a hole over a change (see "The converter"): `refine` writes the accepted
    /// forms.
    #[must_use]
    pub fn check_forms(&self) -> Verdict<'a> {
        self.check_forms_within(crate::convert::TRIAL_SECONDS)
    }

    /// The check of [`Mapping::check_forms`] whose converter tries forms for at most `seconds`
    /// seconds: at the bound, each form that is not proved gets the answer "not tried".
    #[must_use]
    pub fn check_forms_within(&self, seconds: u64) -> Verdict<'a> {
        let until = std::time::Instant::now() + std::time::Duration::from_secs(seconds);
        self.check_as(crate::coarse::Forms::Refine(until))
    }

    /// The check of [`Mapping::check_forms`] with no converted form: a later round of `refine`
    /// runs so, because the first round converts each statement that it can convert.
    #[must_use]
    pub fn check_rounds(&self) -> Verdict<'a> {
        self.check_as(crate::coarse::Forms::Rounds)
    }

    fn check_as(&self, forms: crate::coarse::Forms) -> Verdict<'a> {
        let (old, new) = Narrow {
            old: self.old,
            new: self.new,
            text: self.text,
        }
        .files();
        let checked = Checker {
            old: &old,
            new: &new,
            text: self.text,
        }
        .run_with(forms);
        Verdict {
            mapping: *self,
            checked,
            nodes: OnceCell::new(),
            origin_index: OnceCell::new(),
            notes: OnceCell::new(),
        }
    }

    /// The check on each file of the two trees, also the files that it does not need to read.
    #[must_use]
    pub fn check_all_files(&self) -> Verdict<'a> {
        let checked = Checker {
            old: self.old,
            new: self.new,
            text: self.text,
        }
        .run();
        Verdict {
            mapping: *self,
            checked,
            nodes: OnceCell::new(),
            origin_index: OnceCell::new(),
            notes: OnceCell::new(),
        }
    }

    /// The text of each result file that differs from the old file, by its path.
    #[must_use]
    pub fn result(&self) -> BTreeMap<String, String> {
        let outcome = self.apply();
        outcome
            .files
            .texts
            .into_iter()
            .filter(|(path, text)| self.old.texts.get(path) != Some(text))
            .collect()
    }

    /// The units of the result tree that are not equal to the new tree. `side` is the name
    /// of the result tree in the text: "old" for an empty intent text, else "result".
    #[must_use]
    pub fn inventory(&self, side: &str) -> Inventoried {
        let outcome = self.apply();
        let (text, count) = Inventory {
            result: &outcome.files,
            new: self.new,
            side,
        }
        .text();
        Inventoried { text: text.block(), count }
    }

    fn apply(&self) -> Outcome {
        Outcome::apply(self.old, self.new, &Parser::parse(self.text))
    }
}

impl Verdict<'_> {
    /// True when each statement is true, the result equals the new tree, and no statement is
    /// coarse.
    #[must_use]
    pub fn accepted(&self) -> bool {
        self.checked.accepted
    }

    /// True when the result equals the new tree with no false statement; a coarse statement
    /// can still make the file not accepted.
    #[must_use]
    pub fn equal(&self) -> bool {
        self.checked.pairs.is_some()
    }

    /// The full report: a line for each statement, each error and each file that differs,
    /// and the result line.
    #[must_use]
    pub fn report(&self) -> &str {
        &self.noted().1
    }

    /// The result line: `result: EQUAL: …`, `result: COARSE: …`, or `result: NOT EQUAL: …`.
    #[must_use]
    pub fn result_line(&self) -> &str {
        Verdict::last_result(self.report())
    }

    /// The last line of a report that starts with `result: `.
    fn last_result(report: &str) -> &str {
        report.lines().rfind(|line| line.starts_with("result: ")).unwrap_or_default()
    }

    /// Each answer that makes the file not accepted, in full: a false statement, a coarse
    /// statement, or a statement with a `HOLE:` or a `SIMILAR:` answer, with its indented
    /// lines; an error of the intent file; and a file that differs.
    #[must_use]
    pub fn answers(&self) -> Vec<String> {
        let blocks = self.checked.text.lines().fold(Vec::new(), |mut blocks: Vec<String>, line| {
            match blocks.last_mut() {
                Some(block) if line.starts_with(' ') => {
                    block.push('\n');
                    block.push_str(line);
                }
                _ => blocks.push(line.to_string()),
            }
            blocks
        });
        blocks.into_iter().filter(|block| Verdict::is_answer(block)).collect()
    }

    fn is_answer(block: &str) -> bool {
        let head = block.lines().next().unwrap_or_default();
        head.starts_with("ERROR ")
            || (head.starts_with("file ") && head.contains(" DIFFERS: "))
            || (head.starts_with("statement ")
                && (head.contains(": FALSE: ") || REFUSALS.iter().any(|word| block.contains(&format!("\n    {word}: ")))))
    }

    /// The intent text with each coarse statement that has a finer form that the check
    /// accepts replaced by that form, at its place, with each other byte kept, with the
    /// default count of the trials of the better forms of the notes. `None` when no statement
    /// has such a form.
    #[must_use]
    pub fn refined(&self) -> Option<String> {
        self.refined_within(crate::keptforms::NOTE_TRIALS)
    }

    /// The text of [`Verdict::refined`]: when the check has no finer form, the better forms
    /// of the notes that the check accepts, tried for at most `trials` applies of the intent
    /// file. The result is a fixed function of the trees, the file, and `trials`.
    #[must_use]
    pub fn refined_within(&self, trials: usize) -> Option<String> {
        self.refine_round(trials).0
    }

    /// The text of [`Verdict::refined_within`], and one line for each form of a move that it
    /// writes for an open warning, and for each note whose better form it writes (see "The forms of a move" in `README.md`). The order: the
    /// finer forms of the check, else the forms of a move, else the better forms of the notes.
    #[must_use]
    pub fn refine_round(&self, trials: usize) -> (Option<String>, Vec<String>) {
        let moves = if self.checked.refined.is_empty() {
            self.proved_moves(trials)
        } else {
            Vec::new()
        };
        let mut lines: Vec<String> = moves.iter().map(crate::moveforms::MoveForm::line).collect();
        let edits: Vec<crate::convert::Form> = if !self.checked.refined.is_empty() {
            self.checked.refined.clone()
        } else if moves.is_empty() {
            let notes = self.kept_notes(self.proved_notes(trials), trials);
            lines.extend(notes.iter().map(Note::refine_line));
            notes.into_iter().flat_map(|note| note.forms).collect()
        } else {
            moves.into_iter().flat_map(|found| found.forms).collect()
        };
        let text = (!edits.is_empty()).then(|| crate::refine::Refine { text: self.mapping.text }.apply(&edits));
        (text, lines)
    }

    /// The forms of a move of the open warnings that the check proves (see
    /// [`crate::moveforms`]), in the order of the warnings: no trial starts after `trials`
    /// applies of the intent file. A form whose edits overlap an earlier proved form, or whose
    /// warning an earlier form closes, gets no trial.
    fn proved_moves(&self, trials: usize) -> Vec<crate::moveforms::MoveForm> {
        let open: BTreeSet<WarningKey> = self.checked.warnings.iter().filter(|warning| warning.open()).map(Warning::key).collect();
        let Some(pairs) = self.checked.pairs.as_ref().filter(|_| self.checked.accepted && !open.is_empty()) else {
            return Vec::new();
        };
        let stmt_tokens = crate::stmttokens::StmtTokens {
            pairs,
            trees: (self.mapping.old, self.mapping.new),
            text: self.mapping.text,
        };
        let mut all = Vec::new();
        crate::intent::Entry::stmts(&self.checked.entries, &mut all);
        let wholes = self.checked.warnings.iter().any(|warning| warning.open() && !warning.run);
        let restated = if wholes {
            stmt_tokens.restated(&stmt_tokens.similar(&stmt_tokens.sides()))
        } else {
            Vec::new()
        };
        let candidates = stmt_tokens.move_forms(&self.checked.warnings, (&all, &restated, &stmt_tokens.sides()));
        let count = std::cell::Cell::new(0);
        candidates.into_iter().fold(Vec::new(), |mut proved, candidate| {
            let edits = proved.iter().flat_map(|found: &crate::moveforms::MoveForm| found.forms.iter());
            let taken = edits
                .clone()
                .any(|((a, b), _)| candidate.forms.iter().any(|((lo, hi), _)| a < hi && lo < b));
            let closed = proved.iter().any(|found| found.key == candidate.key);
            if taken || closed || count.get() >= trials {
                return proved;
            }
            let edits: Vec<crate::convert::Form> = edits.cloned().chain(candidate.forms.iter().cloned()).collect();
            let text = crate::refine::Refine { text: self.mapping.text }.apply(&edits);
            if self.closes(&text, (&open, Some(&candidate.key)), &count) {
                proved.push(candidate);
            }
            proved
        })
    }

    /// The notes of `notes` with a form whose forms keep the file accepted by the check (a
    /// trial of a form runs with no warning, so a form can take away the warning that a
    /// confirmation `unlike` of a different statement names). When the check refuses the file
    /// with each form, the notes are taken one at a time, in their order: a note is kept when
    /// the check accepts the file with it and the kept notes before it. No check starts after
    /// `trials` applies of the intent file.
    fn kept_notes(&self, notes: Vec<Note>, trials: usize) -> Vec<Note> {
        let notes: Vec<Note> = notes.into_iter().filter(|note| !note.forms.is_empty()).collect();
        let open: BTreeSet<WarningKey> = self.checked.warnings.iter().filter(|warning| warning.open()).map(Warning::key).collect();
        let count = std::cell::Cell::new(0);
        let text = |notes: &[&Note]| {
            let edits: Vec<crate::convert::Form> = notes.iter().flat_map(|note| note.forms.iter().cloned()).collect();
            crate::refine::Refine { text: self.mapping.text }.apply(&edits)
        };
        let all: Vec<&Note> = notes.iter().collect();
        if notes.is_empty() || self.closes(&text(&all), (&open, None), &count) {
            return notes;
        }
        let kept = notes.iter().fold(Vec::new(), |mut kept: Vec<&Note>, note| {
            let with: Vec<&Note> = kept.iter().copied().chain([note]).collect();
            if count.get() < trials && self.closes(&text(&with), (&open, None), &count) {
                kept.push(note);
            }
            kept
        });
        kept.into_iter().cloned().collect()
    }

    /// True when the check accepts `text`, and each open warning of it is a warning of `open`
    /// other than `key`. The count of the applies of the check goes to `count`.
    fn closes(&self, text: &str, (open, key): (&BTreeSet<WarningKey>, Option<&WarningKey>), count: &std::cell::Cell<usize>) -> bool {
        let verdict = Mapping {
            old: self.mapping.old,
            new: self.mapping.new,
            text,
        }
        .check();
        count.set(count.get() + verdict.checked.applies);
        let still = |warning: &Warning| {
            let found = warning.key();
            Some(&found) != key && open.contains(&found)
        };
        verdict.checked.accepted && verdict.checked.warnings.iter().filter(|warning| warning.open()).all(still)
    }

    /// The notes of an accepted file with the better forms that the check accepts, tried for
    /// at most `trials` applies of the intent file; none for a file that is not accepted.
    fn proved_notes(&self, trials: usize) -> Vec<Note> {
        let Some(pairs) = self.checked.pairs.as_ref().filter(|_| self.checked.accepted) else {
            return Vec::new();
        };
        let notes = Notes::of(pairs, (&self.checked.entries, self.mapping.text));
        let checker = Checker {
            old: self.mapping.old,
            new: self.mapping.new,
            text: self.mapping.text,
        };
        let stmt_tokens = crate::stmttokens::StmtTokens {
            pairs,
            trees: (self.mapping.old, self.mapping.new),
            text: self.mapping.text,
        };
        checker.better_notes(&notes, &self.checked.kept, (&stmt_tokens, &self.checked.entries), trials)
    }

    /// The counts of the full map, when the result equals the new tree (see "The full map" in
    /// `README.md`).
    #[must_use]
    pub fn map_count(&self) -> Option<crate::MapCount> {
        if self.checked.map.is_some() {
            return self.checked.map;
        }
        let pairs = self.checked.pairs.as_ref()?;
        let stmt_tokens = crate::stmttokens::StmtTokens {
            pairs,
            trees: (self.mapping.old, self.mapping.new),
            text: self.mapping.text,
        };
        let sides = stmt_tokens.sides();
        Some(sides.map_count(&stmt_tokens.locals(&sides)))
    }

    /// Each hole over a change of a statement with two sides, when the result equals the new
    /// tree (see "A hole is context" in `README.md`): empty when each hole is context.
    #[must_use]
    pub fn holes_over_change(&self) -> Vec<crate::HoleOverChange> {
        let Some(pairs) = self.checked.pairs.as_ref() else {
            return Vec::new();
        };
        let stmt_tokens = crate::stmttokens::StmtTokens {
            pairs,
            trees: (self.mapping.old, self.mapping.new),
            text: self.mapping.text,
        };
        let sides = stmt_tokens.sides();
        stmt_tokens.locals(&sides).into_iter().flat_map(|local| local.over).collect()
    }

    /// The answer of the converter for each statement with a hole over a change (see "The
    /// converter" in `README.md`); empty for a verdict of [`Mapping::check`].
    #[must_use]
    pub fn converted(&self) -> &[crate::Converted] {
        &self.checked.converted
    }

    /// The similarity of each whole thing that a statement adds or removes with the code of
    /// the other tree, when the result equals the new tree (see "The similarity of a whole
    /// thing" in `README.md`).
    #[must_use]
    pub fn similar(&self) -> Vec<crate::Similar> {
        self.stmt_tokens()
            .map_or_else(Vec::new, |stmt_tokens| stmt_tokens.similar(&stmt_tokens.sides()))
    }

    /// The similarity of each whole thing by one measure, in the order of [`Verdict::similar`].
    #[must_use]
    pub fn similar_by(&self, measure: crate::Measure) -> Vec<crate::Similar> {
        self.stmt_tokens()
            .map_or_else(Vec::new, |stmt_tokens| stmt_tokens.similar_by(&stmt_tokens.sides(), measure))
    }

    /// The similarity of each whole item and file at a different place by the three measures,
    /// as one word for each thing with only names of kinds and numbers (a masked row can show
    /// it): `SIDE.KIND.TOKENS.M1.M2.M3`, with `a` or `r` for an added or a removed thing, the
    /// tokens of M1, and the share in percent of the best candidate of each measure (`x`: no
    /// candidate), the words joined by `,` (`none`: no such thing).
    #[must_use]
    pub fn measure_words(&self) -> String {
        let by = crate::Measure::ALL.map(|measure| self.similar_by(measure));
        let words: Vec<String> = (by[0].iter().enumerate())
            .filter(|(_, thing)| matches!(thing.group, "file" | "item"))
            .map(|(k, thing)| {
                let share = |all: &[crate::Similar]| {
                    all.get(k)
                        .and_then(crate::Similar::apart)
                        .map_or_else(|| "x".to_string(), |(_, percent, _)| percent.to_string())
                };
                let side = if thing.added { "a" } else { "r" };
                format!(
                    "{side}.{}.{}.{}.{}.{}",
                    thing.kind.to_lowercase(),
                    thing.tokens,
                    share(&by[0]),
                    share(&by[1]),
                    share(&by[2])
                )
            })
            .collect();
        if words.is_empty() { "none".to_string() } else { words.join(",") }
    }

    /// The similarity of each added whole thing with its best candidate in the same place, by
    /// all tokens and by the names, literals, and operators with no name of the item itself,
    /// as one word for each thing with a candidate in the same place by one of the two
    /// measures: `GROUP.TOKENS.ALL.UNNAMED` (`x`: no candidate), the words joined by `,`
    /// (`none`: no such thing). The word has only names of kinds and numbers.
    #[must_use]
    pub fn same_words(&self) -> String {
        let [all, unnamed] = [crate::Measure::All, crate::Measure::Unnamed].map(|measure| self.similar_by(measure));
        let share = |thing: Option<&crate::Similar>| {
            thing
                .and_then(|thing| thing.percent(0))
                .map_or_else(|| "x".to_string(), |percent| percent.to_string())
        };
        let words: Vec<String> = (all.iter().zip(&unnamed))
            .filter(|(thing, other)| thing.added && (thing.best[0].is_some() || other.best[0].is_some()))
            .map(|(thing, other)| format!("{}.{}.{}.{}", thing.group, thing.tokens, share(Some(thing)), share(Some(other))))
            .collect();
        if words.is_empty() { "none".to_string() } else { words.join(",") }
    }

    /// The pairs of similar whole things above the limit of each class, with the edits of the
    /// intent file that put the restated form of each pair in place of its statements (see
    /// "The similarity by place" in `README.md`).
    #[must_use]
    pub fn restated(&self) -> Vec<crate::Restated> {
        self.stmt_tokens()
            .map_or_else(Vec::new, |stmt_tokens| stmt_tokens.restated(&stmt_tokens.similar(&stmt_tokens.sides())))
    }

    /// The statement tokens of the file, when the result equals the new tree.
    fn stmt_tokens(&self) -> Option<crate::stmttokens::StmtTokens<'_>> {
        Some(crate::stmttokens::StmtTokens {
            pairs: self.checked.pairs.as_ref()?,
            trees: (self.mapping.old, self.mapping.new),
            text: self.mapping.text,
        })
    }

    /// The measure of the mapping, when the result equals the new tree.
    #[must_use]
    pub fn measure(&self) -> Option<String> {
        (self.checked.pairs.as_ref()).map(|pairs| pairs.measure_without(&self.checked.warnings).text().block())
    }

    /// The pairs of the list elements of the two trees, when the result equals the new tree:
    /// one value for each unit of the mapping, in the order of the trees, with its statements.
    #[must_use]
    pub fn pairs(&self) -> Option<Vec<Pair>> {
        self.checked.pairs.as_ref().map(|pairs| pairs.list(&self.frame_of()))
    }

    /// Each statement of the intent file, in the order of the numbers, with its kind, its step,
    /// its scopes, the statement that holds it, and its line.
    #[must_use]
    pub fn statements(&self) -> Vec<Statement> {
        self.frame_of().statements().into_values().collect()
    }

    fn frame_of(&self) -> Frame<'_> {
        Frame {
            entries: &self.checked.entries,
            text: self.mapping.text,
        }
    }

    /// The lines of a pair of [`Verdict::pairs`]: each line of its two sides as kept, changed,
    /// added, or removed, as the review view prints them.
    #[must_use]
    pub fn pair_lines(&self, pair: &Pair) -> Vec<PairLine> {
        let Some(pairs) = self.checked.pairs.as_ref() else {
            return Vec::new();
        };
        PairLines {
            old: self.mapping.old,
            new: self.mapping.new,
            pairs,
        }
        .of(pair)
    }

    /// The text of the pairs, one line for each unit, when the result equals the new tree. It
    /// is printed from the list of [`Verdict::pairs`].
    #[must_use]
    pub fn pairs_text(&self) -> Option<String> {
        self.pairs().map(|pairs| PairText::of(&pairs).block())
    }

    /// The review view, when the result equals the new tree.
    #[must_use]
    pub fn review(&self) -> Option<String> {
        self.view().map(|review| review.text().block())
    }

    /// The review view with the folds of `fold`, when the result equals the new tree.
    #[must_use]
    pub fn review_with(&self, fold: crate::ViewFold) -> Option<String> {
        self.view().map(|review| review.text_with(fold).block())
    }

    /// The review view as data with the folds of `fold`, when the result equals the new tree.
    /// [`ReviewData::text`] prints it; [`Verdict::review_with`] is that text with each control
    /// character other than a line break and a tab as its escape.
    #[must_use]
    pub fn review_data(&self, fold: crate::ViewFold) -> Option<crate::ReviewData> {
        self.view().map(|review| review.data(fold))
    }

    /// The warnings of the similarity, open or confirmed, when the result equals the new tree
    /// (see "The warnings of the similarity" in `README.md`).
    #[must_use]
    pub fn warnings(&self) -> &[crate::Warning] {
        &self.checked.warnings
    }

    /// The property of the review view, when the result equals the new tree: the view prints
    /// each changed line of the pairs (see [`ViewLines`]).
    #[must_use]
    pub fn view_lines(&self) -> Option<ViewLines> {
        self.view().map(|review| crate::viewcover::Cover { review: &review }.lines())
    }

    /// The frame of the review view, when the result equals the new tree: its head (the counts
    /// and the flags) and its contents (each step with its sentence, each statement with the
    /// counts of its own lines), with no code.
    #[must_use]
    pub fn frame(&self) -> Option<String> {
        self.view().map(|review| review.frame().block())
    }

    /// The image map of the files that the check reads, when the result equals the new tree:
    /// each old node (a function, a closure, a constant, a static, an impl, a module, a body)
    /// with its image or the statements that remove it, and each new node with its old node,
    /// the statements that add it, or its source and its `copy`.
    #[must_use]
    pub fn node_map(&self) -> Option<&NodeMap> {
        self.nodes
            .get_or_init(|| self.checked.pairs.as_ref().map(crate::pairs::Pairs::node_map))
            .as_ref()
    }

    /// The fate of an old node, found by its file, its bytes, and its kind (its lines are not
    /// read). A node of a file that the check does not read is its own image when the new
    /// tree has the file with an equal text.
    #[must_use]
    pub fn image(&self, old: &Node) -> Option<Fate> {
        let found = self.node_map()?.old.iter().find(|(node, _)| Verdict::same_node(node, old));
        found
            .map(|(_, fate)| fate.clone())
            .or_else(|| self.unread(old).then(|| Fate::Image(old.clone())))
    }

    /// The origin of a new node, found as in [`Verdict::image`].
    #[must_use]
    pub fn origin(&self, new: &Node) -> Option<Origin> {
        let found = self.node_map()?.new.iter().find(|(node, _)| Verdict::same_node(node, new));
        found
            .map(|(_, origin)| origin.clone())
            .or_else(|| self.unread(new).then(|| Origin::Image(new.clone())))
    }

    /// The token (or the plain comment unit) of the new tree that holds a byte of a file, with
    /// its origin: its old token and the statement that carries it, or the statement that
    /// writes it. See "The origin of a token" in `README.md`. `None` when the result differs
    /// from the new tree or when no token holds the byte.
    #[must_use]
    pub fn token_origin(&self, file: &str, byte: usize) -> Option<(Token, TokenOrigin)> {
        self.origins()?.origin_at(file, byte)
    }

    /// The token (or the plain comment unit) of the old tree that holds a byte of a file, with
    /// its fate: its new token, or the statement that removes it.
    #[must_use]
    pub fn token_fate(&self, file: &str, byte: usize) -> Option<(Token, TokenFate)> {
        self.origins()?.fate_at(file, byte)
    }

    /// The origin of a byte range of a file of the new tree (a node that the caller knows, for
    /// example a macro call with its input): the origin of each token in it, the one old range
    /// of its tokens, and its statements (see [`RangeOrigin`]).
    #[must_use]
    pub fn range_origin(&self, file: &str, bytes: (usize, usize)) -> Option<RangeOrigin> {
        self.origins()?.range(file, bytes)
    }

    /// The three properties of the origins (see [`OriginProperties`]), when the result equals
    /// the new tree.
    #[must_use]
    pub fn origin_properties(&self) -> Option<OriginProperties> {
        let nodes = self.node_map()?;
        Some(self.origins()?.properties(nodes))
    }

    fn origins(&self) -> Option<Origins<'_>> {
        let pairs = self.checked.pairs.as_ref()?;
        Some(Origins {
            pairs,
            trees: (self.mapping.old, self.mapping.new),
            index: self.origin_index.get_or_init(|| OriginIndex::of(pairs)),
        })
    }

    /// The quality notes of an accepted file (see "Part 39" in `README.md`): what a reviewer
    /// of the file does not see. A note never changes the result.
    #[must_use]
    pub fn notes(&self) -> &[Note] {
        &self.noted().0
    }

    /// The block of the quality notes that `check` prints after the measure: empty with no note.
    #[must_use]
    pub fn notes_text(&self) -> String {
        NoteBlock(self.notes()).text()
    }

    /// The head line of the block of the quality notes (`quality notes: 3 (…)`), with no line
    /// break: empty with no note.
    #[must_use]
    pub fn notes_head(&self) -> String {
        self.notes_text().lines().next().unwrap_or_default().to_string()
    }

    fn noted(&self) -> &(Vec<Note>, String) {
        self.notes.get_or_init(|| {
            let notes = match &self.checked.pairs {
                Some(pairs) if self.checked.accepted => {
                    let notes = Notes::of(pairs, (&self.checked.entries, self.mapping.text));
                    notes.with_kept(notes.all(), (&self.checked.kept, false))
                }
                _ => Vec::new(),
            };
            let text = &self.checked.text;
            let line = Verdict::last_result(text);
            let at = text.rfind(line).filter(|_| !line.is_empty() && !notes.is_empty());
            let report = at.map_or_else(
                || text.clone(),
                |at| format!("{}{}{}", &text[..at], NoteBlock(&notes).result_line(line), &text[at + line.len()..]),
            );
            (notes, report)
        })
    }

    fn same_node(a: &Node, b: &Node) -> bool {
        (&a.file, a.bytes, a.kind) == (&b.file, b.bytes, b.kind)
    }

    /// True if the check reads no file of the path of the node and its old text and its new text
    /// are equal.
    fn unread(&self, node: &Node) -> bool {
        let read =
            (self.checked.pairs.as_ref()).is_some_and(|pairs| pairs.map.old.contains_key(&node.file) || pairs.map.new.contains_key(&node.file));
        let text = |files: &Files| files.texts.get(&node.file).cloned();
        !read && text(self.mapping.old).is_some() && text(self.mapping.old) == text(self.mapping.new)
    }

    fn view(&self) -> Option<Review<'_>> {
        self.checked.pairs.as_ref().map(|pairs| self.view_of(pairs))
    }

    fn view_of<'b>(&'b self, pairs: &'b crate::pairs::Pairs) -> Review<'b> {
        Review {
            pairs,
            entries: &self.checked.entries,
            text: self.mapping.text,
            old: self.mapping.old,
            new: self.mapping.new,
            warnings: &self.checked.warnings,
        }
    }

    /// When a Rust file differs from the new file: the pairs text and the measure of the files
    /// whose result equals the new file, and the Rust files that it leaves out.
    #[must_use]
    pub fn part_pairs_text(&self) -> Option<(String, &[String])> {
        let pairs = self.checked.part.as_ref()?;
        let text = PairText::of(&pairs.list(&self.frame_of())).block() + &pairs.measure().text().block();
        Some((text, &self.checked.left_out))
    }

    /// When a Rust file differs from the new file: the review view of the files whose result
    /// equals the new file, and the Rust files that it leaves out.
    #[must_use]
    pub fn part_review(&self) -> Option<(String, &[String])> {
        self.part_review_with(crate::ViewFold::default())
    }

    /// [`Verdict::part_review`] with the folds of `fold`.
    #[must_use]
    pub fn part_review_with(&self, fold: crate::ViewFold) -> Option<(String, &[String])> {
        let pairs = self.checked.part.as_ref()?;
        Some((self.view_of(pairs).text_with(fold).block(), &self.checked.left_out))
    }
}
