//! The review view of an accepted intent file. The intent file is the frame: its steps, its
//! `file` and `in` scopes as nested headers, and each statement in the order of the file with
//! its full text and its `//` comments. Under each statement the view shows its own edits:
//!
//! - For each unit of the statement (see `viewplan.rs`) that no other unit of it holds: the old
//!   and the new lines that differ, with at most 2 kept lines around each changed line, and
//!   the file and the line numbers. A unit that several statements edit shows one time, under
//!   the first statement, with the list of the statements; each later statement says "see".
//! - A moved or a copied node: `moved OLD -> NEW`, then only the lines that change on the way.
//! - A new or a removed node: its lines in full up to `LIMIT`; old code inside it (a wrap, an
//!   extract, a move with new code around it) is one line "… N lines, moved from …". Above
//!   the limit: its head, its count of lines, the head of each item inside it, and each line
//!   with `unsafe` or `cfg`; a node with no item inside also shows its first `LIMIT` lines.
//! - A `rewrite`, `rename`, `text`, or `comment` with more than 3 units: the first unit in
//!   full, then a list of the other places, with what the holes took and what the statement
//!   wrote at each place when the places differ in it.
//! - A file that is not Rust: its diff hunks.
//! - Flags (see `viewflags.rs`): one line for each, at the statement of its unit.
//!
//! The view starts with a head: the counts of files, of statements by kind, of lines, and
//! the list of flags.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use crate::files::Files;
use crate::intent::{Entry, Op, ScopeName, Stmt};
use crate::pairs::Pairs;
use crate::viewflags::Flags;
use crate::viewplan::Plan;

/// The longest line of the text of a statement before it wraps.
const WIDTH: usize = 100;

/// The pairs, the entries, the text of an accepted intent file, and the two trees.
pub(crate) struct Review<'a> {
    pub(crate) pairs: &'a Pairs,
    pub(crate) entries: &'a [Entry],
    pub(crate) text: &'a str,
    pub(crate) old: &'a Files,
    pub(crate) new: &'a Files,
}

/// The counts of lines of the head.
#[derive(Default)]
pub(crate) struct Counts {
    pub(crate) new: usize,
    pub(crate) removed: usize,
    pub(crate) changed: (usize, usize),
    pub(crate) moved: usize,
    pub(crate) copied: usize,
}

/// The state of the view while it is written.
pub(crate) struct View<'a> {
    pub(crate) review: &'a Review<'a>,
    pub(crate) plan: Plan<'a>,
    pub(crate) flags: Flags<'a>,
    /// The statement under which each shown unit is.
    pub(crate) owner: BTreeMap<usize, usize>,
    pub(crate) out: String,
    pub(crate) counts: Counts,
    pub(crate) flagged: Vec<(usize, String)>,
    pub(crate) files: BTreeSet<String>,
    /// The lines of each file, by side (true for old) and path.
    pub(crate) lines: BTreeMap<(bool, String), Vec<String>>,
    /// The lines that a shown unit holds, by side, file, and line: a unit whose lines are
    /// all shown already is not shown again.
    pub(crate) covered: BTreeSet<(bool, String, usize)>,
    /// The statement, the kind, the file, and the last line of the new or removed node that
    /// the view shows last: a node right after it in its file shows no header of its own.
    pub(crate) last: Option<(usize, crate::pairs::Kind, String, usize)>,
}

impl Review<'_> {
    pub(crate) fn text(&self) -> String {
        let lines = |old: bool, files: &Files| {
            files
                .texts
                .iter()
                .map(move |(path, text)| ((old, path.clone()), text.lines().map(str::to_string).collect()))
                .collect::<Vec<_>>()
        };
        let mut view = View {
            review: self,
            plan: Plan::of(self.pairs),
            flags: Flags::of(self.pairs),
            owner: BTreeMap::new(),
            out: String::new(),
            counts: Counts::default(),
            flagged: Vec::new(),
            files: BTreeSet::new(),
            lines: lines(true, self.old).into_iter().chain(lines(false, self.new)).collect(),
            covered: BTreeSet::new(),
            last: None,
        };
        self.entries.iter().for_each(|entry| view.entry(entry, 0));
        view.head() + &view.out
    }

    /// The line (from 1) of a byte of the intent file.
    fn line_of(&self, byte: usize) -> usize {
        self.text[..byte].matches('\n').count() + 1
    }

    /// The line of an entry in the intent file.
    fn entry_line(entry: &Entry) -> Option<usize> {
        match entry {
            Entry::Files { line, .. } | Entry::In { line, .. } | Entry::Error { line, .. } => Some(*line),
            Entry::Stmt(stmt) => Some(stmt.line),
            Entry::Step { .. } => None,
        }
    }

    /// The text of a statement without its inner statements, the `//` comment lines directly
    /// above it, and the comment at the end of its last line.
    fn stmt_text(&self, stmt: &Stmt) -> Vec<String> {
        let all: Vec<&str> = self.text.lines().collect();
        let first = self.line_of(stmt.span.0);
        let inner_line = stmt.op.inner().iter().filter_map(Review::entry_line).min();
        let mut inner_stmts = Vec::new();
        Entry::stmts(stmt.op.inner(), &mut inner_stmts);
        let end = match (inner_line, inner_stmts.first()) {
            (Some(line), _) if line > first => self.text[..stmt.span.1]
                .match_indices('\n')
                .nth(line - 2)
                .map_or(stmt.span.1, |(at, _)| at),
            (_, Some(inner)) => inner.span.0,
            _ => stmt.span.1,
        };
        let line_end = self.text[end..].find('\n').map_or(self.text.len(), |at| end + at);
        let rest = self.text[end..line_end].trim();
        let tail = if inner_stmts.is_empty() && rest.starts_with("//") { rest } else { "" };
        let body = format!("{} {tail}", self.text[stmt.span.0..end].trim_end());
        let above = (1..first)
            .rev()
            .map_while(|line| all.get(line - 1).map(|text| text.trim()).filter(|text| text.starts_with("//")))
            .collect::<Vec<_>>();
        let lines = above
            .into_iter()
            .rev()
            .map(str::to_string)
            .chain(body.trim_end().lines().map(|line| line.trim().to_string()));
        lines.flat_map(|line| Review::wrap(&line)).collect()
    }

    /// A line cut into lines of at most `WIDTH` characters at spaces.
    fn wrap(line: &str) -> Vec<String> {
        line.split(' ').fold(Vec::new(), |mut lines: Vec<String>, word| {
            match lines.last_mut() {
                Some(last) if last.chars().count() + 1 + word.chars().count() <= WIDTH => {
                    last.push(' ');
                    last.push_str(word);
                }
                _ => lines.push(word.to_string()),
            }
            lines
        })
    }

    /// The text of a scope of an `in` entry.
    fn scope_text(scope: &ScopeName) -> String {
        let own = match scope.kind.as_str() {
            "impl" => format!("impl {{ {} }}", scope.name),
            "file" => format!("file \"{}\"", scope.name),
            kind => format!("{kind} {}", scope.name),
        };
        let within: Vec<String> = scope.within.iter().map(Review::scope_text).collect();
        std::iter::once(own).chain(within).collect::<Vec<_>>().join(" in ")
    }
}

impl View<'_> {
    fn entry(&mut self, entry: &Entry, depth: usize) {
        let pad = "  ".repeat(depth);
        let (head, body) = match entry {
            Entry::Step { text, body } => (format!("\n{pad}step \"{text}\""), body),
            Entry::Files { paths, to, body, .. } => {
                let paths: Vec<String> = paths.iter().map(|path| format!("\"{path}\"")).collect();
                let to = to.as_ref().map_or_else(String::new, |to| format!(" => \"{to}\""));
                (format!("{pad}file {}{to}", paths.join(", ")), body)
            }
            Entry::In { scope, body, .. } => (format!("{pad}in {}", Review::scope_text(scope)), body),
            Entry::Stmt(stmt) => return self.stmt(stmt, depth),
            Entry::Error { .. } => return,
        };
        let _ = writeln!(self.out, "{head}");
        for entry in body {
            self.entry(entry, depth + 1);
        }
    }

    fn stmt(&mut self, stmt: &Stmt, depth: usize) {
        let pad = "  ".repeat(depth);
        let label = format!("[{}] ", stmt.id);
        let text = self.review.stmt_text(stmt);
        text.iter().enumerate().for_each(|(k, line)| {
            let head = if k == 0 { label.clone() } else { " ".repeat(label.len()) };
            let _ = writeln!(self.out, "{pad}{head}{line}");
        });
        let indent = depth * 2 + label.len();
        self.not_rust(stmt, indent);
        let roots = self.plan.roots(stmt.id);
        let (seen, fresh): (Vec<usize>, Vec<usize>) = roots.into_iter().partition(|i| self.owner.contains_key(i));
        let many = matches!(stmt.op, Op::Rewrite { .. } | Op::Rename { .. } | Op::Text { .. } | Op::Comment { .. }) && fresh.len() > 3;
        if many {
            self.unit(fresh[0], stmt.id, indent);
            self.sites(&fresh[1..], stmt.id, indent);
        } else {
            for i in &fresh {
                self.unit(*i, stmt.id, indent);
            }
        }
        self.see(&seen, indent);
        self.unsafe_flag(&fresh, stmt.id, indent);
        for entry in stmt.op.inner() {
            self.entry(entry, depth + 2);
        }
    }

    /// The flag of a statement whose units have more `unsafe` tokens on the new side.
    fn unsafe_flag(&mut self, units: &[usize], stmt: usize, indent: usize) {
        let records = units.iter().map(|i| &self.review.pairs.records[*i]);
        let (old, new) = records.clone().fold((0, 0), |(old, new), record| {
            (
                old + self.flags.unsafe_count(&record.old, true),
                new + self.flags.unsafe_count(&record.new, false),
            )
        });
        let grows = records
            .clone()
            .find(|record| self.flags.unsafe_count(&record.new, false) > self.flags.unsafe_count(&record.old, true));
        let Some(record) = grows.filter(|_| new > old) else {
            return;
        };
        let flag = format!("`unsafe` tokens grow from {old} to {new}: {}", self.flags.place(&record.new[0], false));
        self.flag(stmt, flag, Some(indent));
    }

    /// The units of a statement that an earlier statement shows.
    fn see(&mut self, seen: &[usize], indent: usize) {
        let by_owner = seen.iter().fold(BTreeMap::new(), |mut map: BTreeMap<usize, Vec<String>>, i| {
            let record = &self.review.pairs.records[*i];
            let side = if record.new.is_empty() {
                self.place(&record.old, true)
            } else {
                self.place(&record.new, false)
            };
            let place = side.split(' ').next().unwrap_or_default().to_string();
            map.entry(self.owner[i]).or_default().push(place);
            map
        });
        let pad = " ".repeat(indent);
        let lines = by_owner.into_iter().fold(String::new(), |mut lines, (owner, places)| {
            let _ = writeln!(lines, "{pad}see [{owner}]: {}", places.join(", "));
            lines
        });
        self.out.push_str(&lines);
    }

    /// Marks unit `i` and each unit inside it as shown under statement `stmt`, and gives
    /// the statements of all of them.
    pub(crate) fn own(&mut self, i: usize, stmt: usize) -> BTreeSet<usize> {
        let inner = self.plan.inner(i);
        std::iter::once(i).chain(inner).fold(BTreeSet::new(), |mut stmts, j| {
            self.owner.entry(j).or_insert(stmt);
            stmts.extend(self.plan.stmts[j].iter().flatten());
            stmts
        })
    }

    /// The head of the view: the counts and the flags.
    fn head(&self) -> String {
        let mut stmts = Vec::new();
        Entry::stmts(self.review.entries, &mut stmts);
        let kinds = stmts.iter().fold(BTreeMap::new(), |mut map: BTreeMap<&str, usize>, stmt| {
            *map.entry(stmt.word.as_str()).or_default() += 1;
            map
        });
        let kinds: Vec<String> = kinds.iter().map(|(word, count)| format!("{word} {count}")).collect();
        let c = &self.counts;
        let mut out = format!(
            "review: {} files; {} statements ({}); lines: new {}, removed {}, changed -{} +{}, moved {}, copied {}\n",
            self.files.len(),
            stmts.len(),
            kinds.join(", "),
            c.new,
            c.removed,
            c.changed.0,
            c.changed.1,
            c.moved,
            c.copied
        );
        if self.flagged.is_empty() {
            out.push_str("flags: none\n");
        } else {
            out.push_str("flags:\n");
            self.flagged.iter().for_each(|(stmt, flag)| {
                let _ = writeln!(out, "  [{stmt}] {flag}");
            });
        }
        out
    }
}
