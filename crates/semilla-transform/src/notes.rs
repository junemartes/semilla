//! The quality notes of an accepted intent file: what a reviewer of the file does not see.
//!
//! A note never changes the result of a check. Each rule is a definition on the two trees, the
//! token map, and the statements (see "Part 39" in `README.md`):
//! 1. a statement that changes no unit of the two trees;
//! 2. a comment that a statement removes and a different statement writes again;
//! 3. a `replace` or a `rewrite` whose new side writes a run of its old side again;
//! 4. a run of old code that one statement removes and a different statement writes again (a
//!    warning of the check, see [`crate::warnings`]);
//! 5. a new name under a `…` that the intent file does not name;
//! 6. three or more statements of one step with one shape;
//! 7. a step text that repeats or is short for its size;
//! 8. a `rename a => b` where the old tree has an item `b` and the new tree still has an item
//!    `a`: a use of `a` becomes a use of a different item;
//! 9. a step with more than three statements and a part in no substep, or three texts, one in the
//!    other, around the same statements.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use crate::intent::{Entry, Op, Stmt};
use crate::pairs::Pairs;
use crate::trace::{Carry, Prov};

/// The rule of a note.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum NoteRule {
    /// The statement changes no unit of the two trees.
    NoEffect,
    /// A removed comment is in the new tree, written by a statement.
    MovedComment,
    /// The new side of an edit writes a run of its old side again.
    Pasted,
    /// A `…` covers a new name that the file does not name.
    HiddenName,
    /// Three or more statements of one step have one shape.
    OneShape,
    /// A step text repeats or is short for its size.
    StepText,
    /// A part of a long step has no text of its own, or one part has three texts.
    PartText,
    /// A data edit has a possible shared form, a named key or a large body.
    DataEdit,
    /// A `rename` to the name of an item of the old tree, while the old name stays defined.
    NoRename,
}

/// A quality note of an accepted intent file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    pub rule: NoteRule,
    /// The statement of the note; `None` for a note on a step.
    pub statement: Option<usize>,
    /// The line of the intent file.
    pub line: usize,
    /// The rule in one sentence, with the better form when the rule has one.
    pub text: String,
    /// The better forms that the check accepts, each at the byte range of a statement:
    /// `refine` writes them. Only `refine` makes the trials that give them.
    pub(crate) forms: Vec<crate::convert::Form>,
    /// The forms of the note that the check tries together; the note gets them as `forms`
    /// when the check accepts them all.
    pub(crate) trial: Vec<crate::convert::Form>,
}

/// A file and a token (or comment unit) index of one side.
pub(crate) type Spot = (String, usize);

/// What each statement does to the two trees, read from the token map.
#[derive(Default)]
pub(crate) struct Effects {
    /// The new tokens that each statement writes, by file, in the order of the file.
    pub(crate) made: BTreeMap<usize, BTreeMap<String, Vec<usize>>>,
    /// The old tokens that each statement removes, by file, in the order of the file.
    pub(crate) removed: BTreeMap<usize, BTreeMap<String, Vec<usize>>>,
    /// The new comment units that each statement writes.
    pub(crate) made_units: BTreeMap<usize, Vec<Spot>>,
    /// The old comment units that each statement removes.
    pub(crate) removed_units: BTreeMap<usize, Vec<Spot>>,
    /// The statements that carry old code to a new place or a new path, and the statements that
    /// write a part of a token whose other part stays (a `text` in a string).
    pub(crate) carried: BTreeSet<usize>,
}

/// One statement of the file, with its step.
pub(crate) struct Stated<'a> {
    pub(crate) stmt: &'a Stmt,
    pub(crate) step: usize,
    /// The statement that holds it.
    pub(crate) outer: Option<usize>,
    /// False when the statement is in a `file` block of files that are no source files.
    pub(crate) source: bool,
}

/// The place of an entry: its step, the statement that holds it, and whether its files are source
/// files.
#[derive(Clone, Copy)]
struct Within {
    step: Option<usize>,
    outer: Option<usize>,
    source: bool,
}

/// The input of the rules.
pub(crate) struct Notes<'a> {
    pub(crate) pairs: &'a Pairs,
    pub(crate) text: &'a str,
    pub(crate) effects: Effects,
    pub(crate) stmts: BTreeMap<usize, Stated<'a>>,
    /// The text of each step, in the order of the file.
    pub(crate) steps: Vec<String>,
    /// The step around each step, by the same index. A step with one is a substep.
    pub(crate) outer_steps: Vec<Option<usize>>,
    /// The line of each step in the intent file.
    pub(crate) step_lines: Vec<usize>,
}

impl Effects {
    fn of(pairs: &Pairs) -> Effects {
        let map = &pairs.map;
        let made = map
            .toks
            .iter()
            .flat_map(|(file, (toks, _))| Effects::made_at(toks).map(move |(s, i)| (s, file, i)));
        let made_units = map
            .toks
            .iter()
            .flat_map(|(file, (_, units))| Effects::made_at(units).map(move |(s, i)| (s, file, i)));
        let removed = map
            .deleters
            .iter()
            .flat_map(|(file, (toks, _))| Effects::gone_at(toks).map(move |(s, i)| (s, file, i)));
        let removed_units = map
            .deleters
            .iter()
            .flat_map(|(file, (_, units))| Effects::gone_at(units).map(move |(s, i)| (s, file, i)));
        let carriers = map
            .toks
            .values()
            .flat_map(|(toks, units)| toks.iter().chain(units))
            .filter_map(|prov| match prov {
                Prov::Old {
                    carry: Carry::Move(stmt) | Carry::Copy(stmt),
                    ..
                } => Some(*stmt),
                _ => None,
            });
        // A pair that a hole or a move takes to a new place names its statements.
        let held = (pairs.records.iter())
            .filter(|record| matches!(record.kind, crate::pairs::Kind::Moved | crate::pairs::Kind::Copied) && record.with_file.is_none())
            .flat_map(|record| record.stmts.iter());
        let joined = map.free.values().flat_map(|free| free.joined.iter().map(|(_, _, stmt)| stmt));
        let files = (pairs.file_moves.values()).chain(map.file_stmts.values()).chain(held).chain(joined);
        Effects {
            made: Effects::by_file(made),
            removed: Effects::by_file(removed),
            made_units: Effects::spots(made_units),
            removed_units: Effects::spots(removed_units),
            carried: carriers.chain(files.copied()).collect(),
        }
    }

    /// The statement and the index of each unit that a statement writes.
    fn made_at(provs: &[Prov]) -> impl Iterator<Item = (usize, usize)> + '_ {
        provs.iter().enumerate().filter_map(|(i, prov)| match prov {
            Prov::Made(stmt) if *stmt > 0 => Some((*stmt, i)),
            _ => None,
        })
    }

    /// The statement and the index of each unit that a statement removes.
    fn gone_at(deleters: &[Option<usize>]) -> impl Iterator<Item = (usize, usize)> + '_ {
        deleters
            .iter()
            .enumerate()
            .filter_map(|(i, stmt)| stmt.filter(|stmt| *stmt > 0).map(|stmt| (stmt, i)))
    }

    fn by_file<'f>(all: impl Iterator<Item = (usize, &'f String, usize)>) -> BTreeMap<usize, BTreeMap<String, Vec<usize>>> {
        all.fold(
            BTreeMap::new(),
            |mut out: BTreeMap<usize, BTreeMap<String, Vec<usize>>>, (stmt, file, i)| {
                out.entry(stmt).or_default().entry(file.clone()).or_default().push(i);
                out
            },
        )
    }

    fn spots<'f>(all: impl Iterator<Item = (usize, &'f String, usize)>) -> BTreeMap<usize, Vec<Spot>> {
        all.fold(BTreeMap::new(), |mut out: BTreeMap<usize, Vec<Spot>>, (stmt, file, i)| {
            out.entry(stmt).or_default().push((file.clone(), i));
            out
        })
    }

    /// True when a unit of the two trees names the statement.
    fn touches(&self, stmt: usize) -> bool {
        self.made.contains_key(&stmt)
            || self.removed.contains_key(&stmt)
            || self.made_units.contains_key(&stmt)
            || self.removed_units.contains_key(&stmt)
            || self.carried.contains(&stmt)
    }
}

impl<'a> Notes<'a> {
    pub(crate) fn of(pairs: &'a Pairs, (entries, text): (&'a [Entry], &'a str)) -> Notes<'a> {
        let mut notes = Notes {
            pairs,
            text,
            effects: Effects::of(pairs),
            stmts: BTreeMap::new(),
            steps: Vec::new(),
            outer_steps: Vec::new(),
            step_lines: Vec::new(),
        };
        let within = Within {
            step: None,
            outer: None,
            source: true,
        };
        for entry in entries {
            notes.walk(entry, within);
        }
        notes
    }

    fn walk(&mut self, entry: &'a Entry, within: Within) {
        let (body, within) = match entry {
            Entry::Step { text, line, body } => {
                self.steps.push(text.clone());
                self.outer_steps.push(within.step);
                self.step_lines.push(*line);
                let step = Some(self.steps.len() - 1);
                (body.as_slice(), Within { step, ..within })
            }
            Entry::Files { paths, body, .. } => {
                let source = paths.iter().any(|path| semilla_syntax::lang::Lang::of_path(path).is_some());
                (body.as_slice(), Within { source, ..within })
            }
            Entry::Bind { body, .. } | Entry::In { body, .. } => (body.as_slice(), within),
            Entry::Stmt(stmt) => {
                let stated = Stated {
                    stmt,
                    step: within.step.unwrap_or(usize::MAX),
                    outer: within.outer,
                    source: within.source,
                };
                self.stmts.insert(stmt.id, stated);
                (
                    stmt.op.inner(),
                    Within {
                        outer: Some(stmt.id),
                        ..within
                    },
                )
            }
            Entry::Error { .. } => return,
        };
        for entry in body {
            self.walk(entry, within);
        }
    }

    /// Each note of the file, in the order of the intent lines.
    pub(crate) fn all(&self, trees: (&crate::Files, &crate::Files)) -> Vec<Note> {
        let mut notes: Vec<Note> = [
            self.no_effect(),
            self.moved_comments(),
            self.pasted(),
            self.hidden_names(),
            self.one_shape(),
            self.step_texts(),
            self.part_texts(),
            self.data_notes(trees),
            self.transfer_notes(trees),
            self.scope_notes(trees),
            self.no_renames(),
        ]
        .into_iter()
        .flatten()
        .collect();
        notes.sort_by_key(|note| (note.line, note.rule, note.statement));
        notes
    }

    /// The text of a statement in the intent file.
    pub(crate) fn stmt_text(&self, stmt: usize) -> &str {
        self.stmts
            .get(&stmt)
            .and_then(|stated| self.text.get(stated.stmt.span.0..stated.stmt.span.1))
            .unwrap_or_default()
    }

    /// A note on a statement.
    pub(crate) fn note(&self, rule: NoteRule, stmt: usize, text: String) -> Note {
        Note {
            rule,
            statement: Some(stmt),
            line: self.stmts.get(&stmt).map_or(0, |stated| stated.stmt.line),
            text,
            forms: Vec::new(),
            trial: Vec::new(),
        }
    }

    /// A file and a line of one side (`true`: old) for a token or a comment unit.
    pub(crate) fn place(&self, old: bool, (file, i): (&str, usize), comment: bool) -> String {
        let src = if old {
            self.pairs.map.old.get(file)
        } else {
            self.pairs.map.new.get(file)
        };
        let byte = src.map_or(0, |src| {
            if comment {
                src.tokens.comment_units().get(i).map_or(0, |unit| unit.0)
            } else {
                src.tokens.toks.get(i).map_or(0, |tok| tok.start)
            }
        });
        let line = src.map_or(0, |src| src.tokens.line(byte));
        format!("{}{file}:{line}", if old { "old " } else { "" })
    }

    /// Rule 1: a statement of source code (no file statement, not in a `file` block of other files)
    /// that no unit of the two trees names, and no inner statement of it. An edit inside code of
    /// a different statement still names its own statement in the token map (a token that it
    /// writes, removes, or carries), so it is not this case. Two cases have no unit of their own
    /// and are left out: a `text` (a token whose parts two `text` statements change names one of
    /// them), and an inner statement (it changes the code that its outer statement carries).
    fn no_effect(&self) -> Vec<Note> {
        let code = |op: &Op| {
            !matches!(
                op,
                Op::ChangeFile(_)
                    | Op::BulkText { .. }
                    | Op::FileText { .. }
                    | Op::TomlKey { .. }
                    | Op::ModeFile(_)
                    | Op::MoveFolder { .. }
                    | Op::MoveFile { .. }
                    | Op::AddFile { .. }
                    | Op::RemoveFile(_)
                    | Op::Text { .. }
            )
        };
        (self.stmts.iter())
            .filter(|(id, stated)| stated.source && stated.outer.is_none() && code(&stated.stmt.op) && !self.effects.touches(**id) && !self.inner_touches(**id))
            .map(|(id, _)| {
                let text = "the statement changes no token and no comment of the two trees: no line of the review view is its own; remove it, or say the edit where it happens".to_string();
                self.note(NoteRule::NoEffect, *id, text)
            })
            .collect()
    }

    /// True when a statement inside `stmt` changes a unit: the outer statement then stands
    /// for that change.
    fn inner_touches(&self, stmt: usize) -> bool {
        (self.stmts.iter()).any(|(id, stated)| stated.outer == Some(stmt) && (self.effects.touches(*id) || self.inner_touches(*id)))
    }
}

impl Note {
    /// The line of `refine` for a note whose better form it writes.
    pub(crate) fn refine_line(&self) -> String {
        format!("refine: the better form of a note ({}, intent line {})", self.rule.name(), self.line)
    }
}

impl std::str::FromStr for NoteRule {
    type Err = String;

    /// The rule with this name in the text of a note.
    fn from_str(name: &str) -> Result<NoteRule, String> {
        let known = || NoteRule::ALL.map(NoteRule::name).join("`, `");
        let rule = NoteRule::ALL.into_iter().find(|rule| rule.name() == name);
        rule.ok_or_else(|| format!("`{name}` is no rule of the quality notes: write one of `{}`", known()))
    }
}

impl NoteRule {
    const ALL: [NoteRule; 9] = [
        NoteRule::NoEffect,
        NoteRule::MovedComment,
        NoteRule::Pasted,
        NoteRule::HiddenName,
        NoteRule::OneShape,
        NoteRule::StepText,
        NoteRule::PartText,
        NoteRule::DataEdit,
        NoteRule::NoRename,
    ];

    /// The name of the rule in the text of a note.
    fn name(self) -> &'static str {
        match self {
            NoteRule::NoEffect => "no effect",
            NoteRule::MovedComment => "moved comment",
            NoteRule::Pasted => "pasted code",
            NoteRule::HiddenName => "hidden name",
            NoteRule::OneShape => "one shape",
            NoteRule::DataEdit => "data edit",
            NoteRule::StepText => "step text",
            NoteRule::PartText => "part text",
            NoteRule::NoRename => "no rename",
        }
    }
}

impl fmt::Display for Note {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = self.rule.name();
        match self.statement {
            Some(stmt) => write!(f, "note: {name}: statement {stmt} (intent line {}): {}", self.line, self.text),
            None => write!(f, "note: {name}: step at intent line {}: {}", self.line, self.text),
        }
    }
}

/// The notes of a check, for the output of the commands.
pub(crate) struct NoteBlock<'a>(pub(crate) &'a [Note]);

impl NoteBlock<'_> {
    /// The block that follows the measure: a head line and one line for each note.
    pub(crate) fn text(&self) -> String {
        let head = format!("quality notes: {} (a note does not change the result)\n", self.0.len());
        let lines = self.0.iter().fold(String::new(), |mut out, note| {
            out.push_str("  ");
            out.push_str(&note.to_string());
            out.push('\n');
            out
        });
        if self.0.is_empty() { String::new() } else { head + &lines }
    }

    /// The result line with the count of the notes at its end, when the count is above 0.
    pub(crate) fn result_line(&self, line: &str) -> String {
        match self.0.len() {
            0 => line.to_string(),
            1 => format!("{line}; 1 quality note"),
            count => format!("{line}; {count} quality notes"),
        }
    }
}
