//! The inner compare of a restructured body (design 38.2).
//!
//! A body can get a new form: the statements of a closure (`data.with_mut(|shared| { … })`)
//! become statements of the function body. The diff then gives one "deleted statement" fact and
//! some "added" facts. The reader must not compare the long texts by eye. This module compares
//! the inner statements of one side with the statements of the other side, and it adds the
//! result to the fact texts.

use semilla_core::Fact;
use semilla_syntax::Edit;
use semilla_syntax::rs::{AstNode, SyntaxNode, WalkEvent, ast};
use semilla_syntax::tree::CHILD_MARK;
use semilla_syntax::tt::compare_text;

/// The smallest similarity of two statements (equal tokens / tokens of the longer statement)
/// for the text "except: …".
const SIMILAR: f64 = 0.6;

/// One statement: its token text (for the compare) and its source text on one line (for the
/// fact text).
#[derive(Clone)]
struct Stmt {
    tokens: Vec<String>,
    source: String,
}

/// A statement fact of one side: the fact, the statement, its inner statements, and its anchor.
struct Side {
    fact: usize,
    stmt: Stmt,
    inner: Vec<Stmt>,
    anchor: Option<semilla_core::Anchor>,
}

/// Parses one statement. `None` if the text is not exactly one statement.
fn parse(text: &str) -> Option<(Stmt, Vec<Stmt>)> {
    let wrapped = format!("{{\n{text}\n}}");
    let block = semilla_syntax::rs::parse_block(&wrapped)?;
    let [stmt] = &semilla_syntax::rs::statements(&block.stmt_list()?)[..] else {
        return None;
    };
    let make = |stmt: &SyntaxNode| -> Option<Stmt> {
        let mut words: Vec<String> = compare_text(stmt).split_whitespace().map(str::to_string).collect();
        // An assignment has the value `()`: with or without `;` at its end, it is the same
        // statement (a tail `acc = x` and `acc = x;` in a block).
        let assign = |expr: Option<ast::Expr>| matches!(expr, Some(ast::Expr::BinExpr(binary)) if matches!(binary.op_kind(), Some(ast::BinaryOp::Assignment { .. })));
        if let Some(expr_stmt) = ast::ExprStmt::cast(stmt.clone())
            && expr_stmt.semicolon_token().is_some()
            && assign(expr_stmt.expr())
        {
            words.pop();
        }
        let source = semilla_syntax::rs::display_syntax(stmt);
        (!source.is_empty()).then_some(Stmt { tokens: words, source })
    };
    // The inner statements: the statements of each block in the statement that is not in a
    // different inner block (a closure body, a plain block, an `unsafe` block, a branch), and
    // not in an inner item.
    let mut inner: Vec<SyntaxNode> = Vec::new();
    let mut walk = stmt.preorder();
    while let Some(event) = walk.next() {
        let WalkEvent::Enter(node) = event else { continue };
        if ast::Item::can_cast(node.kind()) {
            walk.skip_subtree();
        } else if let Some(list) = ast::StmtList::cast(node) {
            inner.extend(semilla_syntax::rs::statements(&list));
            walk.skip_subtree();
        }
    }
    let inner = inner.iter().map(make).collect::<Option<Vec<Stmt>>>()?;
    Some((make(stmt)?, inner))
}

/// The share of equal tokens of two statements (the longest common subsequence), from 0 to 1.
fn similarity(a: &[String], b: &[String]) -> f64 {
    let (n, m) = (a.len(), b.len());
    if n == 0 || m == 0 || n * m > 1_000_000 {
        return 0.0;
    }
    let mut row = vec![0usize; m + 1];
    for token in a {
        let mut diagonal = 0;
        for (j, other) in b.iter().enumerate() {
            let up = row[j + 1];
            row[j + 1] = if token == other { diagonal + 1 } else { up.max(row[j]) };
            diagonal = up;
        }
    }
    crate::num::count_f64(row[m]) / crate::num::count_f64(n.max(m))
}

/// The head of a statement for a fact text: `data.with_mut(▫)`, or the first words.
fn head(source: &str) -> String {
    let start: String = source.chars().take_while(|c| *c != '(' && *c != '{' && *c != '|').collect();
    let start = start.trim_end();
    if !start.is_empty() && start.chars().count() <= 40 && source[start.len()..].trim_start().starts_with('(') {
        return format!("{start}({CHILD_MARK})");
    }
    // The name of a statement that has its own fact with the full text (design 54.7): the
    // child mark is in place of the part that the own fact shows.
    let line = semilla_syntax::tree::one_line(source);
    if line.chars().count() <= 40 {
        return line;
    }
    let mut name = String::new();
    for word in line.split(' ') {
        if name.chars().count() + word.chars().count() > 40 {
            break;
        }
        name.push_str(word);
        name.push(' ');
    }
    format!("{name}{CHILD_MARK}")
}

/// Inserts `text` in a fact description before the place (" at `…`"), or at the end.
fn insert(fact: &mut Fact, text: &str) {
    let place = fact
        .at
        .as_ref()
        .map(|at| format!(" at `{at}`"))
        .filter(|place| fact.description.ends_with(place.as_str()));
    match place {
        Some(place) => {
            let cut = fact.description.len() - place.len();
            fact.description = format!("{}{text}{place}", &fact.description[..cut]);
        }
        None => fact.description.push_str(text),
    }
}

/// The statement facts of one body. `added`: true for the added statements.
fn sides(edits: &[Edit], fact_of: &[Option<usize>], facts: &[Fact], start: usize, added: bool) -> Vec<(String, Side)> {
    let mut out = Vec::new();
    for (fact, entry) in facts.iter().enumerate().skip(start) {
        if entry.part != "edit" || entry.spotlight {
            continue;
        }
        let indexes: Vec<usize> = (0..edits.len()).filter(|&i| fact_of[i] == Some(fact)).collect();
        let [index] = indexes[..] else { continue };
        let edit = &edits[index];
        let empty = |text: &Option<String>| text.as_deref().is_none_or(|text| text.trim().is_empty());
        let text = if added && empty(&edit.text_before) && !empty(&edit.text_after) {
            edit.source_after.as_ref().or(edit.text_after.as_ref())
        } else if !added && !empty(&edit.text_before) && empty(&edit.text_after) {
            edit.source_before.as_ref().or(edit.text_before.as_ref())
        } else {
            None
        };
        let Some((stmt, inner)) = text.and_then(|text| parse(text)) else {
            continue;
        };
        let Some(body) = entry.at.as_ref().map(|at| at.item.clone()) else {
            continue;
        };
        let anchor = if added { edit.after.clone() } else { edit.before.clone() };
        out.push((body, Side { fact, stmt, inner, anchor }));
    }
    out
}

/// Adds the inner compare to the statement facts of each body (design 38.2). The facts from
/// `start` on are the edit facts of this step.
pub(crate) fn compare(edits: &[Edit], fact_of: &[Option<usize>], facts: &mut [Fact], start: usize) {
    let added = sides(edits, fact_of, facts, start, true);
    let deleted = sides(edits, fact_of, facts, start, false);
    let mut done = vec![false; facts.len()];
    // The deleted side with inner statements first (the body of a closure becomes the body of
    // the function), then the added side (the statements go into a new closure).
    for (outer, flat, gone) in [(&deleted, &added, "deleted"), (&added, &deleted, "added")] {
        let mut matches = InnerMatch::new(edits, outer, flat, gone);
        for equal in [true, false] {
            matches.match_pass(equal, &done);
        }
        matches.write(facts, &mut done);
    }
}

/// The match of the inner statements of the statements of one side (`outer`) to the flat
/// statements of the other side (`flat`).
struct InnerMatch<'a> {
    outer: &'a [(String, Side)],
    flat: &'a [(String, Side)],
    /// The side of the outer statements: "deleted" or "added".
    gone: &'static str,
    /// The name of a flat statement in a fact text.
    other: &'static str,
    /// The match of each inner statement: (outer, inner) → the flat fact and the equal mark.
    found: Vec<Vec<Option<(usize, bool)>>>,
    /// The flat statements with a match.
    used: Vec<bool>,
    /// An inner statement that the statement mapper moved to a different place (design 41).
    moved: Vec<Vec<bool>>,
}

impl<'a> InnerMatch<'a> {
    fn new(edits: &[Edit], outer: &'a [(String, Side)], flat: &'a [(String, Side)], gone: &'static str) -> Self {
        let other = if gone == "deleted" {
            "an added statement"
        } else {
            "a deleted statement"
        };
        let found: Vec<Vec<Option<(usize, bool)>>> = outer.iter().map(|(_, side)| vec![None; side.inner.len()]).collect();
        let used = vec![false; flat.len()];
        let moved: Vec<Vec<bool>> = outer.iter().map(|(_, side)| moved_inner(edits, side, gone)).collect();
        Self {
            outer,
            flat,
            gone,
            other,
            found,
            used,
            moved,
        }
    }

    /// One pass of the match: each flat statement takes its best inner statement. The first
    /// pass takes only an equal text.
    fn match_pass(&mut self, equal: bool, done: &[bool]) {
        for (f, (body, side)) in self.flat.iter().enumerate() {
            if self.used[f] || done[side.fact] {
                continue;
            }
            if let Some((o, i, _)) = self.best_inner(body, side, equal, done) {
                self.found[o][i] = Some((f, equal));
                self.used[f] = true;
            }
        }
    }

    /// The inner statement of the same body with the best score for one flat statement.
    fn best_inner(&self, body: &str, side: &Side, equal: bool, done: &[bool]) -> Option<(usize, usize, f64)> {
        let mut best: Option<(usize, usize, f64)> = None;
        let candidates = self
            .outer
            .iter()
            .enumerate()
            .filter(|(_, (outer_body, outer_side))| outer_body == body && !done[outer_side.fact])
            .flat_map(|(o, (_, outer_side))| outer_side.inner.iter().enumerate().map(move |(i, inner)| (o, i, inner)))
            .filter(|(o, i, _)| self.found[*o][*i].is_none() && !self.moved[*o][*i]);
        for (o, i, inner) in candidates {
            let score = if inner.tokens == side.stmt.tokens {
                1.0
            } else if equal || inner.tokens.first() != side.stmt.tokens.first() {
                continue;
            } else {
                similarity(&inner.tokens, &side.stmt.tokens)
            };
            if (equal || score >= SIMILAR) && best.is_none_or(|(_, _, s)| score > s) {
                best = Some((o, i, score));
            }
        }
        best
    }

    /// Writes the texts of the match into the facts of each outer statement and of each matched
    /// flat statement.
    fn write(&self, facts: &mut [Fact], done: &mut [bool]) {
        for (o, (_, side)) in self.outer.iter().enumerate() {
            self.write_outer(o, side, facts, done);
        }
    }

    /// Writes the texts of one outer statement with a match or a moved inner statement.
    fn write_outer(&self, o: usize, side: &Side, facts: &mut [Fact], done: &mut [bool]) {
        let gone = self.gone;
        let (found, flat) = (&self.found, self.flat);
        if found[o].iter().all(Option::is_none) && self.moved[o].iter().all(|m| !m) {
            return;
        }
        let name = head(&side.stmt.source);
        for (i, matched) in found[o].iter().enumerate() {
            let Some((f, equal)) = matched else { continue };
            let target = flat[*f].1.fact;
            let inner = &side.inner[i];
            let text = if *equal {
                format!(" (the same text as an inner statement of the {gone} `{name}`)")
            } else {
                let (old, new) = crate::edits::sides(&inner.source, &flat[*f].1.stmt.source);
                if gone == "deleted" {
                    format!(" (an inner statement of the {gone} `{name}`, except: `{old}` → `{new}`)")
                } else {
                    format!(" (an inner statement of the {gone} `{name}`, except: `{new}` → `{old}`)")
                }
            };
            insert(&mut facts[target], &text);
            done[target] = true;
        }
        insert(&mut facts[side.fact], &self.summary(o, side));
        done[side.fact] = true;
    }

    /// The text of the inner statements of one outer statement.
    fn summary(&self, o: usize, side: &Side) -> String {
        let (found, other) = (&self.found, self.other);
        let equal = found[o].iter().filter(|m| m.is_some_and(|(_, equal)| equal)).count();
        let changed = found[o].iter().filter(|m| m.is_some_and(|(_, equal)| !equal)).count();
        let move_count = self.moved[o].iter().filter(|m| **m).count();
        let missing: Vec<&Stmt> = side
            .inner
            .iter()
            .zip(&found[o])
            .zip(&self.moved[o])
            .filter(|((_, m), is_moved)| m.is_none() && !**is_moved)
            .map(|((stmt, _), _)| stmt)
            .collect();
        if changed == 0 && missing.is_empty() && move_count == 0 {
            return format!(" (each inner statement is {other} of the body, with the same text)");
        }
        if changed == 0 && missing.is_empty() && equal == 0 {
            return " (each inner statement is a moved statement of the body)".to_string();
        }
        let mut parts = Vec::new();
        if move_count > 0 {
            parts.push(format!("{move_count} moved to a different place"));
        }
        if equal > 0 {
            parts.push(format!("{equal} with the same text as {other}"));
        }
        if changed > 0 {
            parts.push(format!("{changed} with a change in {other}"));
        }
        if !missing.is_empty() {
            // Design 54.7: each statement, with its full text.
            let names: Vec<String> = missing
                .iter()
                .map(|stmt| format!("`{}`", semilla_syntax::tree::one_line(&stmt.source)))
                .collect();
            parts.push(format!("{} not in {other}: {}", missing.len(), names.join(", ")));
        }
        format!(" (inner statements: {})", parts.join("; "))
    }
}

/// The marks of the inner statements of one statement that the statement mapper moved to a
/// different place (design 41): a move edit whose place on this side is inside the statement.
fn moved_inner(edits: &[Edit], side: &Side, gone: &str) -> Vec<bool> {
    let mut moved = vec![false; side.inner.len()];
    let Some(anchor) = &side.anchor else { return moved };
    let mut texts: Vec<Vec<String>> = edits
        .iter()
        .filter(|edit| matches!(edit.refactor, Some(semilla_syntax::Refactor::Moved { .. })))
        .filter_map(|edit| {
            let place = if gone == "deleted" {
                edit.before.as_ref()?
            } else {
                edit.after.as_ref()?
            };
            let text = if gone == "deleted" {
                edit.text_before.as_ref()?
            } else {
                edit.text_after.as_ref()?
            };
            (place.item == anchor.item && place.path.len() > anchor.path.len() && place.path.starts_with(&anchor.path))
                .then(|| text.split_whitespace().map(str::to_string).collect())
        })
        .collect();
    let bare = |tokens: &[String]| tokens.iter().filter(|token| *token != ";").cloned().collect::<Vec<_>>();
    for (i, inner) in side.inner.iter().enumerate() {
        if let Some(at) = texts.iter().position(|text| bare(text) == bare(&inner.tokens)) {
            texts.remove(at);
            moved[i] = true;
        }
    }
    moved
}
