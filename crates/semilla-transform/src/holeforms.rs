//! The answers of the rule "a hole is context" in the check: the `HOLE:` and `SIMILAR:`
//! answers, the converted forms, and the counts of the full map (see "A hole is context" in
//! `README.md`).

use std::cell::Cell;
use std::collections::BTreeMap;

use semilla_syntax::lang::Lang;

use crate::coarse::{Checked, Checker, Forms};
use crate::convert::{Converted, Form};
use crate::intent::Entry;
use crate::layout::Levels;
use crate::stmttokens::{At, StmtTokens};

/// The answers of the rule "a hole is context": the converted forms, the count of the applies
/// of their trials, and the refusals of the switches.
pub(crate) struct HoleAnswers {
    pub(crate) forms: Vec<Form>,
    pub(crate) trials: usize,
    /// The counts of the full map.
    pub(crate) map: Option<crate::MapCount>,
    /// The answer of the converter for each statement with a hole over a change, when the
    /// check tries the forms.
    pub(crate) converted: Vec<Converted>,
    /// The `HOLE:` and `SIMILAR:` answers of the switches that are on, by statement.
    pub(crate) refused: BTreeMap<usize, Vec<String>>,
    /// The count of the holes over a change of the statements with a `HOLE:` answer.
    pub(crate) holes: usize,
    /// The quality notes `similar:` of the switch `SIMILAR:`, by statement.
    pub(crate) similar: BTreeMap<usize, Vec<String>>,
    /// The trial form of each statement that writes code that stays (see
    /// [`crate::keptforms`]): no trial of it runs in the check.
    pub(crate) kept: Vec<crate::keptforms::Kept>,
}

impl Checker<'_> {
    /// The answers of the rule "a hole is context" for a file whose result equals the new tree.
    /// Only `refine` (and `convert`) runs the converter: the check names each hole over a change
    /// and makes no trial of a form.
    pub(crate) fn hole_answers(&self, checked: &Checked, wanted: Forms) -> HoleAnswers {
        let mut out = HoleAnswers {
            forms: Vec::new(),
            trials: 0,
            map: None,
            converted: Vec::new(),
            refused: BTreeMap::new(),
            holes: 0,
            similar: BTreeMap::new(),
            kept: Vec::new(),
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
        let (converted, answers) = if let Forms::Refine(until, limit) = wanted {
            self.convert(&stmt_tokens, (&locals, &all), (&sides.made, (until, limit)), &trials)
        } else {
            (Vec::new(), Vec::new())
        };
        // A trial of a form gets the `SIMILAR:` answers too: a form that removes and adds a
        // similar thing in one place is no form of the rule.
        (out.refused, out.similar) = stmt_tokens.refusals((&locals, &answers), &sides, switches);
        // A trial ignores the answer of a statement outside its forms: the file has the answer
        // with each form, so the answer says nothing about a form.
        if wanted == Forms::Trial {
            let ranges = Checker::form_ranges(self.text);
            let spans: BTreeMap<usize, (usize, usize)> = all.iter().map(|stmt| (stmt.id, stmt.span)).collect();
            let inside = |(lo, hi): &(usize, usize)| ranges.iter().any(|(a, b)| a <= lo && hi <= b);
            out.refused.retain(|stmt, _| spans.get(stmt).is_some_and(inside));
        }
        let answered = |stmt: &usize| (out.refused.get(stmt).into_iter().flatten()).any(|line| line.starts_with("HOLE:"));
        out.holes = (locals.iter().filter(|local| answered(&local.stmt))).map(|local| local.over.len()).sum();
        out.converted = answers;
        out.forms = converted;
        if switches {
            out.kept = stmt_tokens.kept_forms((&locals, &all), &sides);
        }
        out.trials = trials.get();
        out
    }

    /// The byte ranges of the forms of a trial text: from each marker `/* form K */` to the
    /// next marker `/* form K end */`. The forms of a trial do not nest.
    fn form_ranges(text: &str) -> Vec<(usize, usize)> {
        let marks = text
            .match_indices("/* form ")
            .map(|(at, _)| (at, text[at..].split(' ').nth(3) == Some("end")));
        let (ends, starts): (Vec<_>, Vec<_>) = marks.partition(|(_, end)| *end);
        starts
            .iter()
            .zip(&ends)
            .map(|((lo, _), (hi, _)): (&(usize, bool), _)| (*lo, *hi))
            .collect()
    }

    /// A form with the lines of its code in the layout of `refine`: the first line as it is,
    /// and each other line one level deeper than the statement for each level that the line has
    /// more than the least indented line (see [`Levels`]). A least indented line that starts with a close
    /// bracket closes the code of the first line: it is at the level of the statement. With no
    /// such line, the least indented lines go on the code of the first line: each line is one
    /// more level deeper.
    pub(crate) fn layout(form: &str, lang: Lang) -> String {
        let mut lines = form.lines();
        let first = lines.next().unwrap_or_default().to_string();
        let rest: Vec<&str> = lines.collect();
        let written = || rest.iter().copied().filter(|line| !line.trim().is_empty());
        let least = written().map(Levels::indent).min().unwrap_or_default();
        let levels = Levels::of(lang, least, written());
        let closes = |line: &&str| Levels::indent(line) == least && line.trim_start().starts_with(['}', ')', ']']);
        let base = usize::from(!rest.iter().any(closes));
        let shaped = rest.iter().map(|line| {
            let depth = base + levels.depth(line);
            format!("{}{}", " ".repeat(8 * depth), line.trim_start_matches(' '))
        });
        std::iter::once(first).chain(shaped).collect::<Vec<String>>().join("\n")
    }
}

impl StmtTokens<'_> {
    /// The new file and the byte range of the new text of a site: from the first to the last
    /// new token that the statement makes or that an old token of its edit becomes, in one new
    /// file, with each plain comment that the statement makes between those tokens and their
    /// neighbors.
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
