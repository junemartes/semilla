//! The warnings of the similarity (see "The warnings of the similarity" in `README.md`).
//!
//! - A whole item or file that a statement adds or removes and that is more than
//!   [`crate::convert::SIMILAR_PERCENT`] similar by [`SCOPE_MEASURE`] to a thing at a different
//!   place (a thing that the file removes or adds, or the node with the same name) gets a
//!   warning, when its kind is in [`SCOPE_KINDS`]. A removed thing whose best candidate is an
//!   added thing with a warning for this pair gets no second warning.
//! - A run of old code that one statement removes and a different statement writes again (the
//!   code possibly moved) gets a warning with the share 100 %, when the writer has no warning
//!   of a whole thing.
//! - A warning does not refuse the file. The writer states what happened (`move`, `copy`,
//!   `replace`, `rename`), or confirms at the statement that the thing is new with `unlike
//!   THING: "reason"`. A confirmation that names no warning of its statement refuses the file
//!   (`UNLIKE:`). With [`crate::coarse::Forms::Deny`], each open warning refuses the file.

use std::collections::BTreeMap;

use semilla_syntax::rs::SyntaxKind;

use crate::intent::{Entry, Parser, Stmt, Unlike};
use crate::mapcount::Sides;
use crate::notes::Notes;
use crate::similar::{Measure, Similar};
use crate::stmttokens::StmtTokens;

/// The measure of the scope of the warnings.
pub(crate) const SCOPE_MEASURE: Measure = Measure::Unnamed;

/// The kinds of whole items that get a warning; a whole file gets one too.
pub(crate) const SCOPE_KINDS: [SyntaxKind; 6] = [
    SyntaxKind::FN,
    SyntaxKind::STRUCT,
    SyntaxKind::ENUM,
    SyntaxKind::TRAIT,
    SyntaxKind::IMPL,
    SyntaxKind::UNION,
];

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
    /// True for a run of code that one statement removes and a different one writes again;
    /// false for a whole item or file.
    pub run: bool,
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
}

/// One warning before its confirmation: the warning, and the code of the compared thing.
struct Raw {
    warning: Warning,
    code: String,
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
}

impl StmtTokens<'_> {
    /// The warnings of the file and the answers of the confirmations that name no warning.
    pub(crate) fn warned(&self, sides: &Sides) -> Warned {
        let entries = Parser::parse(self.text);
        let mut stmts = Vec::new();
        Entry::stmts(&entries, &mut stmts);
        let lines: BTreeMap<usize, usize> = stmts.iter().map(|stmt| (stmt.id, stmt.line)).collect();
        let things = self.similar_warned(sides, SCOPE_MEASURE);
        let added: Vec<&Similar> = things.iter().filter(|thing| thing.added).collect();
        let mut raws: Vec<Raw> = things.iter().filter_map(|thing| self.raw(thing, &added, &lines)).collect();
        // A statement with a warning of a whole thing gets no second warning for a run of it.
        let moved = Notes::of(self.pairs, (&entries, self.text)).possibly_moved().into_iter();
        let moved: Vec<Raw> = moved
            .filter(|run| !raws.iter().any(|raw| raw.warning.stmt == run.writer))
            .map(Raw::moved)
            .collect();
        raws.extend(moved);
        Warned::confirm(&raws, &stmts)
    }

    /// The warning of a whole thing in the scope, or `None`.
    fn raw(&self, thing: &Similar, added: &[&Similar], lines: &BTreeMap<usize, usize>) -> Option<Raw> {
        let (class, percent, best) = thing.apart().filter(|(_, percent, _)| *percent > crate::convert::SIMILAR_PERCENT)?;
        let refused = thing.refused(crate::similar::RULE).is_some();
        let twin = !thing.added
            && added
                .iter()
                .any(|that| that.el == best.el && that.apart().is_some_and(|(_, _, other)| other.el == thing.el));
        (thing.warned_kind() && !refused && !twin).then_some(())?;
        let name = if best.el.1 == usize::MAX {
            format!("file {}", best.el.0)
        } else {
            best.label.clone()
        };
        let code = self.code_of(thing.added, &best.el).unwrap_or_default();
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
                run: false,
                thing: thing.label.clone(),
                at: thing.at.clone(),
                other: best.label.clone(),
                other_at: best.at.clone(),
                percent,
                name,
                state: WarningState::Open,
                text,
            },
            code,
        })
    }
}

impl Raw {
    /// The warning of a run of old code that one statement removes and a different statement
    /// writes again.
    fn moved(moved: crate::noteruns::Moved) -> Raw {
        let (remover, line) = moved.remover;
        let start: Vec<&str> = moved.code.split(' ').take(6).collect();
        let name = format!("{{ {} }}", start.join(" "));
        let text = format!(
            "statement {remover} (intent line {line}) removes `{}` ({} tokens) at old {}:{}, and this statement writes it again at {}:{}: 100 % similar, the code possibly moved; say `move` (or an `add` with a hole `$a` and an inner `move {{ … }} to $a`), or confirm that it is new: `unlike {name}: \"reason\"`",
            moved.shown, moved.tokens, moved.old.0, moved.old.1, moved.new.0, moved.new.1
        );
        Raw {
            warning: Warning {
                stmt: moved.writer,
                line: 0,
                added: true,
                run: true,
                thing: moved.shown.clone(),
                at: moved.new,
                other: moved.shown,
                other_at: moved.old,
                percent: 100,
                name,
                state: WarningState::Open,
                text,
            },
            code: moved.code,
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
