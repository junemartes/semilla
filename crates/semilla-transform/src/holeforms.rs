//! The answers of the rule of the mixed holes in the check, and their exact forms (see "The
//! mixed holes" in `README.md`).
//!
//! The exact form of a refused statement is the same command with the code of its one site
//! written out on each side. The old side is the old text of the edit of the statement; the new
//! side is the new text from its first to its last token that the statement makes or that an
//! old token of the edit becomes. The check accepts it when the file with the form in place of
//! the statement, after the rounds of `refine` (each kept part becomes a `$keep` hole), is
//! accepted. A group of forms whose file the check accepts is accepted whole; else
//! each half of the group is a group of its own, down to one form.

use std::cell::Cell;
use std::collections::BTreeMap;

use crate::coarse::{Checked, Checker, Finer, Forms};
use crate::convert::{Converted, Form, Proof};
use crate::intent::{Anchor, Entry, Op, Stmt};
use crate::pattern::Pattern;
use crate::stmttokens::{At, StmtTokens};

/// True when the check refuses a statement with a mixed hole; else the answer is a note and the
/// verdict does not change.
pub(crate) const REFUSE_MIXED: bool = true;

/// The answers of the rule of the mixed holes: the answer of each refused statement, the
/// exact forms that the check accepts, and the count of the applies of their trials.
pub(crate) struct MixedAnswers {
    pub(crate) answers: BTreeMap<usize, String>,
    pub(crate) forms: Vec<Form>,
    pub(crate) trials: usize,
    /// The counts of the full map.
    pub(crate) map: Option<crate::MapCount>,
    /// The answer of the converter for each statement with a hole over a change, when the
    /// check tries the forms.
    pub(crate) converted: Vec<Converted>,
    /// The `HOLE:` and `SIMILAR:` answers of the switches that are on, by statement.
    pub(crate) refused: BTreeMap<usize, Vec<String>>,
}

impl Checker<'_> {
    /// The answers of the rule of the mixed holes for a file whose result equals the new tree.
    /// With `forms`, the check tries the exact form of each refused statement.
    pub(crate) fn mixed_answers(&self, checked: &Checked, wanted: Forms) -> MixedAnswers {
        let forms = matches!(wanted, Forms::Refine | Forms::Rounds);
        let mut out = MixedAnswers {
            answers: BTreeMap::new(),
            forms: Vec::new(),
            trials: 0,
            map: None,
            converted: Vec::new(),
            refused: BTreeMap::new(),
        };
        let Some(pairs) = checked.pairs.as_ref() else {
            return out;
        };
        let stmt_tokens = StmtTokens {
            pairs,
            trees: (self.old, self.new),
            text: self.text,
        };
        let sides = stmt_tokens.sides();
        let locals = stmt_tokens.locals(&sides);
        out.map = Some(sides.map_count(&locals));
        let mut all = Vec::new();
        Entry::stmts(&checked.entries, &mut all);
        let trials = Cell::new(0);
        let switches = wanted != Forms::Trial;
        let (converted, answers) = if wanted == Forms::Refine || (switches && crate::convert::REFUSE_HOLE_OVER_CHANGE) {
            self.convert(&stmt_tokens, (&locals, &all), &sides.made, &trials)
        } else {
            (Vec::new(), Vec::new())
        };
        if switches {
            out.refused = stmt_tokens.refusals((&locals, &answers), &sides);
        }
        out.converted = answers;
        let found = crate::holes::Mixed::of(&locals);
        let spans: BTreeMap<usize, (usize, usize)> = all.iter().map(|stmt| (stmt.id, stmt.span)).collect();
        let made = &sides.made;
        let none = Vec::new();
        let written: Vec<Form> = all
            .iter()
            .filter(|stmt| forms && found.iter().any(|mixed| mixed.stmt == stmt.id))
            .filter_map(|stmt| Some((stmt.span, Checker::layout(&stmt_tokens.form(stmt, made.get(&stmt.id).unwrap_or(&none))?))))
            .collect();
        out.forms = self
            .proved_forms((&written, &[]), &Proof::of(&locals, &all, self.text), &trials)
            .0
            .into_iter()
            .map(|(form, _)| form)
            .collect();
        let taken: std::collections::BTreeSet<(usize, usize)> = out.forms.iter().map(|(span, _)| *span).collect();
        out.forms.extend(converted.into_iter().filter(|(span, _)| !taken.contains(span)));
        for mixed in &found {
            let form = out.forms.iter().find(|(span, _)| Some(span) == spans.get(&mixed.stmt));
            let none = if forms {
                "\n      no exact form that the check accepts: write the change outside a hole (an inner statement for each change, or the new code written out)"
            } else {
                "\n      write the change outside a hole (an inner statement for each change, or the new code written out); `refine` tries the exact form"
            };
            let tail = form.map_or_else(
                || none.to_string(),
                |(_, form)| {
                    format!(
                        "\n      the exact form (the check accepts it in place of this statement; `refine` writes it, with a `$keep` hole for each part that stays):\n{}",
                        Finer::indent(form)
                    )
                },
            );
            out.answers.insert(mixed.stmt, mixed.reason() + tail.trim_end());
        }
        out.trials = trials.get();
        out
    }

    /// A form with the lines of its code in the layout of `refine`: the first line as it is,
    /// and each other line one level deeper than the statement for each 4 spaces that the line
    /// has more than the least indented line. A least indented line that starts with a close
    /// bracket closes the code of the first line: it is at the level of the statement. With no
    /// such line, the least indented lines go on the code of the first line: each line is one
    /// more level deeper.
    pub(crate) fn layout(form: &str) -> String {
        let mut lines = form.lines();
        let first = lines.next().unwrap_or_default().to_string();
        let rest: Vec<&str> = lines.collect();
        let indent = |line: &str| line.len() - line.trim_start_matches(' ').len();
        let least = rest
            .iter()
            .filter(|line| !line.trim().is_empty())
            .map(|line| indent(line))
            .min()
            .unwrap_or_default();
        let closes = |line: &&str| indent(line) == least && line.trim_start().starts_with(['}', ')', ']']);
        let base = usize::from(!rest.iter().any(closes));
        let shaped = rest.iter().map(|line| {
            let depth = base + indent(line).saturating_sub(least) / 4;
            format!("{}{}", " ".repeat(8 * depth), line.trim_start_matches(' '))
        });
        std::iter::once(first).chain(shaped).collect::<Vec<String>>().join("\n")
    }
}

impl StmtTokens<'_> {
    /// The exact form of a statement, or `None` when the statement has inner statements, more
    /// than one site or edit, or a form with no old pattern (a move, a `doc`, a name form).
    pub(crate) fn form(&self, stmt: &Stmt, made: &[At]) -> Option<String> {
        if !stmt.op.inner().is_empty() {
            return None;
        }
        let edits: Vec<(&String, (usize, usize))> = (self.pairs.map.edits.iter())
            .flat_map(|(file, edits)| edits.iter().filter(|edit| edit.2 == stmt.id).map(move |edit| (file, (edit.0, edit.1))))
            .collect();
        let old = match edits.as_slice() {
            [(file, (lo, hi))] => Some((file.as_str(), *lo, *hi)),
            [] => None,
            _ => return None,
        };
        let old_text = old.and_then(|(file, lo, hi)| self.trees.0.text(file).map(|text| Pattern::side_block(&text[lo..hi])));
        let new_text = self.new_range(old, (stmt.id, made));
        match (&stmt.op, old_text, new_text) {
            (Op::Replace { .. } | Op::Rewrite { .. } | Op::ReplaceItem(_), Some(old), Some(new)) => {
                Some(format!("replace {old} => {}", Pattern::side_block(&new)))
            }
            (Op::Add { at, .. }, _, Some(new)) => {
                let anchor = match at {
                    Some(Anchor::After(block)) => format!(" after {{ {} }}", block.text),
                    Some(Anchor::Before(block)) => format!(" before {{ {} }}", block.text),
                    _ => String::new(),
                };
                Some(format!("add {}{anchor}", Pattern::side_block(&new)))
            }
            (Op::Remove { keep_comment, .. }, Some(old), _) => Some(format!("remove {old}{}", if *keep_comment { " keep comment" } else { "" })),
            _ => None,
        }
    }

    /// The new text of a site: from the first to the last new token that the statement makes
    /// or that an old token of its edit becomes, in one new file, with each plain comment that
    /// the statement makes between those tokens and their neighbors.
    pub(crate) fn new_range(&self, old: Option<(&str, usize, usize)>, (stmt, made): (usize, &[At])) -> Option<String> {
        let (file, start, end) = self.new_span(old, (stmt, made))?;
        Some(self.source(false, &file)?.tokens.text[start..end].to_string())
    }

    /// The new file and the byte range of the text of [`StmtTokens::new_range`].
    pub(crate) fn new_span(&self, old: Option<(&str, usize, usize)>, (stmt, made): (usize, &[At])) -> Option<(String, usize, usize)> {
        let map = &self.pairs.map;
        let images = old.into_iter().flat_map(|(file, lo, hi)| {
            let (src, images) = (map.old.get(file), map.images.get(file));
            let (a, b) = src.map_or((0, 0), |src| src.tokens.range_of(lo, hi));
            (a..b).filter_map(move |i| images.and_then(|images| images.0[i].clone()))
        });
        let all: Vec<At> = made.iter().cloned().chain(images).collect();
        let file = &all.first()?.0;
        if all.iter().any(|(other, _)| other != file) {
            return None;
        }
        let (lo, hi) = (all.iter().map(|(_, i)| *i).min()?, all.iter().map(|(_, i)| *i).max()?);
        let src = self.source(false, file)?;
        let (start, end) = src.tokens.bytes(lo, hi + 1);
        let (start, end) = self
            .made_comments(file, (lo, hi), stmt)
            .fold((start, end), |(start, end), (a, b)| (start.min(a), end.max(b)));
        Some((file.clone(), start, end))
    }

    /// The byte ranges of the plain comment units of a new file that statement `stmt` makes
    /// in the gap before token `lo` or in the gap after token `hi`.
    fn made_comments(&self, file: &str, (lo, hi): (usize, usize), stmt: usize) -> impl Iterator<Item = (usize, usize)> {
        let src = self.source(false, file);
        let toks = src.map_or(&[][..], |src| &src.tokens.toks[..]);
        let units = src.map_or_else(Vec::new, |src| src.tokens.comment_units());
        let provs = self.pairs.map.toks.get(file).map_or_else(Vec::new, |(_, units)| units.clone());
        let gap = |a: Option<usize>, b: Option<usize>| {
            let from = a.and_then(|a| toks.get(a)).map_or(0, |tok| tok.end);
            let to = b.and_then(|b| toks.get(b)).map_or(usize::MAX, |tok| tok.start);
            (from, to)
        };
        let gaps = [gap(lo.checked_sub(1), Some(lo)), gap(Some(hi), Some(hi + 1))];
        let mine = move |k: &usize| matches!(provs.get(*k), Some(crate::trace::Prov::Made(id)) if *id == stmt);
        (0..units.len())
            .filter(mine)
            .map(move |k| units[k])
            .filter(move |(a, b)| gaps.iter().any(|(from, to)| from <= a && b <= to))
    }
}
