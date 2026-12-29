//! The review view of an accepted intent file. The intent file is the frame: its steps, its
//! `file` and `in` scopes as nested headers, and each statement in the order of the file with
//! its full text and its `//` comments (see `viewtext.rs`). Under each statement the view
//! shows its own edits:
//!
//! - For each unit of the statement (see `viewplan.rs`) that no other unit of it holds: the old
//!   and the new lines that differ, with at most 2 kept lines around each changed line, and
//!   the file and the line numbers. A unit that several statements edit shows one time, under
//!   the first statement, with the list of the statements; each later statement says "see".
//! - A moved or a copied node: `moved OLD -> NEW`, then only the lines that change on the way
//!   (see `viewmove.rs`).
//! - A new or a removed node: see `viewfold.rs`. A `remove` whose code shows under no unit of
//!   it shows each node that it removes by the same rules.
//! - Each place of a statement prints its changed lines. A place whose changed lines are
//!   equal token for token to those of an earlier place of the statement prints its place and
//!   a note "the same changed lines as `FILE:LINES`".
//! - A file that is not source code: each hunk of its diff.
//! - Flags (see `viewflags.rs`): one line for each, at the statement of its unit.
//!
//! The view starts with a head (the counts of files, of statements by kind, of lines, and the
//! list of flags), then the contents: each step with its sentence and, under it, one line for
//! each statement with its number, its text on one line, and the counts of its own lines.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use crate::files::Files;
use crate::intent::{Entry, Op, Stmt};
use crate::pairs::{At, Pairs};
use crate::trace::Prov;
use crate::viewdata::ReviewLine;
use crate::viewflags::{Flags, Unchecked};
use crate::viewfold::ViewFold;
use crate::viewlines::{Line, Spot};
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
    /// The statement under which each shown unit is.
    pub(crate) owner: BTreeMap<usize, usize>,
    /// The review data that the view writes.
    pub(crate) out: crate::viewsink::Sink,
    /// The step of the data for each entry at the top of the intent file.
    pub(crate) step_of: Vec<usize>,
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
    /// The statement and the old and new item of the move that the view shows last: a move
    /// of the same statement with the same items shows no header of its own.
    pub(crate) last_move: Option<(usize, (String, String))>,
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
    /// The first place of each statement with its changed lines, by the statement and the
    /// signs and the texts of the lines.
    pub(crate) sites: BTreeMap<(usize, Vec<(char, String)>), String>,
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
    /// The changed lines (see `viewcover.rs`): a diff of the view never keeps one.
    pub(crate) changed_lines: BTreeSet<crate::viewcover::SideLine>,
    /// The lines of the text diff of each file of the pairs.
    pub(crate) diffed: BTreeSet<crate::viewcover::SideLine>,
}

impl Counts {
    fn plus(&self, more: &Counts) -> Counts {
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
                .map(move |(path, text)| ((old, path.clone()), text.file().lines().map(str::to_string).collect()))
                .collect::<Vec<_>>()
        };
        let plan = Plan::of(self.pairs);
        let changed_lines = crate::viewcover::Cover { review: self }.changed_lines();
        let line_stmts = crate::viewstmts::LineStmts::of(self.pairs, &plan, self.entries, &changed_lines);
        let mut view = View {
            review: self,
            fold,
            plan,
            flags: Flags::of(self.pairs),
            owner: BTreeMap::new(),
            out: crate::viewsink::Sink::default(),
            step_of: Vec::new(),
            counts: Counts::default(),
            flagged: Vec::new(),
            files: BTreeSet::new(),
            lines: lines(true, self.old).into_iter().chain(lines(false, self.new)).collect(),
            covered: BTreeSet::new(),
            last: None,
            last_move: None,
            anchors: BTreeMap::new(),
            per: BTreeMap::new(),
            heads: BTreeMap::new(),
            folds: BTreeMap::new(),
            sees: BTreeMap::new(),
            sites: BTreeMap::new(),
            signed: Vec::new(),
            folded: Vec::new(),
            placed: Vec::new(),
            line_stmts,
            at_stmt: None,
            changed_lines,
            diffed: crate::viewcover::Cover { review: self }.text_diff_lines(),
        };
        self.entries.iter().for_each(|entry| view.top(entry));
        view.see_later();
        view.places();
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
            Entry::Step { text, body, .. } => {
                self.out.scope(format!("\n{pad}step \"{text}\""));
                self.out.open_substep(text);
                for entry in body {
                    self.entry(entry, depth + 1);
                }
                self.out.close_substep();
                return;
            }
            Entry::Files { paths, body, .. } => {
                let paths: Vec<String> = paths.iter().map(|path| format!("\"{path}\"")).collect();
                (format!("{pad}file {}", paths.join(", ")), body)
            }
            Entry::Bind { head, body, .. } => (format!("{pad}{head}"), body),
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
        let roots = self.plan.roots(stmt.id);
        let (seen, fresh): (Vec<usize>, Vec<usize>) = roots.into_iter().partition(|i| self.owner.contains_key(i));
        let seen: Vec<usize> = seen.into_iter().filter(|i| !self.part(*i, stmt.id, indent)).collect();
        let shown = fresh.iter().filter(|i| self.unit(**i, stmt.id, indent)).count() > 0;
        // A line of the statement that a unit holds by a different unit (a node that moves out
        // of it) prints with that unit.
        let swept = fresh.iter().filter(|i| self.part(**i, stmt.id, indent)).count() > 0;
        let shown = shown || swept;
        self.moved_again(stmt.id, indent);
        self.see_lines(&seen, stmt.id, indent);
        if !shown && matches!(stmt.op, Op::Remove { .. } | Op::RemoveItem(_)) {
            self.removed_code(stmt.id, indent);
        }
        self.unchecked_flags(&fresh, stmt.id, indent);
        self.per.insert(stmt.id, self.counts.minus(&before));
        for entry in stmt.op.inner() {
            self.entry(entry, depth + 2);
        }
    }

    /// The code of each node that a `remove` removes, when no unit of it shows it and the view
    /// does not show its lines already. The head counts each line one time.
    fn removed_code(&mut self, stmt: usize, indent: usize) {
        let pairs = self.review.pairs;
        let nodes: Vec<(String, usize)> = pairs
            .map
            .deleters
            .iter()
            .filter_map(|(file, dels)| Some((file, dels, pairs.old_els.get(file)?)))
            .flat_map(|(file, dels, els)| {
                let gone = move |k: usize| {
                    let el = &els.list[k];
                    el.lo < el.hi && (el.lo..el.hi).all(|t| dels.0[t] == Some(stmt))
                };
                (0..els.list.len())
                    .filter(move |k| gone(*k) && !els.list[*k].parent.is_some_and(gone))
                    .map(move |k| (file.clone(), k))
            })
            .collect();
        let removed = self.counts.removed;
        for at in nodes {
            let shown: BTreeSet<&Spot> = self.signed.iter().filter(|(sign, _)| *sign == '-').map(|(_, spot)| spot).collect();
            let fresh = self.span(std::slice::from_ref(&at), true).into_iter().any(|(line, text)| {
                let spot = Spot { file: at.0.clone(), line };
                !text.trim().is_empty() && !shown.contains(&spot)
            });
            if fresh {
                self.removed_node(&at, indent);
            }
        }
        self.counts.removed = removed;
    }

    /// The place and the lines of one removed node, with each line that the view shows already
    /// left out.
    fn removed_node(&mut self, at: &(String, usize), indent: usize) {
        self.side_place(std::slice::from_ref(at), true, indent);
        let lines = self.full(at, true);
        let lines = self.once(lines);
        self.write(&lines, indent);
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
            Entry::Bind { body, .. } | Entry::Files { body, .. } | Entry::In { body, .. } => (body.as_slice(), depth),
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

    /// The flags of a statement whose units have more signs that turn a check off on the new side.
    fn unchecked_flags(&mut self, units: &[usize], stmt: usize, indent: usize) {
        let records = units.iter().map(|i| &self.review.pairs.records[*i]);
        let counts: Vec<_> = records
            .map(|record| (record, self.flags.unchecked(&record.old, true), self.flags.unchecked(&record.new, false)))
            .collect();
        let signs: BTreeSet<Unchecked> = counts.iter().flat_map(|(_, _, new)| new.keys().copied()).collect();
        let flags: Vec<String> = signs
            .into_iter()
            .filter_map(|sign| {
                let count = |side: &BTreeMap<Unchecked, usize>| side.get(&sign).copied().unwrap_or_default();
                let old: usize = counts.iter().map(|(_, old, _)| count(old)).sum();
                let new: usize = counts.iter().map(|(_, _, new)| count(new)).sum();
                let (record, ..) = counts.iter().find(|(_, old, new)| count(new) > count(old))?;
                (new > old).then(|| format!("{}: {}", sign.grows(old, new), self.flags.place(&record.new[0], false)))
            })
            .collect();
        for flag in flags {
            self.flag(stmt, flag, Some(indent));
        }
    }

    /// The `see` lines of a statement whose changed lines print only under later statements:
    /// each statement of a changed line has a line of its own or says where the line prints.
    fn see_later(&mut self) {
        let printed: BTreeSet<usize> = self.placed.iter().map(|(under, _, _)| *under).collect();
        let silent: Vec<usize> = self
            .out
            .data
            .steps
            .iter()
            .flat_map(|step| &step.statements)
            .filter(|stmt| stmt.blocks.is_empty() && !printed.contains(&stmt.number) && !self.sees.contains_key(&stmt.number))
            .map(|stmt| stmt.number)
            .collect();
        for stmt in silent {
            let by_owner = self.elsewhere(stmt);
            if by_owner.is_empty() {
                continue;
            }
            self.sees.insert(stmt, by_owner.keys().copied().collect());
            let sees = by_owner.into_iter().map(|(target, files)| ReviewLine::See {
                target,
                places: View::see_places(files),
            });
            self.out.see_later(stmt, sees.collect());
        }
    }

    /// The lines that print under a different statement than `stmt` and that `stmt` changes,
    /// by that statement, by side and file.
    fn elsewhere(&self, stmt: usize) -> BTreeMap<usize, BTreeMap<(bool, String), BTreeSet<usize>>> {
        let elsewhere = self.placed.iter().filter(|(under, sign, spot)| {
            *under != stmt
                && self
                    .line_stmts
                    .of
                    .get(&(*sign == '-', spot.file.clone(), spot.line))
                    .is_some_and(|stmts| stmts.contains(&stmt))
        });
        elsewhere.fold(BTreeMap::new(), |mut map, (under, sign, spot)| {
            map.entry(*under)
                .or_default()
                .entry((*sign == '-', spot.file.clone()))
                .or_default()
                .insert(spot.line);
            map
        })
    }

    /// The places of the lines of a `see` line: `FILE:LINES`, with `old` before an old place.
    fn see_places(files: BTreeMap<(bool, String), BTreeSet<usize>>) -> Vec<String> {
        files
            .into_iter()
            .map(|((old, file), numbers)| format!("{}{file}:{}", if old { "old " } else { "" }, View::ranges(&numbers)))
            .collect()
    }

    /// Where the changed lines of a statement print under an earlier statement: `see [N]:
    /// FILE:LINES` for each such statement. With no such line, the units of the statement that
    /// an earlier statement shows (`seen`).
    fn see_lines(&mut self, seen: &[usize], stmt: usize, indent: usize) {
        let by_owner = self.elsewhere(stmt);
        if by_owner.is_empty() {
            return self.see(seen, stmt, indent);
        }
        self.sees.insert(stmt, by_owner.keys().copied().collect());
        for (target, files) in by_owner {
            let places = View::see_places(files);
            self.out.line(indent, ReviewLine::See { target, places });
        }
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

    /// The place of the lines of a statement in the new elements of a run: `FILE:LINES` of the
    /// tokens of the first file of the run that the statement writes, moves, or copies there.
    /// `None` when it has none there.
    fn stmt_place(&self, run: &[At], stmt: usize) -> Option<String> {
        let pairs = self.review.pairs;
        let (file, _) = run.first()?;
        let (src, provs) = (&pairs.map.new[file], &pairs.map.toks[file].0);
        let own = |tok: &usize| matches!(&provs[*tok], Prov::Made(by) if *by == stmt) || Pairs::carrier(&provs[*tok]) == Some(stmt);
        let lines: BTreeSet<usize> = run
            .iter()
            .filter(|(other, _)| other == file)
            .flat_map(|(_, n)| pairs.new_els[file].list[*n].lo..pairs.new_els[file].list[*n].hi)
            .filter(own)
            .map(|tok| src.tokens.line(src.tokens.toks[tok].start))
            .collect();
        (!lines.is_empty()).then(|| format!("{file}:{}", View::ranges(&lines)))
    }

    /// The outline of a new file of code: each element at the top of the file with its kind, its
    /// name, its lines, and the first line of its doc text. Empty for a file with no syntax tree.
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
                if src.lang.is_lowered() {
                    let doc = src.first_doc((el.lo, el.hi));
                    return Some(crate::viewdata::ReviewOutline { kind, name, lines, doc });
                }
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

    /// The units of a statement that an earlier statement shows.
    fn see(&mut self, seen: &[usize], stmt: usize, indent: usize) {
        let by_owner = seen.iter().fold(BTreeMap::new(), |mut map: BTreeMap<usize, Vec<String>>, i| {
            let record = &self.review.pairs.records[*i];
            // The place of a pair has a label after its lines; the lines of a statement have none.
            let lines = |place: String| place.split(' ').next().unwrap_or_default().to_string();
            let place = if record.new.is_empty() {
                format!("old {}", lines(self.place(&record.old, true)))
            } else {
                self.stmt_place(&record.new, stmt)
                    .unwrap_or_else(|| lines(self.place(&record.new, false)))
            };
            let places = map.entry(self.owner[i]).or_default();
            if !places.contains(&place) {
                places.push(place);
            }
            map
        });
        if !by_owner.is_empty() {
            self.sees.insert(stmt, by_owner.keys().copied().collect());
        }
        for (target, places) in by_owner {
            self.out.line(indent, ReviewLine::See { target, places });
        }
    }

    /// Writes lines of code with `indent` spaces before each, and keeps each line that they
    /// print or count with a sign.
    pub(crate) fn write(&mut self, lines: &[Line], indent: usize) {
        let data = lines.iter().map(|line| line.data(self.line_stmts.line_marks(line))).collect();
        self.out.code(indent, data);
        self.sign(lines);
    }

    /// Keeps each line that `lines` print or count with a sign, with the statement of the view.
    pub(crate) fn sign(&mut self, lines: &[Line]) {
        let signed = lines.iter().flat_map(Line::signed).map(|(sign, spot)| (sign, spot.clone()));
        let under = self.at_stmt.unwrap_or(0);
        self.placed.extend(signed.clone().map(|(sign, spot)| (under, sign, spot)));
        self.signed.extend(signed);
        let folded = lines.iter().filter(|line| matches!(line, Line::Fold(..))).flat_map(Line::signed);
        self.folded.extend(folded.filter(|(sign, _)| *sign == '+').map(|(_, spot)| spot.clone()));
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
        out + &self.not_compiled()
    }
}
