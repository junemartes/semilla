//! The pairs of an accepted intent file as data: one value for each unit of the mapping, with
//! its kind, its statements, and its old and new places. The text of the command `pairs` is
//! printed from this list (see `pairtext.rs`), so the two cannot differ.

use std::collections::BTreeMap;

use crate::intent::Entry;
use crate::pairs::{At, Kind, Pairs, Record};

/// One statement of the intent file, as a pair names it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Statement {
    /// The number of the statement in the file, from 1. The number 0 is a unit that no
    /// statement writes, removes, or carries: it has no line, no kind, and no text.
    pub number: usize,
    /// The line of the statement in the intent file.
    pub line: usize,
    /// The kind of the statement: its first word (`rewrite`, `move`, `add`, …).
    pub kind: String,
    /// The sentence of the step of the statement.
    pub step: String,
    /// The text of the statement as the file writes it.
    pub text: String,
}

/// One place of a side of a pair: an element of a file of one tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    /// The path of the file, relative to the root of the tree.
    pub file: String,
    /// The byte range of the element in the text of the file, with its comments.
    pub bytes: (usize, usize),
    /// The line of the first token and the line of the last token, from 1.
    pub lines: (usize, usize),
    /// The labels of the named ancestors of the element and its own label (`impl A > fn b`).
    pub path: String,
    /// The label of the element (`fn b`, or the kind word and the first tokens).
    pub label: String,
    /// The index of the element in its file, and the index of its parent element.
    pub element: usize,
    pub parent: Option<usize>,
}

/// One unit of the mapping.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pair {
    pub kind: Kind,
    /// For a moved or a copied pair: true when its tokens also change.
    pub changed: bool,
    /// For a changed pair: true when tokens outside its child elements change.
    pub own: bool,
    /// For a moved pair whose file only gets a new path: the number of the statement
    /// `file "A" => "B"` or `folder "A" => "B"` that moves the file.
    pub with_file: Option<usize>,
    /// True when the pair has a removed element and an added element with equal tokens under
    /// two parents, below the limit of a pair across parents.
    pub small: bool,
    /// The count of the ancestors of the first new element (0 for a pair with no new side).
    pub depth: usize,
    /// The statements that write, remove, or carry a token of the pair, by number.
    pub statements: Vec<Statement>,
    pub old: Vec<Place>,
    pub new: Vec<Place>,
}

/// The statements of an intent file by number.
pub(crate) struct Frame<'a> {
    pub(crate) entries: &'a [Entry],
    pub(crate) text: &'a str,
}

impl Frame<'_> {
    /// Each statement of the file with its step sentence, by number.
    fn statements(&self) -> BTreeMap<usize, Statement> {
        let mut out = BTreeMap::new();
        self.entries.iter().for_each(|entry| self.walk(entry, "", &mut out));
        out
    }

    fn walk(&self, entry: &Entry, step: &str, out: &mut BTreeMap<usize, Statement>) {
        let (step, body) = match entry {
            Entry::Step { text, body } => (text.as_str(), body.as_slice()),
            Entry::Files { body, .. } | Entry::In { body, .. } => (step, body.as_slice()),
            Entry::Stmt(stmt) => {
                out.insert(
                    stmt.id,
                    Statement {
                        number: stmt.id,
                        line: stmt.line,
                        kind: stmt.word.clone(),
                        step: step.to_string(),
                        text: self.text.get(stmt.span.0..stmt.span.1).unwrap_or_default().to_string(),
                    },
                );
                (step, stmt.op.inner())
            }
            Entry::Error { .. } => return,
        };
        for inner in body {
            self.walk(inner, step, out);
        }
    }
}

impl Pairs {
    /// The list of the pairs, in the order of the trees, with the statements of `frame`.
    pub(crate) fn list(&self, frame: &Frame) -> Vec<Pair> {
        let statements = frame.statements();
        self.records.iter().map(|record| self.pair(record, &statements)).collect()
    }

    fn pair(&self, record: &Record, statements: &BTreeMap<usize, Statement>) -> Pair {
        let depth = record.new.first().map_or(0, |(file, n)| {
            std::iter::successors(self.new_els[file].list[*n].parent, |p| self.new_els[file].list[*p].parent).count()
        });
        Pair {
            kind: record.kind,
            changed: record.changed,
            own: record.own,
            with_file: record.with_file,
            small: self.small.iter().any(|(old, new)| record.old.contains(old) || record.new.contains(new)),
            depth,
            statements: record
                .stmts
                .iter()
                .map(|number| {
                    statements.get(number).cloned().unwrap_or(Statement {
                        number: *number,
                        ..Statement::default()
                    })
                })
                .collect(),
            old: record.old.iter().map(|at| self.place(at, true)).collect(),
            new: record.new.iter().map(|at| self.place(at, false)).collect(),
        }
    }

    /// The place of one element of a side.
    pub(crate) fn place(&self, (file, i): &At, old: bool) -> Place {
        let (els, src) = if old {
            (&self.old_els[file], &self.map.old[file])
        } else {
            (&self.new_els[file], &self.map.new[file])
        };
        let el = &els.list[*i];
        let toks = &src.tokens.toks;
        let first = toks.get(el.lo).map_or(el.start, |tok| tok.start);
        let last = el.hi.checked_sub(1).and_then(|tok| toks.get(tok)).map_or(first, |tok| tok.start);
        Place {
            file: file.clone(),
            bytes: (el.start, el.end),
            lines: (src.tokens.line(first), src.tokens.line(last)),
            path: els.path(*i),
            label: el.label.clone(),
            element: *i,
            parent: el.parent,
        }
    }
}
