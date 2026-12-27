//! The warnings of the similarity (see "The warnings of the similarity" in `README.md`).
//!
//! - A whole item or file that a statement adds or removes and that is more than
//!   [`crate::convert::SIMILAR_PERCENT`] similar by [`crate::similar::MEASURE`] to a thing at a different
//!   place (a thing that the file removes or adds, or the node with the same name) gets a
//!   warning, when its kind is in [`SCOPE_KINDS`]. The top items of an added or a removed file
//!   are whole things too; an item of a file with a warning gets no second warning. A removed
//!   thing whose best candidate is an added thing with a warning for this pair gets no second
//!   warning.
//! - A run of old code that one statement removes and a different statement writes again (the
//!   code possibly moved) gets a warning with the share 100 %, when no added whole thing of the
//!   writer with a warning holds the new place of the run.
//! - A warning covers the elements that the measure lists as possibly moved under its pair of
//!   statements ([`Warning::moved`]).
//! - A warning does not refuse the file. The writer states what happened (`move`, `copy`,
//!   `replace`, `rename`), or confirms at the statement that the thing is new with `unlike
//!   THING: "reason"`. A confirmation that names no warning of its statement refuses the file
//!   (`UNLIKE:`). With [`crate::coarse::Forms::Deny`], each open warning refuses the file.

use std::collections::{BTreeMap, BTreeSet};

use semilla_syntax::rs::SyntaxKind;

use crate::intent::{Entry, Parser, Stmt, Unlike};
use crate::mapcount::Sides;
use crate::notes::Notes;
use crate::similar::Similar;
use crate::stmttokens::StmtTokens;

/// The kinds of whole items that get a warning; a whole file gets one too.
pub(crate) const SCOPE_KINDS: [SyntaxKind; 8] = [
    SyntaxKind::FN,
    SyntaxKind::STRUCT,
    SyntaxKind::ENUM,
    SyntaxKind::TRAIT,
    SyntaxKind::IMPL,
    SyntaxKind::UNION,
    SyntaxKind::MACRO_RULES,
    SyntaxKind::MACRO_DEF,
];

impl Similar {
    /// A match by name or place alone says nothing about whether the
    /// compared item was removed or added. Identify its revision instead.
    fn words(&self, class: usize) -> (&'static str, &'static str) {
        match (self.added, class) {
            (true, 2) => ("added", "old"),
            (false, 2) => ("removed", "new"),
            (true, _) => ("added", "removed"),
            (false, _) => ("removed", "added"),
        }
    }

    /// The text of a thing and its best candidate of a class with the similarity.
    pub(crate) fn head(&self, class: usize) -> Option<String> {
        let best = self.best[class].as_ref()?;
        let (word, other) = self.words(class);
        let place = ["in the same place", "at a different place", "of the same name or place"][class];
        Some(format!(
            "the {word} {} (\"{}\" line {}, {} tokens) is {} % similar to the {other} {} (\"{}\" line {}, {} tokens, {place})",
            self.label,
            self.at.0,
            self.at.1,
            self.tokens,
            self.percent(class)?,
            best.label,
            best.at.0,
            best.at.1,
            best.tokens,
        ))
    }
}

/// The state of a warning.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WarningState {
    /// No confirmation names the warning.
    Open,
    /// A confirmation `unlike` of the statement names the warning, with its reason.
    Confirmed(String),
}

/// A warning of the similarity: a whole thing that a statement adds or removes, and the thing
/// at a different place that it is similar to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Warning {
    /// The statement that adds or removes the thing.
    pub stmt: usize,
    /// The intent line of the statement.
    pub line: usize,
    /// True for an added thing.
    pub added: bool,
    /// Descriptions of the two items in the comparison.
    words: (&'static str, &'static str),
    /// True for a run of code that one statement removes and a different one writes again;
    /// false for a whole item or file.
    pub run: bool,
    /// The statement that removes the run of a run warning; `None` for a whole thing.
    pub remover: Option<usize>,
    /// The kind and name of the thing (`fn g`), or the short code of a run.
    pub thing: String,
    /// The file and the first line (from 1) of the thing.
    pub at: (String, usize),
    /// The kind and name of the compared thing, or the short code of a run.
    pub other: String,
    /// The file and the first line (from 1) of the compared thing.
    pub other_at: (String, usize),
    /// The similarity in percent: 100 for code that one statement removes and a different one
    /// writes again.
    pub percent: usize,
    /// The words that a confirmation uses to name the compared thing (`fn h`, `file P`, or
    /// `{ CODE }`).
    pub name: String,
    pub state: WarningState,
    /// The full text of the answer.
    pub text: String,
    /// The elements that the measure lists as possibly moved under the pair of statements of
    /// the warning (`old FILE:LINE = new FILE:LINE: CODE`). The warning covers them: the
    /// measure does not list them, and an open warning prints them under its answer.
    pub moved: Vec<String>,
    /// The pairs of the old and the new element of each line of [`Warning::moved`].
    pub(crate) small: Vec<(crate::pairs::At, crate::pairs::At)>,
    /// For a run: the byte range of the run in the old file and in the new file.
    pub(crate) bytes: Option<((usize, usize), (usize, usize))>,
}

/// One warning before its confirmation: the warning, and the code of the compared thing.
struct Raw {
    warning: Warning,
    code: String,
    /// For a whole thing: its file and its first and last line on its side.
    lines: Option<(String, usize, usize)>,
}

/// The warnings of a file and the `UNLIKE:` answers of the confirmations that name no warning.
#[derive(Default)]
pub(crate) struct Warned {
    pub(crate) warnings: Vec<Warning>,
    pub(crate) wrong: BTreeMap<usize, Vec<String>>,
}

impl Warning {
    /// The line of the answer under its statement.
    #[must_use]
    pub fn answer(&self) -> String {
        match &self.state {
            WarningState::Open => format!("warning: similar: {}", self.text),
            WarningState::Confirmed(reason) => format!("warning: similar (confirmed: {reason:?}): {}", self.text),
        }
    }

    /// True for a warning with no confirmation.
    #[must_use]
    pub fn open(&self) -> bool {
        self.state == WarningState::Open
    }

    /// The line of the warning in the review view: its state, the pair, the place of the
    /// compared thing, and the share. A confirmed warning gives its reason.
    #[must_use]
    pub fn view_line(&self) -> String {
        let state = match &self.state {
            WarningState::Open => "warning (open)".to_string(),
            WarningState::Confirmed(reason) => format!("warning (confirmed: {reason:?})"),
        };
        let (word, other) = self.words;
        let side = if self.added { "old" } else { "new" };
        if self.run {
            return format!(
                "{state}: the code `{}` at {}:{} is {} % similar to the code that statement {} removes at old {}:{}",
                self.thing,
                self.at.0,
                self.at.1,
                self.percent,
                self.remover.unwrap_or_default(),
                self.other_at.0,
                self.other_at.1
            );
        }
        format!(
            "{state}: the {word} {} is {} % similar to the {other} {} at {side} {}:{}",
            self.thing, self.percent, self.other, self.other_at.0, self.other_at.1
        )
    }
}

impl StmtTokens<'_> {
    /// The warnings of the file and the answers of the confirmations that name no warning.
    pub(crate) fn warned(&self, sides: &Sides) -> Warned {
        let entries = Parser::parse(self.text, self.lang());
        let mut stmts = Vec::new();
        Entry::stmts(&entries, &mut stmts);
        let lines: BTreeMap<usize, usize> = stmts.iter().map(|stmt| (stmt.id, stmt.line)).collect();
        let things = self.similar_warned(sides);
        let added: Vec<&Similar> = things.iter().filter(|thing| thing.added).collect();
        // An item of an added or a removed file gets no warning when its file has one.
        let files: BTreeSet<(bool, String)> = (things.iter())
            .filter(|thing| thing.el.1 == usize::MAX)
            .filter_map(|thing| {
                self.raw(thing, (&added, &BTreeSet::new()), &lines)
                    .map(|_| (thing.added, thing.el.0.clone()))
            })
            .collect();
        let mut raws: Vec<Raw> = things.iter().filter_map(|thing| self.raw(thing, (&added, &files), &lines)).collect();
        // A run inside an added whole thing with a warning of the same statement gets no second
        // warning: that warning covers the elements of the run.
        let moved = Notes::of(self.pairs, (&entries, self.text)).possibly_moved();
        let moved: Vec<Raw> = moved
            .into_iter()
            .filter_map(|run| match raws.iter_mut().find(|raw| raw.holds(&run)) {
                Some(raw) => {
                    raw.warning.small.extend(run.small);
                    None
                }
                None => Some(Raw::moved(run)),
            })
            .collect();
        raws.extend(moved);
        for raw in &mut raws {
            raw.warning.moved = raw.warning.small.iter().map(|pair| self.pairs.note(pair)).collect();
        }
        Warned::confirm(&raws, &stmts)
    }

    /// The warning of a whole thing in the scope, or `None`. An item of a file of `files` (by
    /// its side, true for added, and its path) gets no warning.
    fn raw(&self, thing: &Similar, (added, files): (&[&Similar], &BTreeSet<(bool, String)>), lines: &BTreeMap<usize, usize>) -> Option<Raw> {
        let (class, percent, best) = thing.apart().filter(|(_, percent, _)| *percent > crate::convert::SIMILAR_PERCENT)?;
        let refused = thing.refused(crate::similar::RULE).is_some();
        let twin = !thing.added
            && added
                .iter()
                .any(|that| that.el == best.el && that.apart().is_some_and(|(_, _, other)| other.el == thing.el));
        let in_file = thing.el.1 != usize::MAX && files.contains(&(thing.added, thing.el.0.clone()));
        (thing.warned_kind() && !refused && !twin && !in_file).then_some(())?;
        let name = if best.el.1 == usize::MAX {
            Unlike::file_name(&best.el.0)
        } else {
            Unlike::item_name(&best.label)
        };
        let code = self.code_of(thing.added, &best.el).unwrap_or_default();
        let span = match self.el_of(!thing.added, &thing.el) {
            Some(el) => (
                thing.el.0.clone(),
                thing.at.1,
                self.line_of(!thing.added, &(thing.el.0.clone(), el.hi - 1)).1,
            ),
            None => (thing.el.0.clone(), 1, usize::MAX),
        };
        let text = format!(
            "{}: state the move, the copy with its edits, or the rename; or confirm at the statement that it is {}: `unlike {name}: \"reason\"`",
            thing.head(class)?,
            if thing.added { "new" } else { "really removed" }
        );
        Some(Raw {
            warning: Warning {
                stmt: thing.stmt,
                line: lines.get(&thing.stmt).copied().unwrap_or_default(),
                added: thing.added,
                words: thing.words(class),
                run: false,
                remover: None,
                thing: thing.label.clone(),
                at: thing.at.clone(),
                other: best.label.clone(),
                other_at: best.at.clone(),
                percent,
                name,
                state: WarningState::Open,
                text,
                moved: Vec::new(),
                small: Vec::new(),
                bytes: None,
            },
            code,
            lines: Some(span),
        })
    }
}

impl Raw {
    /// True when the warning is of an added whole thing of the writer of a run, and the thing
    /// holds the new place of the run.
    fn holds(&self, run: &crate::noteruns::Moved) -> bool {
        let inside = |(file, first, last): &(String, usize, usize)| *file == run.new.0 && (*first..=*last).contains(&run.new.1);
        self.warning.added && self.warning.stmt == run.writer && self.lines.as_ref().is_some_and(inside)
    }

    /// The warning of a run of old code that one statement removes and a different statement
    /// writes again.
    fn moved(moved: crate::noteruns::Moved) -> Raw {
        let (remover, line) = moved.remover;
        let name = Unlike::run_name(&moved.code, moved.lang);
        let text = format!(
            "statement {remover} (intent line {line}) removes `{}` ({} tokens) at old {}:{}, and this statement writes it again at {}:{}: 100 % similar, the code possibly moved; say `move` (or an `add` with a hole `$a` and an inner `move {{ … }} to $a`), or confirm that it is new: `unlike {name}: \"reason\"`",
            moved.shown, moved.tokens, moved.old.0, moved.old.1, moved.new.0, moved.new.1
        );
        Raw {
            warning: Warning {
                stmt: moved.writer,
                line: 0,
                added: true,
                words: ("added", "removed"),
                run: true,
                remover: Some(remover),
                thing: moved.shown.clone(),
                at: moved.new,
                other: moved.shown,
                other_at: moved.old,
                percent: 100,
                name,
                state: WarningState::Open,
                text,
                moved: Vec::new(),
                small: moved.small,
                bytes: Some(moved.bytes),
            },
            code: moved.code,
            lines: None,
        }
    }
}

impl Warned {
    /// The warnings with the state that the confirmations of their statements give, and an
    /// `UNLIKE:` answer for each confirmation that names no warning of its statement.
    fn confirm(raws: &[Raw], stmts: &[&Stmt]) -> Warned {
        let unlikes: BTreeMap<usize, &[Unlike]> = stmts.iter().map(|stmt| (stmt.id, stmt.unlike.as_slice())).collect();
        let lines: BTreeMap<usize, usize> = stmts.iter().map(|stmt| (stmt.id, stmt.line)).collect();
        let names = |raw: &Raw, unlike: &Unlike| unlike.names(&raw.warning.name, &raw.code) || unlike.names(&raw.warning.other, &raw.code);
        let warnings = raws.iter().map(|raw| {
            let of = unlikes.get(&raw.warning.stmt).copied().unwrap_or_default();
            let state = of
                .iter()
                .find(|unlike| names(raw, unlike))
                .map_or(WarningState::Open, |unlike| WarningState::Confirmed(unlike.reason.clone()));
            Warning {
                state,
                line: lines.get(&raw.warning.stmt).copied().unwrap_or(raw.warning.line),
                ..raw.warning.clone()
            }
        });
        let wrong = unlikes.iter().flat_map(|(stmt, of)| {
            of.iter()
                .filter(|unlike| !raws.iter().any(|raw| raw.warning.stmt == *stmt && names(raw, unlike)))
                .map(|unlike| {
                    (
                        *stmt,
                        format!(
                            "UNLIKE: the confirmation `unlike {}` (intent line {}) names no warning of this statement: a confirmation answers a warning `similar:` of its statement; remove it, or name the thing of the warning",
                            unlike.thing, unlike.line
                        ),
                    )
                })
        });
        Warned {
            warnings: warnings.collect(),
            wrong: wrong.fold(BTreeMap::new(), |mut map: BTreeMap<usize, Vec<String>>, (stmt, line)| {
                map.entry(stmt).or_default().push(line);
                map
            }),
        }
    }
}
