//! An anchor narrows the search in the old file. Only the operand is replaced.
//! Two edits may use the same context without writing each other's bytes.

use super::{Parsed, Parser};
use crate::dataedit::Selection;

#[derive(Clone, Debug)]
pub(crate) struct Literal {
    pub(crate) from: String,
    pub(crate) to: String,
    place: Place,
}

#[derive(Clone, Debug)]
enum Place {
    Unique,
    Move(String),
    Before(String),
    After(String),
    Start,
    End,
}

impl Literal {
    pub(crate) fn plain(&self) -> bool {
        matches!(self.place, Place::Unique)
    }

    pub(crate) fn destination(&self) -> Option<&str> {
        match &self.place {
            Place::Move(path) => Some(path),
            _ => None,
        }
    }

    pub(crate) fn select(&self, path: &str, old: &str) -> Result<Selection, String> {
        let start = match &self.place {
            Place::Unique | Place::Move(_) => Self::unique(old, &self.from),
            Place::Before(right) => Self::unique(old, &format!("{}{right}", self.from)),
            Place::After(left) => Self::unique(old, &format!("{left}{}", self.from)).map(|at| at + left.len()),
            Place::Start => old.starts_with(&self.from).then_some(0),
            Place::End => old.strip_suffix(&self.from).map(str::len),
        }
        .ok_or_else(|| format!("the old text must occur once in {path} at the stated place"))?;
        Ok(Selection::Replace(start..start + self.from.len(), self.to.clone()))
    }

    pub(crate) fn unique(old: &str, needle: &str) -> Option<usize> {
        old.find(needle).filter(|at| !needle.is_empty() && old.rfind(needle) == Some(*at))
    }
}

impl Parser {
    pub(super) fn replacement(&self, start: usize) -> Parsed<Literal> {
        let (from, next) = self.string(start)?;
        let (to, end) = self.string(self.arrow(next)?)?;
        Ok((
            Literal {
                from,
                to,
                place: Place::Unique,
            },
            end,
        ))
    }

    pub(super) fn literals(&self, start: usize) -> Parsed<Vec<Literal>> {
        if !self.is(start, "{") {
            let (edit, end) = self.replacement(start)?;
            return Ok((vec![edit], end));
        }
        let mut next = start + 1;
        let mut edits = Vec::new();
        while !self.is(next, "}") {
            let (edit, end) = self.literal_edit(next)?;
            edits.push(edit);
            next = end;
        }
        if edits.is_empty() {
            return Err("a file edit needs a replacement, insertion or deletion".into());
        }
        Ok((edits, next + 1))
    }

    fn literal_edit(&self, start: usize) -> Parsed<Literal> {
        if self.is(start, "move") {
            let (from, next) = self.string(start + 1)?;
            if from.is_empty() {
                return Err("move needs nonempty old text".into());
            }
            let (path, end) = self.path(self.word(next, "to")?)?;
            return Ok((
                Literal {
                    from,
                    to: String::new(),
                    place: Place::Move(path),
                },
                end,
            ));
        }
        let insert = self.is(start, "insert");
        let (mut edit, next) = if self.is(start, "replace") {
            self.replacement(start + 1)?
        } else if insert || self.is(start, "delete") {
            let (text, end) = self.string(start + 1)?;
            let (from, to) = if insert { (String::new(), text) } else { (text, String::new()) };
            (
                Literal {
                    from,
                    to,
                    place: Place::Unique,
                },
                end,
            )
        } else {
            return Err(format!("expected replace, insert, delete or move, found {}", self.found(start)));
        };
        let (place, end) = self.literal_place(next)?;
        if insert && (edit.to.is_empty() || matches!(place, Place::Unique)) {
            return Err("insert needs text and a place in the old file".into());
        }
        if !insert && edit.from.is_empty() {
            return Err("replace and delete need nonempty old text".into());
        }
        edit.place = place;
        Ok((edit, end))
    }

    fn literal_place(&self, at: usize) -> Parsed<Place> {
        if self.is(at, "at") {
            if self.is(at + 1, "start") {
                return Ok((Place::Start, at + 2));
            }
            return Ok((Place::End, self.word(at + 1, "end")?));
        }
        let after = self.is(at, "after");
        if !after && !self.is(at, "before") {
            return Ok((Place::Unique, at));
        }
        let (text, end) = self.string(at + 1)?;
        if text.is_empty() {
            return Err("an anchor must contain text".into());
        }
        Ok((if after { Place::After(text) } else { Place::Before(text) }, end))
    }
}
