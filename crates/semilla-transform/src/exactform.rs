//! The exact form of a statement with hidden tokens (variant N of the exact rule): the same
//! command with the code of its one site written out on each side that has a hole. The old
//! side is the old text of the edit of the statement; the new side is the new text from its
//! first to its last token that the statement makes or that an old token of the edit becomes.
//! A form keeps code that stays as written text; `refine` then finds the finer form, when the
//! check accepts one.

use crate::exact::{At, Census};
use crate::intent::{Anchor, Op, Stmt};

impl Census<'_> {
    /// The exact form of a statement, or `None` when the statement has inner statements, more
    /// than one site or edit, or a form with no old pattern (a move, a `doc`, a name form).
    pub(crate) fn form(&self, stmt: &Stmt, made: &[At]) -> Option<String> {
        if !stmt.op.inner().is_empty() {
            return None;
        }
        let edits: Vec<(&String, (usize, usize))> = (self.pairs.map.edits.iter())
            .flat_map(|(file, edits)| edits.iter().filter(|edit| edit.2 == stmt.id).map(move |edit| (file, (edit.0, edit.1))))
            .collect();
        let old = match edits.as_slice() {
            [(file, (lo, hi))] => Some((file.as_str(), *lo, *hi)),
            [] => None,
            _ => return None,
        };
        let old_text = old.and_then(|(file, lo, hi)| self.trees.0.text(file).map(|text| text[lo..hi].replace('$', "$$")));
        let new_text = self.new_range(old, made);
        match (&stmt.op, old_text, new_text) {
            (Op::Replace { .. } | Op::Rewrite { .. } | Op::ReplaceItem(_), Some(old), Some(new)) => {
                Some(format!("replace {{ {old} }} => {{ {} }}", new.replace('$', "$$")))
            }
            (Op::Add { at, .. }, _, Some(new)) => {
                let anchor = match at {
                    Some(Anchor::After(block)) => format!(" after {{ {} }}", block.text),
                    Some(Anchor::Before(block)) => format!(" before {{ {} }}", block.text),
                    _ => String::new(),
                };
                Some(format!("add {{ {new} }}{anchor}"))
            }
            (Op::Remove { keep_comment, .. }, Some(old), _) => {
                Some(format!("remove {{ {old} }}{}", if *keep_comment { " keep comment" } else { "" }))
            }
            _ => None,
        }
    }

    /// The new text of a site: from the first to the last new token that the statement makes
    /// or that an old token of its edit becomes, in one new file.
    fn new_range(&self, old: Option<(&str, usize, usize)>, made: &[At]) -> Option<String> {
        let map = &self.pairs.map;
        let images = old.into_iter().flat_map(|(file, lo, hi)| {
            let (src, images) = (map.old.get(file), map.images.get(file));
            let (a, b) = src.map_or((0, 0), |src| src.tokens.range_of(lo, hi));
            (a..b).filter_map(move |i| images.and_then(|images| images.0[i].clone()))
        });
        let all: Vec<At> = made.iter().cloned().chain(images).collect();
        let file = &all.first()?.0;
        if all.iter().any(|(other, _)| other != file) {
            return None;
        }
        let (lo, hi) = (all.iter().map(|(_, i)| *i).min()?, all.iter().map(|(_, i)| *i).max()?);
        let src = self.source(false, file)?;
        let (start, end) = src.tokens.bytes(lo, hi + 1);
        Some(src.tokens.text[start..end].to_string())
    }
}
