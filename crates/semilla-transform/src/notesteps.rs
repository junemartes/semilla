//! Rule 6 of the quality notes: one shape in many statements of a step.

use std::collections::{BTreeMap, BTreeSet};

use crate::intent::Op;
use crate::lex::Class;
use crate::notes::{Note, NoteRule, Notes};

/// The least count of statements of one step with one shape (rule 6).
const SHAPE_COUNT: usize = 3;
/// The least count of the tokens of a shape that are no hole and no brace (rule 6).
const SHAPE_TOKENS: usize = 2;

/// The statements of one step by their kind and their shape.
type Groups = BTreeMap<(String, Vec<String>), Vec<(usize, Shape)>>;

/// The mark of a name or a literal in a shape: no token of an intent file has it.
const HOLE: &str = "\u{1}";

/// The tokens of the text of a statement, each name and each literal as the mark `HOLE`.
struct Shape {
    tokens: Vec<String>,
    /// The texts at the places of the holes.
    holes: Vec<String>,
    /// For each token: true when a space is before it in the text of the statement.
    spaces: Vec<bool>,
}

impl Shape {
    fn of(text: &str, lang: semilla_syntax::lang::Lang) -> Shape {
        let src = crate::regions::Intent::of(text, lang).src;
        let literal = |text: &str| text.starts_with(|c: char| c.is_ascii_digit() || c == '"' || c == '\'');
        let (tokens, holes) = src.tokens.toks.iter().fold((Vec::new(), Vec::new()), |(mut tokens, mut holes), tok| {
            let hole = tok.class == Class::Ident || (tok.class == Class::Word && literal(&tok.text));
            tokens.push(if hole { HOLE.to_string() } else { tok.text.clone() });
            if hole {
                holes.push(tok.text.clone());
            }
            (tokens, holes)
        });
        let toks = &src.tokens.toks;
        let spaces = (0..toks.len()).map(|i| i > 0 && toks[i - 1].end < toks[i].start).collect();
        Shape { tokens, holes, spaces }
    }

    /// The count of the tokens that are no hole and no brace, or 0 when the first pattern of
    /// the statement has a `…`: such a pattern reads code that the shape does not show.
    fn fixed(&self) -> usize {
        let first = self.tokens.iter().skip_while(|tok| *tok != "{").take_while(|tok| *tok != "}");
        let cut = first.clone().any(|tok| tok == "…" || tok == "$..");
        let fixed = self
            .tokens
            .iter()
            .filter(|tok| ![HOLE, "{", "}", "=", ">"].contains(&tok.as_str()))
            .count();
        if cut { 0 } else { fixed }
    }
}

impl Notes<'_> {
    /// The statements of each step, in the order of the numbers.
    fn by_step(&self) -> BTreeMap<usize, Vec<usize>> {
        self.stmts
            .iter()
            .fold(BTreeMap::new(), |mut steps: BTreeMap<usize, Vec<usize>>, (id, stated)| {
                steps.entry(stated.step).or_default().push(*id);
                steps
            })
    }

    /// Rule 6: three or more statements of one step that edit code by a pattern (`add`,
    /// `remove`, `replace`, `rewrite`, `move`, `wrap`; not a statement that names an item by its
    /// kind and name) and have one shape after each name and each literal becomes a hole, with
    /// at least `SHAPE_TOKENS` other tokens and no `…` in its first pattern. One `rewrite` with
    /// holes can say a group of `replace` and `rewrite` statements; the note of a different
    /// group shows the shape.
    pub(crate) fn one_shape(&self) -> Vec<Note> {
        let pattern = |op: &Op| {
            matches!(
                op,
                Op::Add { .. } | Op::Remove { .. } | Op::Replace { .. } | Op::Rewrite { .. } | Op::Move { .. } | Op::Wrap { .. }
            )
        };
        let groups = self.by_step().into_values().flat_map(|stmts| {
            let shaped = stmts
                .into_iter()
                .filter(|id| pattern(&self.stmts[id].stmt.op))
                .map(|id| (id, Shape::of(self.stmt_text(id), self.stmts[&id].stmt.lang)));
            let groups = shaped
                .filter(|(_, shape)| shape.fixed() >= SHAPE_TOKENS)
                .fold(BTreeMap::new(), |mut groups: Groups, (id, shape)| {
                    groups
                        .entry((self.stmts[&id].stmt.word.clone(), shape.tokens.clone()))
                        .or_default()
                        .push((id, shape));
                    groups
                });
            groups.into_values().filter(|group| group.len() >= SHAPE_COUNT)
        });
        groups.map(|group| self.shape_note(&group)).collect()
    }

    fn shape_note(&self, group: &[(usize, Shape)]) -> Note {
        let (first, shape) = &group[0];
        // Two holes with the same text in each statement of the group get one name.
        let mut names: BTreeMap<Vec<Option<&String>>, String> = BTreeMap::new();
        let text = shape.tokens.iter().enumerate().fold((String::new(), 0), |(mut out, hole), (at, tok)| {
            let shown = if tok == HOLE {
                let values: Vec<Option<&String>> = group.iter().map(|(_, other)| other.holes.get(hole)).collect();
                if values.iter().all(|value| *value == shape.holes.get(hole)) {
                    shape.holes.get(hole).cloned().unwrap_or_default()
                } else {
                    let count = names.len();
                    names.entry(values).or_insert_with(|| format!("$h{}", count + 1)).clone()
                }
            } else {
                tok.clone()
            };
            if shape.spaces.get(at).copied().unwrap_or(false) {
                out.push(' ');
            }
            out.push_str(&shown);
            (out, hole + usize::from(tok == HOLE))
        });
        let sites: Vec<String> = group.iter().filter_map(|(id, _)| self.site(*id)).collect();
        let files: BTreeSet<&str> = sites
            .iter()
            .filter_map(|site| site.rsplit_once(':').map(|(file, _)| file.trim_start_matches("old ")))
            .collect();
        let lines: Vec<String> = group.iter().map(|(id, _)| self.stmts[id].stmt.line.to_string()).collect();
        let many = if files.len() > 1 {
            format!(" in {} files", files.len())
        } else {
            String::new()
        };
        let shown = text.0.trim_end().to_string();
        let trial = self.shape_trial(group, &shown);
        // The note shows the form that `refine` tries, else the shape by the kind of its
        // statements: only a group of `replace` and `rewrite` statements has one statement form.
        let (form, refine) = match trial.first() {
            Some((_, rewrite)) => (
                format!("one `rewrite` with holes can say them: `{rewrite}`"),
                format!("; {}", crate::keptforms::REFINE_LINE),
            ),
            None => (format!("`{shown}`"), String::new()),
        };
        let text = format!(
            "{} statements of this step (intent lines {}) have one shape: {form}; the sites{many}: {}{refine}",
            group.len(),
            lines.join(", "),
            sites.join(", ")
        );
        let mut note = self.note(NoteRule::OneShape, *first, text);
        note.trial = trial;
        note
    }

    /// The forms that say a group of `replace` or `rewrite` statements of one shape as one
    /// `rewrite`: the `rewrite` with the shape at the place of the first statement, and no
    /// text at the place of each other one. Empty for a group of other statements, and for a
    /// group with a confirmation `unlike`.
    fn shape_trial(&self, group: &[(usize, Shape)], shown: &str) -> Vec<crate::convert::Form> {
        let stmt = |id: &usize| self.stmts[id].stmt;
        let two_sided = |id: &usize| matches!(stmt(id).op, Op::Replace { .. } | Op::Rewrite { .. }) && stmt(id).unlike.is_empty();
        let Some((_, rest)) = shown.split_once(' ').filter(|_| group.iter().all(|(id, _)| two_sided(id))) else {
            return Vec::new();
        };
        let span = |id: &usize| self.stmts[id].stmt.span;
        let others = group[1..].iter().map(|(id, _)| (span(id), String::new()));
        std::iter::once((span(&group[0].0), format!("rewrite {rest}"))).chain(others).collect()
    }

    /// The new place of the first token that a statement writes, else the old place of the
    /// first token that it removes.
    fn site(&self, stmt: usize) -> Option<String> {
        let first = |all: &BTreeMap<usize, BTreeMap<String, Vec<usize>>>| {
            let (file, list) = all.get(&stmt)?.iter().next()?;
            Some((file.clone(), *list.first()?))
        };
        (first(&self.effects.made).map(|(file, i)| self.place(false, (&file, i), false)))
            .or_else(|| first(&self.effects.removed).map(|(file, i)| self.place(true, (&file, i), false)))
    }
}
