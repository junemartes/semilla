//! The check: the result tree of an intent file against the new tree.
//!
//! A source file is equal when its tokens are equal (doc comments are tokens; the layout is
//! not) and its plain comment units are equal in text and in place (the token after each). A
//! `,` at the end of a list does not count (each list, also a `where` clause), except in a macro
//! input and in a tuple of one element, where it can change the meaning. Each other file is equal when its bytes
//! are equal. A source file of a different language than Rust has a token for each statement end
//! and each block edge that its layout gives, so a change of its layout that changes the program
//! is a difference too.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use semilla_syntax::lang::Lang;
use semilla_syntax::rs::{NodeOrToken, SyntaxKind, SyntaxNode};

use crate::eval::{Outcome as StmtOutcome, StmtResult};
use crate::files::{Files, Outcome};
use crate::source::Source;
use crate::trace::{Carry, Src};
use crate::treetext::TreeText;

/// The difference of one file, or `None` when the file is equal.
pub(crate) struct FileDiff;

/// A comment unit: the counted index of the token after it, its text, its line, and its
/// byte range.
type Unit = (usize, String, usize, (usize, usize));

impl FileDiff {
    /// A text that names the first difference of `result` against the file of the new tree.
    pub(crate) fn of(tree: &Files, path: &str, result: Option<&TreeText>) -> Option<String> {
        let new = tree.texts.get(path);
        match (result, new) {
            // Equal bytes are equal tokens and comments: no parse is necessary.
            (Some(result), Some(new)) if result == new => None,
            (Some(result), Some(new)) if tree.lang_of(path).is_some() => FileDiff::code(FileDiff::sources(path, result, new)),
            (Some(result), Some(new)) => (result != new).then(|| {
                format!(
                    "the file is not source code and its bytes differ: explain the change inside \"{path}\" with a checked key or exact text edit"
                )
            }),
            (Some(_), None) => Some("the result has this file and the new tree does not (`remove file`, or `file \"OLD\" => \"NEW\"`)".to_string()),
            (None, Some(_)) => Some("the new tree has this file and the result does not (`add file`)".to_string()),
            (None, None) => None,
        }
    }

    /// True for the path of a Rust file.
    pub(crate) fn is_rust(path: &str) -> bool {
        std::path::Path::new(path).extension().is_some_and(|ext| ext.eq_ignore_ascii_case("rs"))
    }

    /// The parsed result and the parsed new file at a path.
    pub(crate) fn sources(path: &str, result: &str, new: &str) -> (Source, Source) {
        let lang = Lang::of_path(path).unwrap_or_default();
        (Source::parse(result, lang), Source::parse(new, lang))
    }

    fn code((result, new): (Source, Source)) -> Option<String> {
        let parse = result
            .errors
            .first()
            .filter(|_| new.errors.is_empty())
            .map(|(line, message)| format!("the result does not parse at result line {line}: {message}"));
        parse
            .or_else(|| FileDiff::tokens(&result, &new))
            .or_else(|| FileDiff::lines(&result, &new))
            .or_else(|| FileDiff::comments(&result, &new))
    }

    /// The first line break that differs in the statements of a JavaScript file that the grammar
    /// does not read. The automatic semicolons come from the tree, so there a line break can
    /// change the program with no change of a token.
    fn lines(result: &Source, new: &Source) -> Option<String> {
        if !new.lang.is_js() || new.errors.is_empty() {
            return None;
        }
        let breaks = |src: &Source| -> Vec<(bool, usize)> {
            let toks = FileDiff::counted(src).into_iter().map(|i| (i, &src.tokens.toks[i]));
            toks.scan(0, |last, (i, tok)| {
                let gap = &src.tokens.text[*last..tok.start.max(*last)];
                *last = tok.end;
                Some((gap.contains('\n'), i))
            })
            .collect()
        };
        let (a, b) = (breaks(result), breaks(new));
        let unread = FileDiff::unread(new);
        let counts = |i: usize| unread.iter().any(|range| range.contains(&i));
        let (_, (_, i)) = a.iter().zip(&b).find(|(x, y)| x.0 != y.0 && counts(y.1))?;
        Some(format!(
            "the grammar does not read a statement of this file, so the line breaks of that statement count: the first one that differs is before new line {}",
            new.tokens.line(new.tokens.toks[*i].start)
        ))
    }

    /// For each parse error, the tokens of its top-level statement whose line breaks count: the
    /// tokens after the first one, and the token after the statement. An error in no statement
    /// counts for the whole file.
    fn unread(src: &Source) -> Vec<std::ops::RangeInclusive<usize>> {
        let statement = |at: usize| {
            let holds = |node: &SyntaxNode| usize::from(node.text_range().start()) <= at && at <= usize::from(node.text_range().end());
            src.root.children().find(holds).filter(|node| node.kind() != SyntaxKind::ERROR)
        };
        let ranges = src.offsets.iter().map(|at| {
            statement(*at).map_or(0..=src.tokens.toks.len(), |node| {
                let (lo, hi) = src.tok_range(&NodeOrToken::Node(node));
                lo + 1..=hi
            })
        });
        ranges.collect()
    }

    /// The index of each token that counts in the compare.
    pub(crate) fn counted(src: &Source) -> Vec<usize> {
        (0..src.tokens.toks.len()).filter(|i| !FileDiff::trailing_comma(src, *i)).collect()
    }

    /// True for a `,` at the end of a list (see `Source::end_commas`).
    pub(crate) fn trailing_comma(src: &Source, i: usize) -> bool {
        src.end_commas.contains(&i)
    }

    /// The index of the first token that differs in the result and in the new tree.
    fn first_token(result: &Source, new: &Source) -> Option<(usize, usize)> {
        let (a, b) = (&result.tokens, &new.tokens);
        let (ka, kb) = (FileDiff::counted(result), FileDiff::counted(new));
        let differ = ka.iter().zip(&kb).position(|(x, y)| a.toks[*x].text != b.toks[*y].text);
        let at = differ.or_else(|| (ka.len() != kb.len()).then(|| ka.len().min(kb.len())))?;
        let index = |k: &[usize], tokens: &crate::lex::Tokens| k.get(at).copied().unwrap_or(tokens.toks.len());
        Some((index(&ka, a), index(&kb, b)))
    }

    /// The result byte of the first token that differs, when the tokens differ.
    fn first_byte((result, new): (&Source, &Source)) -> Option<usize> {
        let (ia, _) = FileDiff::first_token(result, new)?;
        Some(result.tokens.toks.get(ia).map_or(result.tokens.text.len(), |tok| tok.start))
    }

    fn tokens(result: &Source, new: &Source) -> Option<String> {
        let (a, b) = (&result.tokens, &new.tokens);
        let (ia, ib) = FileDiff::first_token(result, new)?;
        let context = |tokens: &crate::lex::Tokens, i: usize| tokens.short(i.saturating_sub(4), (i + 4).min(tokens.toks.len()), 8);
        Some(format!(
            "first token that differs: the new tree has {} in `{}`; the result has {} in `{}`",
            b.tok_or_end(ib),
            context(b, ib),
            a.tok_or_end(ia).replace("(line", "(result line"),
            context(a, ia)
        ))
    }

    /// The comment units of a source: the counted index of the token after each, the text,
    /// the line, and the byte range.
    fn units(src: &Source) -> Vec<Unit> {
        let counted = FileDiff::counted(src);
        src.tokens
            .comment_units()
            .into_iter()
            .map(|(start, end)| {
                let next = src.tokens.index_at(end);
                let place = counted.partition_point(|i| *i < next);
                let text = src.tokens.text[start..end].lines().map(str::trim).collect::<Vec<_>>().join("\n");
                (place, text, src.tokens.line(start), (start, end))
            })
            .collect()
    }

    /// The index of the first comment unit that differs, and true when the result has an
    /// extra unit there.
    fn first_unit(a: &[Unit], b: &[Unit]) -> Option<(usize, bool)> {
        let same = |x: &Unit, y: &Unit| x.0 == y.0 && x.1 == y.1;
        let at = a
            .iter()
            .zip(b)
            .position(|(x, y)| !same(x, y))
            .or_else(|| (a.len() != b.len()).then(|| a.len().min(b.len())))?;
        Some((at, a.get(at + 1).zip(b.get(at)).is_some_and(|(x, y)| same(x, y)) || b.len() == at))
    }

    fn comments(result: &Source, new: &Source) -> Option<String> {
        let (a, b) = (FileDiff::units(result), FileDiff::units(new));
        let (at, extra_in_result) = FileDiff::first_unit(&a, &b)?;
        let show = |unit: Option<&Unit>, side: &str| {
            unit.map_or_else(
                || "no comment there".to_string(),
                |(_, text, line, _)| format!("`{}` ({side} line {line})", FileDiff::cut(text)),
            )
        };
        let near = |units: &[Unit], side: &str| show(units.get(at), side);
        // A comment with an equal text at a different place: the answer names the code after it
        // on each side (inside or outside a new node).
        let after = |src: &Source, unit: &Unit| {
            let i = src.tokens.index_at(unit.3.1);
            let code = src.tokens.short(i, (i + 4).min(src.tokens.toks.len()), 8);
            if code.is_empty() {
                "the end of the file".to_string()
            } else {
                format!("`{code}`")
            }
        };
        if let (Some(x), Some(y)) = (a.get(at), b.get(at))
            && x.1 == y.1
        {
            return Some(format!(
                "the tokens are equal, a plain comment differs by its place: the new tree has `{}` (new line {}) before {}; the result has it before {} (result line {}); a comment above a node stays at its place unless the OLD of a statement names it",
                FileDiff::cut(&y.1),
                y.2,
                after(new, y),
                after(result, x),
                x.2
            ));
        }
        Some(if extra_in_result {
            format!(
                "the tokens are equal, a plain comment differs: the result has {} and the new tree does not",
                near(&a, "result")
            )
        } else {
            format!(
                "the tokens are equal, a plain comment differs: the new tree has {}; the result has {}",
                near(&b, "new"),
                near(&a, "result")
            )
        })
    }

    /// The result byte where the first plain comment differs, when the tokens are equal: the
    /// extra comment of the result, or else the token of the result before which the new tree
    /// has the comment.
    fn comment_byte((result, new): (&Source, &Source)) -> Option<usize> {
        if FileDiff::tokens(result, new).is_some() {
            return None;
        }
        let (a, b) = (FileDiff::units(result), FileDiff::units(new));
        let (at, extra) = FileDiff::first_unit(&a, &b)?;
        if let (true, Some(unit)) = (extra, a.get(at)) {
            return Some(unit.3.0);
        }
        let place = b.get(at)?.0;
        let counted = FileDiff::counted(result);
        Some(counted.get(place).map_or(result.tokens.text.len(), |i| result.tokens.toks[*i].start))
    }

    /// The comment units of a result that the new tree does not have when the tokens are
    /// equal: the first extra unit, and each other unit of the result with an equal text.
    fn extra_comments((result, new): (&Source, &Source)) -> Vec<Unit> {
        if FileDiff::tokens(result, new).is_some() {
            return Vec::new();
        }
        let (a, b) = (FileDiff::units(result), FileDiff::units(new));
        let Some((at, true)) = FileDiff::first_unit(&a, &b) else {
            return Vec::new();
        };
        let twins = a
            .iter()
            .enumerate()
            .filter(|(k, unit)| *k != at && unit.1 == a[at].1)
            .map(|(_, unit)| unit.clone());
        std::iter::once(a[at].clone()).chain(twins).collect()
    }

    fn cut(text: &str) -> String {
        let first = text.lines().next().unwrap_or_default();
        if first.chars().count() > 80 || text.contains('\n') {
            format!("{} …", first.chars().take(80).collect::<String>())
        } else {
            first.to_string()
        }
    }
}

/// The report of `check`.
pub(crate) struct Report<'a> {
    pub(crate) outcome: &'a Outcome,
    pub(crate) new: &'a Files,
    /// The messages of each statement that is true but coarse: one for each coarse unit.
    pub(crate) coarse: &'a std::collections::BTreeMap<usize, Vec<String>>,
    /// The notes of each statement that is possibly coarse: a unit of a rule that needs a
    /// finer form, with no finer form that the check accepts.
    pub(crate) notes: &'a std::collections::BTreeMap<usize, Vec<String>>,
    /// The answers of the switches of the rule "a hole is context" that are on: each line starts
    /// with `HOLE:` or `SIMILAR:` and refuses its statement.
    pub(crate) refused: &'a std::collections::BTreeMap<usize, Vec<String>>,
    /// The count of the holes over a change of the statements with a `HOLE:` answer.
    pub(crate) holes: usize,
    /// The quality notes of the rule "a hole is context": each line starts with `note:` and
    /// refuses nothing.
    pub(crate) quality: &'a std::collections::BTreeMap<usize, Vec<String>>,
    /// The warnings of the similarity, and true when each open warning refuses the file.
    pub(crate) warnings: (&'a [crate::Warning], bool),
}

impl Report<'_> {
    /// The report text and true when the result equals the new tree with no false statement.
    pub(crate) fn text(&self) -> (String, bool) {
        let mut out = String::new();
        let false_count = self
            .outcome
            .stmts
            .iter()
            .map(|stmt| self.stmt_line(stmt, &mut out))
            .filter(|ok| !ok)
            .count();
        self.outcome.errors.iter().for_each(|error| {
            let _ = writeln!(out, "ERROR {error}");
        });
        let differ = self.paths().into_iter().filter(|path| self.file_line(path, &mut out)).count();
        if differ > 0 && !self.outcome.errors.is_empty() {
            let _ = writeln!(
                out,
                "the result is not complete: an error of the intent file leaves out the statement at its line, so no other statement is false because the result does not parse"
            );
        }
        let equal = false_count == 0 && differ == 0 && self.outcome.errors.is_empty();
        let (warnings, deny) = self.warnings;
        let open = warnings.iter().filter(|warning| warning.open()).count();
        let denied = (deny && open > 0).then_some("WARNING");
        let other = self.refused.values().flatten().next().and_then(|line| line.split(':').next()).or(denied);
        let verdict = match (equal, self.coarse.is_empty(), other) {
            (false, ..) => "NOT EQUAL",
            (true, true, None) => "EQUAL",
            (true, true, Some(word)) => word,
            (true, false, _) => "COARSE",
        };
        let pairs = self.refused.values().flatten().filter(|line| line.starts_with("SIMILAR:")).count();
        let refused = Report::counted(self.holes, "hole over a change", "holes over a change")
            + &Report::counted(pairs, "similar pair at one place", "similar pairs at one place");
        let warned = if warnings.is_empty() {
            String::new()
        } else {
            let word = if open == 1 { "warning" } else { "warnings" };
            format!(", {open} {word} open, {} confirmed", warnings.len() - open)
        };
        let units: usize = self.coarse.values().map(Vec::len).sum();
        let coarse = if units == 0 { String::new() } else { format!(", {units} coarse") };
        let notes: usize = self.notes.values().map(Vec::len).sum();
        let notes = if notes == 0 {
            String::new()
        } else {
            format!(", {notes} possibly coarse")
        };
        let _ = writeln!(
            out,
            "result: {verdict}: {} statements, {false_count} false{coarse}{refused}{warned}{notes}; {} errors of the intent file; {differ} files differ",
            self.outcome.stmts.len(),
            self.outcome.errors.len()
        );
        let equal = equal && self.coarse.is_empty() && self.refused.is_empty() && denied.is_none();
        (out, equal)
    }

    /// The part `, N WORDS` of the result line, with the singular word for one; empty for 0.
    fn counted(count: usize, one: &str, many: &str) -> String {
        match count {
            0 => String::new(),
            1 => format!(", 1 {one}"),
            count => format!(", {count} {many}"),
        }
    }

    fn paths(&self) -> BTreeSet<&String> {
        self.outcome.files.texts.keys().chain(self.new.texts.keys()).collect()
    }

    fn stmt_line(&self, stmt: &StmtResult, out: &mut String) -> bool {
        let head = format!("statement {} (intent line {}) {}", stmt.id, stmt.line, stmt.word);
        let (text, ok) = match &stmt.outcome {
            StmtOutcome::Sites(sites) => (format!("{head}: true at {}", Report::join(sites)), true),
            StmtOutcome::Fail(reason) => (format!("{head}: FALSE: {reason}"), false),
        };
        let _ = writeln!(out, "{text}");
        if !ok && !stmt.binds.is_empty() {
            let _ = writeln!(out, "    the holes at its first site: {}", stmt.binds.join(", "));
        }
        stmt.notes.iter().for_each(|note| {
            let _ = writeln!(out, "    note: {note}");
        });
        self.coarse.get(&stmt.id).into_iter().flatten().for_each(|message| {
            let _ = writeln!(out, "    COARSE: {message}");
        });
        self.notes.get(&stmt.id).into_iter().flatten().for_each(|message| {
            let _ = writeln!(out, "    note: possibly coarse: {message}");
        });
        let lines = self.refused.get(&stmt.id).into_iter().chain(self.quality.get(&stmt.id));
        lines.flatten().for_each(|line| {
            let _ = writeln!(out, "    {line}");
        });
        let warned = self.warnings.0.iter().filter(|warning| warning.stmt == stmt.id).flat_map(|warning| {
            let moved = warning
                .moved
                .iter()
                .filter(|_| warning.open())
                .map(|note| format!("        possibly moved: {note}"));
            std::iter::once(format!("    {}", warning.answer())).chain(moved)
        });
        warned.for_each(|line| {
            let _ = writeln!(out, "{line}");
        });
        ok
    }

    /// The sites by file: `"src/a.rs" lines 3, 7; "src/b.rs" line 2`.
    fn join(sites: &[(String, usize)]) -> String {
        let files = sites.iter().fold(Vec::new(), |mut files: Vec<(&String, Vec<String>)>, (file, line)| {
            match files.last_mut() {
                Some((last, lines)) if *last == file => lines.push(line.to_string()),
                _ => files.push((file, vec![line.to_string()])),
            }
            files
        });
        let parts: Vec<String> = files
            .iter()
            .map(|(file, lines)| format!("\"{file}\" line{} {}", if lines.len() > 1 { "s" } else { "" }, lines.join(", ")))
            .collect();
        parts.join("; ")
    }

    fn file_line(&self, path: &str, out: &mut String) -> bool {
        let (result, new) = (self.outcome.files.texts.get(path), self.new.texts.get(path));
        let diff = self
            .outcome
            .files
            .mode_diff(self.new, path)
            .or_else(|| FileDiff::of(self.new, path, result));
        if let Some(diff) = &diff {
            let sources = match (result, new) {
                (Some(result), Some(new)) if self.new.lang_of(path).is_some() => {
                    let (result, new) = FileDiff::sources(path, result, new);
                    let sides = (&result, &new);
                    let copied = FileDiff::first_byte(sides).map_or_else(String::new, |at| self.copy_sources(path, at));
                    let nearest = FileDiff::comment_byte(sides).map_or_else(String::new, |at| self.nearest_statement(path, at));
                    copied + &self.comment_sources(path, &FileDiff::extra_comments(sides)) + &nearest
                }
                _ => String::new(),
            };
            let _ = writeln!(out, "file \"{path}\" DIFFERS: {diff}{sources}");
        }
        diff.is_some()
    }

    /// The statement nearest to result byte `at` that writes, moves, or copies text there: a
    /// plain comment that differs while the tokens are equal belongs to the code next to it.
    fn nearest_statement(&self, path: &str, at: usize) -> String {
        let Some(trace) = self.trace(path) else {
            return String::new();
        };
        let ends = trace.segs.iter().skip(1).map(|seg| seg.at).chain(std::iter::once(usize::MAX));
        let nearest = trace
            .segs
            .iter()
            .zip(ends)
            .filter_map(|(seg, end)| {
                let stmt = match seg.src {
                    Src::Text(stmt) | Src::Import(stmt) | Src::Old(_, Carry::Move(stmt) | Carry::Copy(stmt)) => stmt,
                    Src::Old(_, Carry::None) => return None,
                };
                let far = if at < seg.at { seg.at - at } else { at.saturating_sub(end) };
                Some((far, stmt))
            })
            .min();
        nearest.map_or_else(String::new, |(_, stmt)| {
            format!(" (the nearest statement that writes or carries code there: statement {stmt})")
        })
    }

    /// The statements that put an extra comment of a result file there, and those that put
    /// each equal comment: a comment at the end of the line of a node belongs to the node, so
    /// a move carries it, and a statement that writes it again makes a second one.
    fn comment_sources(&self, path: &str, units: &[Unit]) -> String {
        let Some(trace) = self.trace(path) else {
            return String::new();
        };
        let source = |(_, _, line, (start, _)): &Unit| {
            let k = trace.segs.partition_point(|seg| seg.at <= *start).checked_sub(1)?;
            let who = match trace.segs[k].src {
                Src::Text(stmt) => format!("statement {stmt} writes it"),
                Src::Import(stmt) | Src::Old(_, Carry::Move(stmt)) => format!("statement {stmt} moves it with its node"),
                Src::Old(_, Carry::Copy(stmt)) => format!("statement {stmt} copies it"),
                Src::Old(_, Carry::None) => return None,
            };
            Some(format!("result line {line}: {who}"))
        };
        let found: Vec<String> = units.iter().filter_map(source).collect();
        if found.len() < 2 {
            return String::new();
        }
        format!(
            " ({}); a comment at the end of the line of a node belongs to the node, and a move takes it along: one statement must give it",
            found.join("; ")
        )
    }

    /// The trace of the result file `path`, by the old path of the file.
    fn trace(&self, path: &str) -> Option<&crate::trace::Trace> {
        let old = self
            .outcome
            .renames
            .iter()
            .find(|(_, to)| *to == path)
            .map_or(path, |(from, _)| from.as_str());
        self.outcome.traces.get(old)
    }

    /// The statements that change the old item at the place where a copy differs: a copy is
    /// made from the old item, so an edit of a statement outside the copy is not in the copy.
    /// `at` is the result byte of the first token that differs.
    fn copy_sources(&self, path: &str, at: usize) -> String {
        let Some(trace) = self.trace(path) else {
            return String::new();
        };
        let Some(seg) = trace.segs.partition_point(|seg| seg.at <= at).checked_sub(1).map(|k| trace.segs[k]) else {
            return String::new();
        };
        let Src::Old(byte, Carry::Copy(copy)) = seg.src else {
            return String::new();
        };
        let point = byte + at - seg.at;
        let inner = |stmt: usize| std::iter::successors(Some(stmt), |stmt| self.outcome.parents.get(stmt).copied()).any(|outer| outer == copy);
        let outside: BTreeSet<usize> = trace
            .edits
            .iter()
            .filter(|(start, end, stmt, _)| *start <= point && point <= *end && !inner(*stmt))
            .map(|(_, _, stmt, _)| *stmt)
            .collect();
        let names: Vec<String> = outside.iter().map(|stmt| format!("statement {stmt}")).collect();
        if names.is_empty() {
            return String::new();
        }
        format!(
            " (the result has a copy there that statement {copy} makes from the old item; {} changes the old item at this place, and a statement outside a copy does not change the copy: state that edit inside the `copy` too)",
            names.join(", ")
        )
    }
}
