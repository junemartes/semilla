//! The restated form of a pair of similar whole things (see "The similarity by place" in
//! `README.md`): the statements of the file that remove the old thing and add the new thing
//! give their place to one statement that states the change, the move, or the copy.
//!
//! - In the same gap (class i-same): `replace { OLD } => { NEW }`.
//! - At a different place, with the old thing removed: `move { OLD } to file "P" { replace {
//!   OLD } => { NEW } }`, where P is the file of the new thing.
//! - With an old thing that stays: `copy KIND NAME to NAME { replace { OLD } => { NEW } }` (an
//!   item with a name only).
//!
//! The command `restate` writes the trial file of each pair; `refine` then aligns the two
//! sides of each written `replace`.

use std::collections::BTreeMap;

use crate::holes::Ref;
use crate::intent::{Entry, Op, Parser, Stmt};
use crate::similar::{Rule, Similar};
use crate::stmttokens::StmtTokens;
use crate::trace::Prov;

/// One edit of the text of an intent file: the byte range and the new text.
pub type TextEdit = ((usize, usize), String);

/// A pair of similar whole things above the limit of a rule, and its restated form.
#[derive(Clone, Debug)]
pub struct Restated {
    /// The class of the pair ([`crate::similar::CLASSES`]).
    pub class: usize,
    /// The group of the kind of the things ([`Similar::group_of`]).
    pub group: &'static str,
    pub kind: String,
    /// The count of the tokens of the larger of the two things.
    pub tokens: usize,
    pub percent: usize,
    /// The label of the old thing and of the new thing.
    pub labels: (String, String),
    /// The edits of the intent file that put the form in place of the statements, or why no
    /// form is written.
    pub edits: Result<Vec<TextEdit>, String>,
}

impl Restated {
    /// The text of an intent file with the edits of the given pairs; a pair whose edits
    /// overlap the edits of a pair before it is left out. Returns the text and the count of
    /// the pairs left out.
    #[must_use]
    pub fn apply(text: &str, pairs: &[&Restated]) -> (String, usize) {
        // The kept edits by their first byte; they do not overlap, so an edit overlaps a kept
        // edit only when the kept edit that starts last before its end ends after its start.
        let mut kept: BTreeMap<usize, (usize, &str)> = BTreeMap::new();
        let skipped = pairs
            .iter()
            .filter_map(|pair| pair.edits.as_ref().ok())
            .filter(|edits| {
                let free = edits
                    .iter()
                    .all(|((lo, hi), _)| kept.range(..*hi.max(&(lo + 1))).next_back().is_none_or(|(_, (end, _))| end <= lo));
                if free {
                    kept.extend(edits.iter().map(|((lo, hi), new)| (*lo, (*hi, new.as_str()))));
                }
                !free
            })
            .count();
        let text = kept.iter().rev().fold(text.to_string(), |mut text, (lo, (hi, new))| {
            text.replace_range(*lo..*hi, new);
            text
        });
        (text, skipped)
    }
}

/// The statement of each side of a pair: the statement that removes the old thing and the one
/// that adds the new thing (`None` for a thing that no statement writes).
type Writers = (Option<usize>, Option<usize>);

impl StmtTokens<'_> {
    /// The pairs of the whole things above the limit of [`Rule::Each`], each one time, in the
    /// order of the things, with the restated form of each.
    pub(crate) fn restated(&self, things: &[Similar]) -> Vec<Restated> {
        let entries = Parser::parse(self.text, self.lang());
        let mut stmts = Vec::new();
        Entry::stmts(&entries, &mut stmts);
        let by_id: BTreeMap<usize, &Stmt> = stmts.into_iter().map(|stmt| (stmt.id, stmt)).collect();
        let writer: BTreeMap<(bool, &Ref), usize> = things.iter().map(|thing| ((thing.added, &thing.el), thing.stmt)).collect();
        // A comment that stands alone (a JSDoc comment over an empty line) has no code: it stays out
        // of the form, and the form needs no place for it.
        let code = things.iter().filter(|thing| thing.tokens > 0);
        let counts = code.fold(BTreeMap::new(), |mut map: BTreeMap<usize, usize>, thing| {
            *map.entry(thing.stmt).or_insert(0) += 1;
            map
        });
        let mut seen = std::collections::BTreeSet::new();
        things
            .iter()
            .filter_map(|thing| {
                let class = thing.refused(Rule::Each)?;
                let best = thing.best[class].as_ref()?;
                let (old, new) = if thing.added { (&best.el, &thing.el) } else { (&thing.el, &best.el) };
                if !seen.insert((old.clone(), new.clone())) {
                    return None;
                }
                let writers = (writer.get(&(false, old)).copied(), writer.get(&(true, new)).copied());
                let edits = self.pair_edits(class, (old, new), writers, (&by_id, &counts));
                let labels = if thing.added {
                    (best.label.clone(), thing.label.clone())
                } else {
                    (thing.label.clone(), best.label.clone())
                };
                Some(Restated {
                    class,
                    group: thing.group,
                    kind: thing.kind.clone(),
                    tokens: thing.tokens.max(best.tokens),
                    percent: thing.percent(class)?,
                    labels,
                    edits,
                })
            })
            .collect()
    }

    /// The restated form of a pair (see the module doc), or why there is none.
    pub(crate) fn restated_form(&self, class: usize, (old, new): (&Ref, &Ref)) -> Result<String, String> {
        let code = |side: bool, at: &Ref| {
            self.code_of(side, at)
                .ok_or_else(|| "a whole file: no form of a file is written".to_string())
        };
        let (x, y) = (code(true, old)?, code(false, new)?);
        let replace = format!("replace {{ {x} }} => {{ {y} }}");
        let old_stays = self
            .pairs
            .map
            .images
            .get(&old.0)
            .zip(self.el_of(true, old))
            .is_some_and(|(images, el)| images.0[el.lo].is_some());
        let new_kept = self
            .pairs
            .map
            .toks
            .get(&new.0)
            .zip(self.el_of(false, new))
            .is_some_and(|(toks, el)| matches!(toks.0[el.lo], Prov::Old { .. }));
        match (class, old_stays, new_kept) {
            (0, ..) => Ok(replace),
            (_, false, false) => Ok(format!("move {{ {x} }} to file \"{}\" {{ {replace} }}", new.0)),
            (_, true, false) => {
                let label = &self.el_of(true, old).map_or_else(String::new, |el| el.label.clone());
                let named = label.split_once(' ').filter(|_| !label.contains('`'));
                let (_, name) = named.ok_or_else(|| "the old thing stays and has no name: no copy form".to_string())?;
                Ok(format!("copy {label} to {name} {{ {replace} }}"))
            }
            _ => Err("the candidate of the removed thing stays: no form".to_string()),
        }
    }

    /// The edits of the intent file for one pair: the statement of the old thing (of the new
    /// thing for a copy) gets the form, and each thing of the pair leaves its statement.
    fn pair_edits(
        &self,
        class: usize,
        (old, new): (&Ref, &Ref),
        (sx, sy): Writers,
        (stmts, counts): (&BTreeMap<usize, &Stmt>, &BTreeMap<usize, usize>),
    ) -> Result<Vec<TextEdit>, String> {
        let form = self.restated_form(class, (old, new))?;
        let whole = |stmt: usize, things: usize| counts.get(&stmt).copied() == Some(things);
        let span = |stmt: usize| stmts[&stmt].span;
        match (sx, sy) {
            (Some(x), Some(y)) if x == y && whole(x, 2) => return Ok(vec![(span(x), form)]),
            (Some(x), Some(y)) if x == y => return Err(format!("statement {x} writes more than the two things")),
            _ => {}
        }
        let anchor = sx.or(sy).unwrap_or_default();
        let sides = [(sx, true, old), (sy, false, new)];
        sides
            .iter()
            .filter_map(|(stmt, side, at)| stmt.map(|stmt| (stmt, *side, *at)))
            .map(|(stmt, side, at)| {
                let rest = if whole(stmt, 1) {
                    Ok(String::new())
                } else {
                    self.cut(stmts[&stmt], (side, at))
                }?;
                let text = if stmt == anchor { format!("{rest}\n{form}") } else { rest };
                Ok((span(stmt), text))
            })
            .collect()
    }

    /// The text of a written `add` or `remove` of more than one thing without the code of one
    /// thing: the code must be in the statement one time (each run of white space is equal).
    fn cut(&self, stmt: &Stmt, (side, at): (bool, &Ref)) -> Result<String, String> {
        if !matches!(stmt.op, Op::Add { .. } | Op::Remove { .. }) {
            return Err(format!("statement {} ({}) writes more than one thing", stmt.id, stmt.word));
        }
        let code = self.code_of(side, at).unwrap_or_default();
        let text = &self.text[stmt.span.0..stmt.span.1];
        let found = Loose::find(text, &code);
        match found.as_slice() {
            [(lo, hi)] => Ok(format!("{}{}", &text[..*lo], &text[*hi..])),
            _ => Err(format!(
                "statement {} ({}) writes the thing {} times as it is in the code",
                stmt.id,
                stmt.word,
                found.len()
            )),
        }
    }
}

/// A search of text where each run of white space equals each other run.
struct Loose;

impl Loose {
    /// The byte ranges of `hay` that equal `needle` up to the runs of white space.
    fn find(hay: &str, needle: &str) -> Vec<(usize, usize)> {
        let (hay_flat, at) = Loose::flat(hay);
        let (needle_flat, _) = Loose::flat(needle);
        let needle_flat = needle_flat.trim();
        if needle_flat.is_empty() {
            return Vec::new();
        }
        hay_flat
            .match_indices(needle_flat)
            .map(|(lo, text)| (at[lo], at[lo + text.len() - 1] + 1))
            .collect()
    }

    /// The text with one space for each run of white space, and the byte of the source of
    /// each byte of it.
    fn flat(text: &str) -> (String, Vec<usize>) {
        text.char_indices().fold((String::new(), Vec::new()), |(mut flat, mut at), (i, c)| {
            let space = c.is_whitespace();
            if !(space && flat.ends_with(' ')) {
                let c = if space { ' ' } else { c };
                at.extend(i..i + c.len_utf8());
                flat.push(c);
            }
            (flat, at)
        })
    }
}
