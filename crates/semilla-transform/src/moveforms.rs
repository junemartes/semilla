//! The forms of a move for the open warnings of the similarity (see "The forms of a move" in
//! `README.md`).
//!
//! - A run of old code that one statement removes and a different statement writes again:
//!   - [`MoveKind::Node`]: the remover is `remove { X }`, and the writer is `add { Y } after
//!     { A }` (or `before`): one `move { X } to after { A }` takes the place of the two. It
//!     goes after the outer statement of the writer (its anchor can be in code that the outer
//!     statement moves), else at the place of the writer, else at the place of the remover.
//!   - [`MoveKind::Let`]: the remover is `replace { E } => { a }`, and the writer is `add {
//!     let a = …; }` (JavaScript: also `const` and `var`; Python: `a = …`): the remover becomes `move { E } => { a } to let a`, and the writer goes.
//!   - [`MoveKind::Into`]: the writer is an `add` that writes the run one time: the run in it
//!     becomes the hole `$moved`, and the inner statement `move { RUN } to $moved` fills it.
//!     When a `…` of the writer holds the run, the writer gets the new code of its one run of
//!     made tokens, with `{ … }` for each block that holds no token of the run.
//! - A whole thing similar to a thing at a different place: the restated form of the pair
//!   ([`MoveKind::Restated`], see [`crate::restate`]).
//!
//! `refine` proves each form: the check accepts the file with it, and the warning of its pair
//! is closed with no new open warning.

use semilla_syntax::lang::{Lang, marks};

use std::collections::BTreeMap;

use crate::convert::Form;
use crate::intent::{Op, Stmt};
use crate::layout::Levels;
use crate::mapcount::Sides;
use crate::restate::Restated;
use crate::source::Source;
use crate::stmttokens::{At, StmtTokens};
use crate::warnings::Warning;

/// The kind of a form of a move.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum MoveKind {
    /// A node that one statement removes and a second one adds: one `move` to the anchor.
    Node,
    /// An expression that becomes a new `let`: `move { E } => { a } to let a`.
    Let,
    /// Old code that goes into new code of an `add`: a hole and an inner `move { … } to $x`.
    Into,
    /// The restated form of a pair of similar whole things.
    Restated,
}

/// A form of a move for one open warning.
#[derive(Clone, Debug)]
pub(crate) struct MoveForm {
    /// The key of the warning (see [`Warning::key`]).
    pub(crate) key: WarningKey,
    pub(crate) kind: MoveKind,
    /// The edits of the intent file: each at the byte range of a statement.
    pub(crate) forms: Vec<Form>,
}

/// A warning by its pair of places: true for a run, the new place, and the old place.
pub(crate) type WarningKey = (bool, (String, usize), (String, usize));

/// The tokens of the text of one statement.
struct Written<'t> {
    text: &'t str,
    src: Source,
}

impl Written<'_> {
    /// The tokens of a part of the intent file whose code has the language `lang`.
    fn of(text: &str, lang: Lang) -> Written<'_> {
        Written {
            text,
            src: crate::regions::Intent::of(text, lang).src,
        }
    }

    /// The text of token `k`, or nothing.
    fn word(&self, k: usize) -> &str {
        self.src.tokens.toks.get(k).map_or("", |tok| tok.text.as_str())
    }

    /// The byte range of the token tree that starts at token `k`: a `{ … }` block.
    fn block(&self, k: usize) -> Option<(usize, usize)> {
        let toks = &self.src.tokens.toks;
        (toks.get(k)?.text == "{").then_some(())?;
        let end = self.src.tokens.tree_end[k];
        Some((toks[k].start, toks.get(end.checked_sub(1)?)?.end))
    }

    /// The index of the token after the block that starts at token `k`.
    fn after(&self, k: usize) -> usize {
        self.src.tokens.tree_end.get(k).copied().unwrap_or(k + 1)
    }

    /// The byte range of the one place of the token texts `run` in the text, when they occur
    /// exactly one time.
    fn once(&self, run: &[&str]) -> Option<(usize, usize)> {
        let toks = &self.src.tokens.toks;
        let fits = |at: &usize| {
            run.iter()
                .enumerate()
                .all(|(k, text)| toks.get(at + k).is_some_and(|tok| tok.text == *text))
        };
        let mut found = (0..toks.len()).filter(fits);
        let first = found.next()?;
        found.next().is_none().then(|| (toks[first].start, toks[first + run.len() - 1].end))
    }
}

impl MoveForm {
    /// The line of `refine` for the form: its kind and the place of its warning.
    pub(crate) fn line(&self) -> String {
        let kind = match self.kind {
            MoveKind::Node => "move of a node",
            MoveKind::Let => "move into a new `let`",
            MoveKind::Into => "move into new code",
            MoveKind::Restated => "restated pair",
        };
        let (_, (file, line), (old, old_line)) = &self.key;
        format!("refine: the form of a move ({kind}) closes the warning at {file}:{line} (old {old}:{old_line})")
    }
}

impl Warning {
    /// The key of the warning: true for a run, the new place, and the old place.
    pub(crate) fn key(&self) -> WarningKey {
        (self.run, self.at.clone(), self.other_at.clone())
    }
}

impl StmtTokens<'_> {
    /// The forms of a move of each open warning (see the module doc), in the order of the
    /// warnings. No trial runs here.
    pub(crate) fn move_forms(&self, warnings: &[Warning], (stmts, restated, sides): (&[&Stmt], &[Restated], &Sides)) -> Vec<MoveForm> {
        let open = warnings.iter().filter(|warning| warning.open());
        open.flat_map(|warning| {
            let forms = if warning.run {
                self.run_forms(warning, (stmts, sides))
            } else {
                StmtTokens::restated_forms(warning, restated)
            };
            forms.into_iter().map(|(kind, forms)| MoveForm {
                key: warning.key(),
                kind,
                forms,
            })
        })
        .collect()
    }

    /// The forms of a run warning: each kind whose shape the two statements have.
    fn run_forms(&self, warning: &Warning, (stmts, sides): (&[&Stmt], &Sides)) -> Vec<(MoveKind, Vec<Form>)> {
        let by_id: BTreeMap<usize, &Stmt> = stmts.iter().map(|stmt| (stmt.id, *stmt)).collect();
        let (Some(writer), Some(remover)) = (by_id.get(&warning.stmt), warning.remover.and_then(|id| by_id.get(&id))) else {
            return Vec::new();
        };
        if !(writer.unlike.is_empty() && remover.unlike.is_empty()) {
            return Vec::new();
        }
        let outer = stmts
            .iter()
            .filter(|stmt| stmt.id != writer.id && stmt.span.0 <= writer.span.0 && writer.span.1 <= stmt.span.1)
            .min_by_key(|stmt| stmt.span.1 - stmt.span.0);
        let made = sides.made.get(&writer.id).map_or(&[][..], Vec::as_slice);
        let nodes = self
            .node_forms((remover, writer), outer.copied())
            .into_iter()
            .map(|forms| (MoveKind::Node, forms));
        let lets = self.let_form((remover, writer)).map(|forms| (MoveKind::Let, forms));
        let into = self.hole_form(warning, (writer, made)).map(|forms| (MoveKind::Into, forms));
        nodes.chain(lets).chain(into).collect()
    }

    /// [`MoveKind::Node`]: `remove { X }` and `add { Y } after { A }` with no inner block; the
    /// forms at each place of the module doc, in that order.
    fn node_forms(&self, (remover, writer): (&Stmt, &Stmt), outer: Option<&Stmt>) -> Vec<Vec<Form>> {
        let (Op::Remove { .. }, Op::Add { at: Some(_), inner, .. }) = (&remover.op, &writer.op) else {
            return Vec::new();
        };
        let gone = Written::of(self.stmt_text(remover), remover.lang);
        let block = gone
            .block(1)
            .filter(|_| inner.is_empty() && gone.word(0) == "remove" && gone.after(1) == gone.src.tokens.toks.len());
        let added = Written::of(self.stmt_text(writer), writer.lang);
        let anchor = added.after(1);
        let word = added.word(anchor);
        let fits = added.word(0) == "add" && matches!(word, "after" | "before") && added.after(anchor + 1) == added.src.tokens.toks.len();
        let Some((lo, hi)) = block.filter(|_| fits) else {
            return Vec::new();
        };
        let rest = &added.text[added.src.tokens.toks[anchor].start..];
        let form = format!("move {} to {rest}", &gone.text[lo..hi]);
        let flat = (!form.contains("//")).then(|| form.split_whitespace().collect::<Vec<&str>>().join(" "));
        let refine = crate::refine::Refine {
            text: self.text,
            lang: self.lang(),
        };
        let after_outer = outer.zip(flat).map(|(outer, flat)| {
            let depth = refine.indent(outer.span.0).len() / refine.step().len();
            vec![
                ((outer.span.1, outer.span.1), format!("\n{}{flat}", " ".repeat(8 * depth))),
                (self.line_span(writer.span), String::new()),
                (self.line_span(remover.span), String::new()),
            ]
        });
        let at_writer = vec![
            (writer.span, self.refine_layout(writer.span.0, &form)),
            (self.line_span(remover.span), String::new()),
        ];
        let at_remover = vec![
            (remover.span, self.refine_layout(remover.span.0, &form)),
            (self.line_span(writer.span), String::new()),
        ];
        after_outer.into_iter().chain([at_writer, at_remover]).collect()
    }

    /// [`MoveKind::Let`]: `replace { E } => { a }` and `add { let a = …; }`, or the statement
    /// that declares `a` in the language of the code.
    fn let_form(&self, (remover, writer): (&Stmt, &Stmt)) -> Option<Vec<Form>> {
        let (Op::Replace { inner, .. }, Op::Add { .. }) = (&remover.op, &writer.op) else {
            return None;
        };
        inner.is_empty().then_some(())?;
        let replace = Written::of(self.stmt_text(remover), remover.lang);
        let arrow = replace.after(1);
        let new = (replace.word(arrow), replace.word(arrow + 1), replace.word(arrow + 2));
        // The lexer of a text with no tree around it gives `=>` as `=` and `>`.
        let open = match new {
            ("=>", "{", _) => arrow + 1,
            ("=", ">", "{") => arrow + 2,
            _ => return None,
        };
        let name = replace.word(open + 1);
        let one = replace.after(open) == open + 3 && replace.after(open) == replace.src.tokens.toks.len();
        let added = Written::of(self.stmt_text(writer), writer.lang);
        let head = (added.word(2), added.word(3));
        let declares = match writer.lang {
            Lang::Rust => head == ("let", name),
            Lang::Python => head == (name, "="),
            _ => matches!(head.0, "const" | "let" | "var") && head.1 == name,
        };
        (one && added.word(0) == "add" && declares).then_some(())?;
        let form = format!("move{} to let {name}", &replace.text["replace".len()..]);
        Some(vec![
            (remover.span, self.refine_layout(remover.span.0, &form)),
            (self.line_span(writer.span), String::new()),
        ])
    }

    /// [`MoveKind::Into`]: an `add` with no inner block that writes the run one time, or
    /// whose one run of made tokens holds it.
    fn hole_form(&self, warning: &Warning, (writer, made): (&Stmt, &[At])) -> Option<Vec<Form>> {
        let Op::Add { inner, .. } = &writer.op else {
            return None;
        };
        let ((lo, hi), new) = warning.bytes?;
        let from = self.source(true, &warning.other_at.0)?;
        let old = from.tokens.text.get(lo..hi)?;
        // A line comment in the run ends its line: the run stays on one line only with none.
        (inner.is_empty() && !old.contains(from.lang.line_comment())).then_some(())?;
        let layout = marks::has_mark(old);
        let old = marks::render(from.lang, old);
        let run = Source::part(&old, from.lang);
        let texts: Vec<&str> = run.tokens.toks.iter().map(|tok| tok.text.as_str()).collect();
        let added = Written::of(self.stmt_text(writer), writer.lang);
        let name = ["$moved", "$moved1", "$moved2"].into_iter().find(|name| !added.text.contains(name))?;
        // The line breaks of a run of statements with no `;` are a part of its code.
        let flat = if layout {
            format!("\n{}\n", old.trim())
        } else {
            old.split_whitespace().collect::<Vec<&str>>().join(" ")
        };
        let inner = format!(" {{ move {{ {flat} }} to {name} }}");
        if let Some((a, b)) = added.once(&texts) {
            let form = format!("{}{name}{}{inner}", &added.text[..a], &added.text[b..]);
            return Some(vec![(writer.span, self.refine_layout(writer.span.0, &form))]);
        }
        (added.word(0) == "add").then_some(())?;
        let (_, close) = added.block(1)?;
        let code = self.made_code(made, (&warning.at.0, new), name)?;
        let form = format!("add {{ {code} }}{}{inner}", &added.text[close..]);
        Some(vec![(writer.span, form)])
    }

    /// The new code of one run of made tokens in the layout of `refine`, with `name` in place
    /// of the run at the bytes `run` of the new file, and `{ … }` for each block that holds no
    /// byte of the run. `None` when the made tokens are no one run, or the run is not in them.
    fn made_code(&self, made: &[At], (file, (lo, hi)): (&str, (usize, usize)), name: &str) -> Option<String> {
        let src = self.source(false, file)?;
        let toks = &src.tokens.toks;
        let (first, last) = (made.first()?, made.last()?);
        // A separator that only the layout gives is in no statement: it ends no run.
        let ends = src.layout_ends();
        let count = made.iter().filter(|at| !ends.contains(&at.1)).count();
        let one = made.iter().all(|at| at.0 == file) && (first.1..=last.1).filter(|k| !ends.contains(k)).count() == count;
        let start = (first.1..=last.1).find(|k| toks[*k].start == lo)?;
        let end = (start..=last.1).find(|k| toks[*k].end == hi)?;
        one.then_some(())?;
        let holds = |k: usize| k <= start && end < src.tokens.tree_end[k];
        let mut out = String::new();
        let mut k = first.1;
        while k <= last.1 {
            if k > first.1 {
                out.push_str(&src.tokens.text[toks[k - 1].end..toks[k].start]);
            }
            let close = src.tokens.tree_end[k];
            if k == start {
                out.push_str(name);
                k = end + 1;
            } else if toks[k].text == "{" && close > k + 2 && close <= last.1 + 1 && !holds(k) {
                let mark = |k: usize| {
                    if src.tokens.is_mark(k) {
                        &src.tokens.text[toks[k].start..toks[k].end]
                    } else {
                        ""
                    }
                };
                let layout = if src.tokens.is_mark(k) { "\n…\n" } else { "{ … }" };
                out.extend([mark(k), layout, mark(close - 1)]);
                k = close;
            } else {
                out.push_str(&src.tokens.text[toks[k].start..toks[k].end]);
                k += 1;
            }
        }
        let layout = src.lang == Lang::Python && marks::has_mark(&out);
        let out = marks::render(src.lang, &out);
        let column = if layout { 0 } else { src.tokens.column(toks[first.1].start) };
        let levels = Levels::of(src.lang, column, out.lines().skip(1).filter(|line| !line.trim().is_empty()));
        let mut lines = out.lines();
        let head = lines.next()?.to_string();
        let rest = lines.map(|line| {
            let depth = 1 + levels.depth(line);
            format!("{}{}", " ".repeat(8 * depth), line.trim_start())
        });
        Some(std::iter::once(head).chain(rest).collect::<Vec<String>>().join("\n"))
    }

    /// [`MoveKind::Restated`]: the restated form of the pair of a whole thing.
    fn restated_forms(warning: &Warning, restated: &[Restated]) -> Vec<(MoveKind, Vec<Form>)> {
        let labels = if warning.added {
            (&warning.other, &warning.thing)
        } else {
            (&warning.thing, &warning.other)
        };
        let found = restated.iter().find(|pair| (&pair.labels.0, &pair.labels.1) == labels);
        let edits = found.and_then(|pair| pair.edits.as_ref().ok());
        edits.map(|edits| (MoveKind::Restated, edits.clone())).into_iter().collect()
    }

    /// The text of a statement in the intent file.
    fn stmt_text(&self, stmt: &Stmt) -> &str {
        &self.text[stmt.span.0..stmt.span.1]
    }

    /// The span of a statement with the white space before it on its line and the line break
    /// after it, when the statement is alone on its line: an empty form then takes the line.
    fn line_span(&self, (lo, hi): (usize, usize)) -> (usize, usize) {
        let start = self.text[..lo].rfind('\n').map_or(0, |k| k + 1);
        let end = self.text[hi..].find('\n').map_or(self.text.len(), |k| hi + k + 1);
        let alone = self.text[start..lo].trim().is_empty() && self.text[hi..end].trim().is_empty();
        if alone { (start, end) } else { (lo, hi) }
    }
}
