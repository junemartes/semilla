//! The converter of the rule "a hole is context" (see "The converter" in `README.md`).
//!
//! - A statement with a hole over a change gets its FORM: for each site, the same change with
//!   the old code of the site and its new code written out (`replace { OLD } => { NEW }`).
//! - The rounds of `refine` then align the two sides top down: each element that is equal on
//!   the two sides becomes a `$keep` hole, and one old and one new element of the same kind
//!   between equal neighbors are a pair whose children align in turn. A changed element with no
//!   equal child stays written: a changed statement is a whole.
//! - The PROOF of a group of forms: the check accepts the file with the forms, after the rounds
//!   of `refine`; no statement of the forms has a hole over a change; and each token that a
//!   statement of the group changed (a token of a site that its local diff does not pair) is
//!   made or removed by a statement of the new file.

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};

use crate::coarse::{Checked, Checker};
use crate::holes::Local;
use crate::intent::{Entry, Op, Parser, Stmt};
use crate::pattern::Pattern;
use crate::refine::Refine;
use crate::stmttokens::{At, StmtTokens};

/// True when the check refuses a statement with a hole over a change; else the statement
/// stays as it is and only `refine` and `convert` write its form.
pub(crate) const REFUSE_HOLE_OVER_CHANGE: bool = false;

/// True when the check refuses a whole added or removed thing that is more than
/// [`SIMILAR_PERCENT`] similar to a candidate (see "The similarity of a whole thing" in
/// `README.md`); else the measure refuses nothing.
pub(crate) const REFUSE_SIMILAR_WHOLE: bool = false;

/// The similarity in percent above which a whole added or removed thing is the same thing with
/// edits.
pub(crate) const SIMILAR_PERCENT: usize = 50;

/// The count of the texts that a `HOLE:` answer shows.
const SHOWN: usize = 2;

/// The count of the applies of the intent file that the trials of the converted forms of one
/// file may run; a form whose trial does not fit gets no answer of the check.
const CONVERT_APPLIES: usize = 24;

/// The count of the rounds of `refine` in the trial of a form.
const FORM_ROUNDS: usize = 8;

/// A form at the byte range of its statement in the intent text.
pub(crate) type Form = ((usize, usize), String);

/// The answer of the converter for one statement with a hole over a change.
#[derive(Clone, Debug)]
pub struct Converted {
    /// The number of the statement.
    pub stmt: usize,
    /// The kind of the statement (`replace`, `rewrite`, ...).
    pub kind: String,
    /// The count of the rounds of `refine` that the file with the form needs before the check
    /// accepts it (0: the form is accepted as it is); `None` when no form is accepted.
    pub rounds: Option<usize>,
    /// Why no form is accepted; empty when a form is accepted.
    pub why: String,
    /// The form, with one line for each line of its code; empty when the tool writes none.
    pub form: String,
}

impl Converted {
    /// The line of `convert`: the rounds of the accepted form, or why the tool has none.
    #[must_use]
    pub fn line(&self) -> String {
        let answer = self
            .rounds
            .map_or_else(|| format!("no form: {}", self.why), |rounds| format!("accepted after {rounds} rounds"));
        let lines = self.form.lines().count();
        format!("convert: statement {} {}: {answer}; form of {lines} lines", self.stmt, self.kind)
    }
}

impl Converted {
    /// The `HOLE:` answer of a statement: its holes over a change, then the converted form
    /// that the check accepts, or why the converter has none.
    fn hole_line(local: &Local, converted: &[Converted]) -> String {
        let shown: Vec<String> = (local.over.iter().take(SHOWN))
            .map(|hole| {
                let text: String = hole.text.chars().take(80).collect();
                let side = if hole.old { "old" } else { "new" };
                format!("{side} \"{}\" line {}: `{text}`", hole.at.0, hole.at.1)
            })
            .collect();
        let more = local.over.len().saturating_sub(SHOWN);
        let more = if more > 0 { format!(" and {more} more") } else { String::new() };
        let mine = converted.iter().find(|converted| converted.stmt == local.stmt);
        let tail = match mine {
            Some(converted) if converted.rounds.is_some() => format!(
                "; the form with the change written and each hole over code that stays (the check accepts it; `refine` writes it, with a `$keep` hole for each part that stays):\n{}",
                crate::coarse::Finer::indent(&converted.form)
            ),
            Some(converted) => format!("; no form that the check accepts ({}): write the change outside a hole", converted.why),
            None => "; write the change outside a hole".to_string(),
        };
        format!(
            "HOLE: a hole of the statement holds code that changes: {}{more}; a hole is context, the code under it stays{tail}",
            shown.join(", ")
        )
    }
}

/// The size of an intent text: its statements, its lines that are not blank, and its tokens.
#[derive(Clone, Copy, Debug)]
pub struct IntentSize {
    pub stmts: usize,
    pub lines: usize,
    pub tokens: usize,
}

impl std::fmt::Display for IntentSize {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} statements, {} lines, {} tokens", self.stmts, self.lines, self.tokens)
    }
}

impl crate::Mapping<'_> {
    /// The size of the intent text.
    #[must_use]
    pub fn intent_size(&self) -> IntentSize {
        let entries = Parser::parse(self.text);
        let mut stmts = Vec::new();
        Entry::stmts(&entries, &mut stmts);
        IntentSize {
            stmts: stmts.len(),
            lines: self.text.lines().filter(|line| !line.trim().is_empty()).count(),
            tokens: crate::source::Source::parse(self.text).tokens.toks.len(),
        }
    }
}

/// What the forms of a file must prove, by the span of each statement.
#[derive(Default)]
pub(crate) struct Proof {
    /// The tokens that each statement changes: true for an old token.
    pub(crate) changed: BTreeMap<(usize, usize), Vec<(bool, At)>>,
    /// The text of each statement with a hole over a change.
    pub(crate) over: BTreeMap<(usize, usize), String>,
    /// The count of the applies that the trials may run.
    pub(crate) budget: usize,
}

/// The forms that a trial accepts with their rounds, and the reason for each form that it does
/// not accept.
pub(crate) type Trials = (Vec<(Form, usize)>, Vec<((usize, usize), String)>);

impl Proof {
    /// The proof of the statements of a file: their changed tokens and the texts of the
    /// statements with a hole over a change.
    pub(crate) fn of(locals: &[Local], stmts: &[&Stmt], text: &str) -> Proof {
        let spans: BTreeMap<usize, (usize, usize)> = stmts.iter().map(|stmt| (stmt.id, stmt.span)).collect();
        let span = |local: &Local| spans.get(&local.stmt).copied();
        Proof {
            changed: locals.iter().filter_map(|local| Some((span(local)?, local.changed.clone()))).collect(),
            over: locals
                .iter()
                .filter(|local| !local.over.is_empty())
                .filter_map(|local| span(local).map(|(lo, hi)| ((lo, hi), text[lo..hi].to_string())))
                .collect(),
            budget: usize::MAX,
        }
    }
}

impl Checker<'_> {
    /// The answer of the converter for each statement with a hole over a change, and the forms
    /// that the check accepts.
    pub(crate) fn convert(
        &self,
        stmt_tokens: &StmtTokens,
        (locals, all): (&[Local], &[&Stmt]),
        made: &BTreeMap<usize, Vec<At>>,
        trials: &Cell<usize>,
    ) -> (Vec<Form>, Vec<Converted>) {
        let over: BTreeSet<usize> = locals.iter().filter(|local| !local.over.is_empty()).map(|local| local.stmt).collect();
        let none = Vec::new();
        let stmts: Vec<&Stmt> = all.iter().filter(|stmt| over.contains(&stmt.id)).copied().collect();
        let written: Vec<(&Stmt, Result<String, String>)> = stmts
            .iter()
            .map(|stmt| (*stmt, stmt_tokens.site_forms(stmt, made.get(&stmt.id).unwrap_or(&none))))
            .collect();
        let forms: Vec<Form> = written
            .iter()
            .filter_map(|(stmt, form)| form.as_ref().ok().map(|form| (stmt.span, form.clone())))
            .collect();
        let proof = Proof {
            budget: trials.get() + CONVERT_APPLIES,
            ..Proof::of(locals, all, self.text)
        };
        let (accepted, refused) = self.proved_forms((&forms, &[]), &proof, trials);
        let answers = written
            .into_iter()
            .map(|(stmt, form)| {
                let kind = stmt.op.two_sided().unwrap_or("statement").to_string();
                let rounds = accepted.iter().find(|((span, _), _)| *span == stmt.span).map(|(_, rounds)| *rounds);
                let why = match &form {
                    Err(why) => why.clone(),
                    Ok(_) => refused
                        .iter()
                        .find(|(span, _)| *span == stmt.span)
                        .map_or_else(String::new, |(_, why)| why.clone()),
                };
                Converted {
                    stmt: stmt.id,
                    kind,
                    rounds,
                    why,
                    form: form.unwrap_or_default(),
                }
            })
            .collect();
        (accepted.into_iter().map(|(form, _)| form).collect(), answers)
    }

    /// The forms of `forms` that the check accepts with their proof, on top of the accepted
    /// forms `base`: the group when its file is accepted, else the accepted forms of the first
    /// half, then those of the second half on top of them; the reason for each single form that
    /// is not accepted. So the accepted forms are accepted together.
    pub(crate) fn proved_forms(&self, (forms, base): (&[Form], &[Form]), proof: &Proof, trials: &Cell<usize>) -> Trials {
        if forms.is_empty() {
            return (Vec::new(), Vec::new());
        }
        let tried = self.proof_trial((forms, base), proof, trials);
        let half = forms.len() / 2;
        match tried {
            Ok(rounds) => (forms.iter().map(|form| (form.clone(), rounds)).collect(), Vec::new()),
            Err(why) if half == 0 => (Vec::new(), forms.iter().map(|(span, _)| (*span, why.clone())).collect()),
            Err(_) => {
                let (a, b) = forms.split_at(half);
                let a = self.proved_forms((a, base), proof, trials);
                let more: Vec<Form> = base.iter().cloned().chain(a.0.iter().map(|(form, _)| form.clone())).collect();
                let b = self.proved_forms((b, &more), proof, trials);
                ([a.0, b.0].concat(), [a.1, b.1].concat())
            }
        }
    }

    /// The count of the rounds of `refine` after which the check accepts the file with each
    /// form in place of its statement, and the proof holds; else the reason.
    fn proof_trial(&self, (forms, base): (&[Form], &[Form]), proof: &Proof, trials: &Cell<usize>) -> Result<usize, String> {
        if trials.get() >= proof.budget {
            return Err(format!("not tried: the trials of the file used their {CONVERT_APPLIES} applies"));
        }
        let first = Refine { text: self.text }.apply(&[base, forms].concat());
        (0..FORM_ROUNDS)
            .try_fold(first, |text, round| {
                let checked = Checker {
                    old: self.old,
                    new: self.new,
                    text: &text,
                }
                .run_with(crate::coarse::Forms::Trial);
                trials.set(trials.get() + checked.applies);
                if checked.accepted {
                    return Err(self.proves((&checked, &text), forms, proof).map(|()| round));
                }
                if checked.refined.is_empty() {
                    return Err(Err(Checker::why(&checked.text)));
                }
                Ok(Refine { text: &text }.apply(&checked.refined))
            })
            .err()
            .unwrap_or_else(|| Err(format!("not accepted after {FORM_ROUNDS} rounds of `refine`")))
    }

    /// The first answer of a report that the check does not accept.
    fn why(report: &str) -> String {
        let words = ["ERROR", "DIFFERS", "FALSE", "COARSE", "MIXED"];
        let found = report
            .lines()
            .find_map(|line| words.iter().find(|word| line.contains(*word)).map(|word| (*word, line)));
        found.map_or_else(
            || "the check does not accept the form".to_string(),
            |(word, line)| format!("{word}: {}", line.trim().chars().take(160).collect::<String>()),
        )
    }

    /// True when the accepted file `text` proves the forms: no statement of the forms has a
    /// hole over a change, and the file states each token that a statement of the forms
    /// changed.
    fn proves(&self, (checked, text): (&Checked, &str), forms: &[Form], proof: &Proof) -> Result<(), String> {
        let pairs = checked.pairs.as_ref().ok_or_else(|| "the result is not the new tree".to_string())?;
        let stmt_tokens = StmtTokens {
            pairs,
            trees: (self.old, self.new),
            text,
        };
        let sides = stmt_tokens.sides();
        let locals = stmt_tokens.locals(&sides);
        let entries = Parser::parse(text);
        let mut stmts = Vec::new();
        Entry::stmts(&entries, &mut stmts);
        let texts: BTreeMap<usize, &str> = stmts.iter().map(|stmt| (stmt.id, &text[stmt.span.0..stmt.span.1])).collect();
        let group: BTreeSet<(usize, usize)> = forms.iter().map(|(span, _)| *span).collect();
        let others: BTreeSet<&str> = proof
            .over
            .iter()
            .filter(|(span, _)| !group.contains(span))
            .map(|(_, text)| text.as_str())
            .collect();
        let stays = locals
            .iter()
            .filter(|local| !local.over.is_empty())
            .filter(|local| texts.get(&local.stmt).is_none_or(|text| !others.contains(text)))
            .count();
        let stated: BTreeSet<(bool, &At)> = (sides.removed.values().flatten().map(|at| (true, at)))
            .chain(sides.made.values().flatten().map(|at| (false, at)))
            .collect();
        let less = (group.iter().filter_map(|span| proof.changed.get(span)).flatten())
            .filter(|(old, at)| !stated.contains(&(*old, at)))
            .count();
        match (stays, less) {
            (0, 0) => Ok(()),
            (0, _) => Err(format!("the form states {less} changed token(s) as kept")),
            _ => Err(format!("{stays} statement(s) of the form keep a hole over a change")),
        }
    }
}

impl StmtTokens<'_> {
    /// The `HOLE:` and `SIMILAR:` answers of the switches that are on, by statement.
    pub(crate) fn refusals(&self, (locals, converted): (&[Local], &[Converted]), sides: &crate::mapcount::Sides) -> BTreeMap<usize, Vec<String>> {
        let holes = (locals.iter())
            .filter(|local| REFUSE_HOLE_OVER_CHANGE && !local.over.is_empty())
            .map(|local| (local.stmt, Converted::hole_line(local, converted)));
        let similar = if REFUSE_SIMILAR_WHOLE { self.similar(sides) } else { Vec::new() };
        let similar = similar.iter().filter_map(|thing| Some((thing.stmt, self.similar_line(thing)?)));
        holes.chain(similar).fold(BTreeMap::new(), |mut map, (stmt, line)| {
            map.entry(stmt).or_insert_with(Vec::new).push(line);
            map
        })
    }

    /// The form of a `replace` or a `rewrite`: for each site of the statement, a `replace`
    /// with the old code of the site and its new code written out (a `remove` for a site with
    /// no new code), one after the other. Sites with the same old code and the same new code
    /// are one `rewrite` of that code: one written pattern names each of them.
    pub(crate) fn site_forms(&self, stmt: &Stmt, made: &[At]) -> Result<String, String> {
        if !stmt.op.inner().is_empty() {
            return Err("the statement has inner statements".to_string());
        }
        if !matches!(stmt.op, Op::Replace { .. } | Op::Rewrite { .. }) {
            return Err(format!("no form of a `{}` is built", stmt.op.two_sided().unwrap_or(&stmt.word)));
        }
        let edits: Vec<(&String, (usize, usize))> = (self.pairs.map.edits.iter())
            .flat_map(|(file, edits)| edits.iter().filter(|edit| edit.2 == stmt.id).map(move |edit| (file, (edit.0, edit.1))))
            .collect();
        let one = edits.len() == 1;
        let forms = edits.iter().map(|(file, range)| self.site_form((file, *range), made, one));
        let forms = forms.collect::<Result<Vec<(String, String)>, String>>()?;
        let mut seen = BTreeSet::new();
        let unique = forms.iter().filter(|form| seen.insert(*form));
        let lines = unique.map(|(old, new)| {
            let count = forms.iter().filter(|other| other.0 == *old && other.1 == *new).count();
            let form = match (count, new.is_empty()) {
                (1, true) => format!("remove {{ {old} }}"),
                (1, false) => format!("replace {{ {old} }} => {{ {new} }}"),
                (_, true) => format!("rewrite {{ {old} }} => {{ }}"),
                _ => format!("rewrite {{ {old} }} => {{ {new} }}"),
            };
            Checker::layout(&form)
        });
        Ok(lines.collect::<Vec<String>>().join("\n"))
    }

    /// The two sides of the form of one site: the old code of the edit and the new code between
    /// its first and its last token that the statement makes there or that an old token of the
    /// edit becomes. The new side of a site with no such new token is empty.
    /// With `one` false, the made tokens of the site are the made tokens between the images of
    /// the kept old tokens before and after the edit.
    fn site_form(&self, (file, (lo, hi)): (&str, (usize, usize)), made: &[At], one: bool) -> Result<(String, String), String> {
        let text = self.trees.0.text(file).ok_or_else(|| format!("no old file \"{file}\""))?;
        let old = Pattern::side_text(&text[lo..hi]);
        if old.trim().is_empty() {
            return Err("an edit of the statement has no old code".to_string());
        }
        let bounds = (!one)
            .then(|| self.pairs.map.old.get(file))
            .flatten()
            .and_then(|src| self.new_bounds(file, src.tokens.range_of(lo, hi)));
        let in_site = |at: &&At| bounds.as_ref().is_none_or(|(to, a, b)| &at.0 == to && *a <= at.1 && at.1 < *b);
        let mine: Vec<At> = made.iter().filter(in_site).cloned().collect();
        let new = self.new_range(Some((file, lo, hi)), &mine);
        if new.is_none() && mine.is_empty() {
            return Ok((old, String::new()));
        }
        let new = new.ok_or_else(|| "the new code of a site is in more than one file".to_string())?;
        Ok((old, Pattern::side_text(&new)))
    }
}
