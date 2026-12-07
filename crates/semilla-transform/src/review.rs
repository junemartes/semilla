//! The review view of an accepted intent file. The intent file is the frame: its steps, its
//! `file` and `in` scopes as nested headers, and each statement in the order of the file with
//! its full text and its `//` comments (see `viewtext.rs`). Under each statement the view
//! shows its own edits:
//!
//! - The groups of lines that the statement owns, its moved code, and a `see` line for each
//!   group of a different owner that it changes (see `viewgroups.rs` and `viewbody.rs`).
//! - A file that is not Rust: each hunk of its diff.
//! - Flags (see `viewflags.rs`): one line for each, at the statement of its unit.
//!
//! The view starts with a head (the counts of files, of statements by kind, of lines, and the
//! list of flags), then the contents: each step with its sentence and, under it, one line for
//! each statement with its number, its text on one line, and the counts of its own lines.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use crate::files::Files;
use crate::intent::{Entry, Op, Stmt};
use crate::pairs::Pairs;
use crate::viewflags::Flags;
use crate::viewfold::ViewFold;
use crate::viewlines::Spot;
use crate::viewplan::Plan;
use semilla_syntax::rs::SyntaxKind;

/// The pairs, the entries, the text of an accepted intent file, and the two trees.
pub(crate) struct Review<'a> {
    pub(crate) pairs: &'a Pairs,
    pub(crate) entries: &'a [Entry],
    pub(crate) text: &'a str,
    pub(crate) old: &'a Files,
    pub(crate) new: &'a Files,
    /// The warnings of the similarity of the file.
    pub(crate) warnings: &'a [crate::Warning],
}

/// The counts of lines of the head.
#[derive(Clone, Default)]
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
    /// The lines that the view folds.
    pub(crate) fold: ViewFold,
    pub(crate) plan: Plan<'a>,
    pub(crate) flags: Flags<'a>,
    /// The review data that the view writes.
    pub(crate) out: crate::viewsink::Sink,
    /// The step of the data for each entry at the top of the intent file.
    pub(crate) step_of: Vec<usize>,
    pub(crate) counts: Counts,
    pub(crate) flagged: Vec<(usize, String)>,
    pub(crate) files: BTreeSet<String>,
    /// The lines of each file, by side (true for old) and path.
    pub(crate) lines: BTreeMap<(bool, String), Vec<String>>,
    /// The statement, the kind, the file, and the last line of the new or removed node that
    /// the view shows last: a node right after it in its file shows no header of its own.
    pub(crate) last: Option<(usize, crate::pairs::Kind, String, usize)>,
    /// The first statement of each long anchor, by its word and text.
    pub(crate) anchors: BTreeMap<String, usize>,
    /// The counts of the own lines of each statement.
    pub(crate) per: BTreeMap<usize, Counts>,
    /// The text of each statement on one line, for the contents.
    pub(crate) heads: BTreeMap<usize, String>,
    /// The folded head of each statement: its text on one line with each block of code as
    /// `{ … }` (see `viewtext.rs`).
    pub(crate) folds: BTreeMap<usize, String>,
    /// The statements that show the units of each statement that says "see".
    pub(crate) sees: BTreeMap<usize, BTreeSet<usize>>,
    /// Each line that the view prints or counts with a `-` or a `+`, with its sign.
    pub(crate) signed: Vec<(char, Spot)>,
    /// Each new line that the view counts in a fold in place of a print.
    pub(crate) folded: Vec<Spot>,
    /// Each line that the view prints or counts with a sign, with its sign and the statement
    /// under which it prints.
    pub(crate) placed: Vec<(usize, char, Spot)>,
    /// The statements of each changed line, and the statement under which it prints.
    pub(crate) line_stmts: crate::viewstmts::LineStmts,
    /// The statement whose unit the view writes.
    pub(crate) at_stmt: Option<usize>,
}

impl Counts {
    pub(crate) fn plus(&self, more: &Counts) -> Counts {
        Counts {
            new: self.new + more.new,
            removed: self.removed + more.removed,
            changed: (self.changed.0 + more.changed.0, self.changed.1 + more.changed.1),
            moved: self.moved + more.moved,
            copied: self.copied + more.copied,
        }
    }

    fn minus(&self, before: &Counts) -> Counts {
        Counts {
            new: self.new - before.new,
            removed: self.removed - before.removed,
            changed: (self.changed.0 - before.changed.0, self.changed.1 - before.changed.1),
            moved: self.moved - before.moved,
            copied: self.copied - before.copied,
        }
    }

    /// The counts that are not zero, else the statements that show its units, else the count
    /// of the lines with a sign that the statement shows and a different statement counts
    /// (`shows -1 +1`), else "no own lines".
    fn text(&self, sees: Option<&BTreeSet<usize>>, (old, new): (usize, usize)) -> String {
        let parts = [
            (self.new > 0).then(|| format!("new {}", self.new)),
            (self.removed > 0).then(|| format!("removed {}", self.removed)),
            (self.changed != (0, 0)).then(|| format!("changed -{} +{}", self.changed.0, self.changed.1)),
            (self.moved > 0).then(|| format!("moved {}", self.moved)),
            (self.copied > 0).then(|| format!("copied {}", self.copied)),
        ];
        let parts: Vec<String> = parts.into_iter().flatten().collect();
        let see = sees.map(|owners| owners.iter().map(|owner| format!("[{owner}]")).collect::<Vec<_>>().join(", "));
        match see {
            _ if !parts.is_empty() => parts.join(", "),
            Some(owners) => format!("see {owners}"),
            None if old + new > 0 => format!("shows -{old} +{new}"),
            None => "no own lines".to_string(),
        }
    }
}

impl Review<'_> {
    /// The context of each statement (see [`crate::holes::Context`]).
    pub(crate) fn context(&self) -> crate::holes::Context {
        let stmt_tokens = crate::stmttokens::StmtTokens {
            pairs: self.pairs,
            trees: (self.old, self.new),
            text: self.text,
        };
        stmt_tokens.context()
    }

    /// The view with the default folds.
    pub(crate) fn text(&self) -> String {
        self.text_with(ViewFold::default())
    }

    /// The view with the folds of `fold`.
    pub(crate) fn text_with(&self, fold: ViewFold) -> String {
        self.data(fold).text()
    }

    /// The view with the default folds, as it is written.
    pub(crate) fn view(&self) -> View<'_> {
        self.written(ViewFold::default())
    }

    /// The frame of the view: the head and the contents, with no code.
    pub(crate) fn frame(&self) -> String {
        self.data(ViewFold::default()).frame()
    }

    /// The view with the code under each statement written.
    fn written(&self, fold: ViewFold) -> View<'_> {
        let lines = |old: bool, files: &Files| {
            files
                .texts
                .iter()
                .map(move |(path, text)| ((old, path.clone()), text.lines().map(str::to_string).collect()))
                .collect::<Vec<_>>()
        };
        let plan = Plan::of(self.pairs);
        let changed_lines = crate::viewcover::Cover { review: self }.changed_lines();
        let line_stmts = crate::viewstmts::LineStmts::of(self.pairs, self.entries, &changed_lines);
        let mut view = View {
            review: self,
            fold,
            plan,
            flags: Flags::of(self.pairs),
            out: crate::viewsink::Sink::default(),
            step_of: Vec::new(),
            counts: Counts::default(),
            flagged: Vec::new(),
            files: BTreeSet::new(),
            lines: lines(true, self.old).into_iter().chain(lines(false, self.new)).collect(),
            last: None,
            anchors: BTreeMap::new(),
            per: BTreeMap::new(),
            heads: BTreeMap::new(),
            folds: BTreeMap::new(),
            sees: BTreeMap::new(),
            signed: Vec::new(),
            folded: Vec::new(),
            placed: Vec::new(),
            line_stmts,
            at_stmt: None,
        };
        for entry in self.entries {
            view.top(entry);
        }
        view.regroup();
        view
    }

    /// The review view as data, with the folds of `fold`.
    pub(crate) fn data(&self, fold: ViewFold) -> crate::viewdata::ReviewData {
        let view = self.written(fold);
        let mut data = view.out.data.clone();
        data.head = view.head().lines().map(str::to_string).collect();
        data.warnings = self.warnings.to_vec();
        if !self.warnings.is_empty() {
            let open = self.warnings.iter().filter(|warning| warning.open()).count();
            data.head.push(format!("warnings: {open} open, {} confirmed", self.warnings.len() - open));
        }
        self.entries.iter().zip(&view.step_of).for_each(|(entry, step)| {
            let mut contents = String::new();
            view.contents(entry, 1, &mut contents);
            data.steps[*step].contents.extend(contents.lines().map(str::to_string));
        });
        data.steps.iter_mut().flat_map(|step| &mut step.statements).for_each(|stmt| {
            stmt.summary = view.heads.get(&stmt.number).cloned().unwrap_or_default();
            stmt.warnings = self.warnings.iter().filter(|warning| warning.stmt == stmt.number).cloned().collect();
            stmt.counts = view
                .per
                .get(&stmt.number)
                .map_or_else(String::new, |counts| counts.text(view.sees.get(&stmt.number), stmt.signed()));
        });
        data
    }
}

impl View<'_> {
    /// Writes an entry at the top of the intent file: a step starts a step of the data; a
    /// different entry goes into a step with no text.
    fn top(&mut self, entry: &Entry) {
        let text = match entry {
            Entry::Step { text, .. } => Some(text.clone()),
            _ => None,
        };
        if text.is_some() || !self.out.in_loose_step() {
            self.out.step(text);
        }
        self.step_of.push(self.out.data.steps.len() - 1);
        self.entry(entry, 0);
    }

    fn entry(&mut self, entry: &Entry, depth: usize) {
        let pad = "  ".repeat(depth);
        let (head, body) = match entry {
            // A step at the top prints from the data of its step.
            Entry::Step { body, .. } if depth == 0 => {
                for entry in body {
                    self.entry(entry, depth + 1);
                }
                return;
            }
            Entry::Step { text, body, .. } => (format!("\n{pad}step \"{text}\""), body),
            Entry::Files { paths, body, .. } => {
                let paths: Vec<String> = paths.iter().map(|path| format!("\"{path}\"")).collect();
                (format!("{pad}file {}", paths.join(", ")), body)
            }
            Entry::In { scope, body, .. } => (format!("{pad}in {}", Review::scope_text(scope)), body),
            Entry::Stmt(stmt) => return self.stmt(stmt, depth),
            Entry::Error { .. } => return,
        };
        self.out.scope(head);
        for entry in body {
            self.entry(entry, depth + 1);
        }
    }

    fn stmt(&mut self, stmt: &Stmt, depth: usize) {
        let before = self.counts.clone();
        self.at_stmt = Some(stmt.id);
        let label = format!("[{}] ", stmt.id);
        let text = self.stmt_text(stmt);
        self.out.statement(stmt.id, depth, text);
        if let Op::AddFile { path, .. } = &stmt.op {
            let outline = self.outline(path);
            self.out.outline(outline);
        }
        let indent = depth * 2 + label.len();
        self.not_rust(stmt, indent);
        let fresh = self.plan.roots(stmt.id);
        let flags: Vec<String> = fresh
            .iter()
            .filter_map(|i| self.flags.of_record(&self.review.pairs.records[*i]))
            .collect();
        for flag in flags {
            self.flag(stmt.id, flag, Some(indent));
        }
        self.unsafe_flag(&fresh, stmt.id, indent);
        self.per.insert(stmt.id, self.counts.minus(&before));
        for entry in stmt.op.inner() {
            self.entry(entry, depth + 2);
        }
    }

    /// The line of the contents for an entry: a step with its sentence, a statement with its
    /// number, its text on one line, and the counts of its own lines.
    fn contents(&self, entry: &Entry, depth: usize, out: &mut String) {
        let pad = "  ".repeat(depth);
        let (body, depth) = match entry {
            Entry::Step { text, body, .. } => {
                let _ = writeln!(out, "{}step \"{text}\"", "  ".repeat(depth - 1));
                return self.step_contents(body, depth, out);
            }
            Entry::Files { body, .. } | Entry::In { body, .. } => (body.as_slice(), depth),
            Entry::Stmt(stmt) => {
                let counts = self
                    .per
                    .get(&stmt.id)
                    .map_or_else(String::new, |counts| counts.text(self.sees.get(&stmt.id), self.signed_of(stmt.id)));
                let head = self.heads.get(&stmt.id).map_or("", String::as_str);
                let _ = writeln!(out, "{pad}[{}] {head}  ({counts})", stmt.id);
                (stmt.op.inner(), depth + 1)
            }
            Entry::Error { .. } => return,
        };
        for entry in body {
            self.contents(entry, depth, out);
        }
    }

    /// The lines of the contents for the entries of a step. When the step has more than one
    /// statement of a data file (`file "P" changed`), they are one line at the place of the
    /// first one: the first and the last number, their count, the folder that holds them, and
    /// the sum of their counts.
    fn step_contents(&self, body: &[Entry], depth: usize, out: &mut String) {
        let (data, paths): (Vec<usize>, Vec<&str>) = body
            .iter()
            .filter_map(|entry| match entry {
                Entry::Stmt(stmt) => match &stmt.op {
                    Op::ChangeFile(path) => Some((stmt.id, path.as_str())),
                    _ => None,
                },
                _ => None,
            })
            .unzip();
        // The folder that holds each of the files: their common leading path parts.
        let parts: Vec<&str> = paths.first().map_or_else(Vec::new, |path| path.split('/').collect());
        let common = (0..parts.len().saturating_sub(1))
            .take_while(|k| {
                paths
                    .iter()
                    .all(|path| path.split('/').nth(*k) == Some(parts[*k]) && path.split('/').count() > k + 1)
            })
            .count();
        let folder = if common == 0 {
            String::new()
        } else {
            format!(" in \"{}\"", parts[..common].join("/"))
        };
        let (Some(first), Some(last), true) = (data.first(), data.last(), data.len() > 1) else {
            return body.iter().for_each(|entry| self.contents(entry, depth, out));
        };
        for entry in body {
            match entry {
                Entry::Stmt(stmt) if stmt.id == *first => {
                    let sum = data
                        .iter()
                        .filter_map(|id| self.per.get(id))
                        .fold(Counts::default(), |sum, counts| sum.plus(counts));
                    let _ = writeln!(
                        out,
                        "{}[{first}] … [{last}] {} data files changed{folder}  ({})",
                        "  ".repeat(depth),
                        data.len(),
                        sum.text(None, (0, 0))
                    );
                }
                Entry::Stmt(stmt) if data.contains(&stmt.id) => {}
                _ => self.contents(entry, depth, out),
            }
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

    /// Line numbers as runs: `3, 7-9`.
    pub(crate) fn ranges(numbers: &BTreeSet<usize>) -> String {
        let list: Vec<usize> = numbers.iter().copied().collect();
        let runs: Vec<String> = list
            .chunk_by(|a, b| a + 1 == *b)
            .map(|run| match run {
                [one] => one.to_string(),
                _ => format!("{}-{}", run[0], run[run.len() - 1]),
            })
            .collect();
        runs.join(", ")
    }

    /// The outline of a new Rust file: each element at the top of the file with its kind, its
    /// name, its lines, and the first line of its doc text. Empty for a file that is not Rust.
    fn outline(&self, path: &str) -> Vec<crate::viewdata::ReviewOutline> {
        let pairs = self.review.pairs;
        let texts = self.lines.get(&(false, path.to_string()));
        let (Some(els), Some(src), Some(texts)) = (pairs.new_els.get(path), pairs.map.new.get(path), texts) else {
            return Vec::new();
        };
        let other = |el: &crate::elems::El| {
            let (word, part) = match el.kind {
                SyntaxKind::USE => ("use", SyntaxKind::USE_TREE),
                SyntaxKind::MACRO_CALL => ("macro", SyntaxKind::PATH),
                SyntaxKind::EXTERN_CRATE => ("extern crate", SyntaxKind::NAME_REF),
                _ => return None,
            };
            // The name is the node that names the item: no visibility, attribute, or comment.
            let name = el.node.as_ref()?.children().find(|child| child.kind() == part)?;
            let name = name.text().to_string().split_whitespace().collect::<Vec<_>>().join(" ");
            Some((word.to_string(), name))
        };
        let named = |el: &crate::elems::El| {
            let (kind, name) = el.label.split_once(' ')?;
            crate::intent::KINDS.contains(&kind).then(|| (kind.to_string(), name.to_string()))
        };
        els.list
            .iter()
            .filter(|el| el.parent.is_none() && el.lo < el.hi)
            .filter_map(|el| {
                let (kind, name) = named(el).or_else(|| other(el))?;
                let lines = (src.tokens.line(el.start), src.tokens.line(el.end - 1));
                // The doc text is in the lines of docs and attributes at the start of the item.
                let doc = (lines.0..=lines.1)
                    .filter_map(|line| texts.get(line - 1))
                    .map(|text| text.trim_start())
                    .take_while(|text| text.starts_with("//") || text.starts_with("#["))
                    .find_map(|text| text.strip_prefix("///"))
                    .map(|text| text.trim().to_string());
                Some(crate::viewdata::ReviewOutline { kind, name, lines, doc })
            })
            .collect()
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
