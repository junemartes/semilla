//! An added node under a plain comment of the old tree that stays and gets new lines.
//!
//! The plain comment lines above the place of an added node stay when no statement takes them
//! away: a `remove … keep comment` of the node below them, a `replace` of that node, or a node
//! below them that stays. When the plain comment lines above the added node in the new tree start
//! with those lines (as a `text` or a `comment` statement inside them leaves them), the old lines
//! are the head of the comment of the added node: they stay at their place, the node goes under
//! them, and the `add` writes only the comment lines after them.

use crate::edits::{Edit, Part};
use crate::eval::Eval;
use crate::source::Source;

/// An `add` whose text starts with plain comment lines that can be the old lines above its
/// place and some new lines.
pub(crate) struct Head {
    stmt: usize,
    file: String,
    /// The point of the insertion and the text of the `add`.
    point: usize,
    text: String,
    /// The byte range of the old comment lines: from the first comment to the next token.
    comment: (usize, usize),
    /// The trimmed comment lines of the text of the `add`, each with the byte where it starts,
    /// and the byte where the node starts.
    lines: Vec<(String, usize)>,
    node: usize,
}

/// The trimmed lines of a text that hold a character, each with the byte where it starts.
fn lines_of(text: &str) -> Vec<(String, usize)> {
    text.split_inclusive('\n')
        .scan(0, |at, line| {
            let start = *at;
            *at += line.len();
            Some((line.trim().to_string(), start + (line.len() - line.trim_start().len())))
        })
        .filter(|(line, _)| !line.is_empty())
        .collect()
}

impl Head {
    /// The head of an added node at byte `point` of the old source, whose text `text` starts
    /// with its comment lines and has its first token at byte `node` of the text. The old comment
    /// lines are the lines above the first token at or after `point`, after the line of the
    /// token before it. `None` when the text starts with no plain comment, when the old
    /// place has no plain comment, or when the new tree has the old lines above the next node
    /// too (then they are two comments).
    pub(crate) fn of(
        stmt: usize,
        (old, file, point): (&Source, &str, usize),
        (new, hi): (&Source, usize),
        (text, node): (&str, usize),
    ) -> Option<Head> {
        let at = old.tokens.index_at(point);
        let next = old.tokens.toks.get(at).map_or(point, |tok| tok.start);
        // The lines above the next token, from the line after the token before it.
        let prev = at.checked_sub(1).map_or(0, |before| old.tokens.toks[before].end);
        let from = old.tokens.text.get(prev..next)?.find('\n').map_or(next, |cut| prev + cut + 1);
        let olds = lines_of(old.tokens.text.get(from..next)?);
        let first = olds.first()?;
        let lines = lines_of(text.get(..node)?);
        let plain = |line: &(String, usize)| line.0.starts_with("//") || line.0.starts_with("/*");
        if lines.len() <= olds.len() || !lines.iter().all(plain) || !olds.iter().all(plain) {
            return None;
        }
        let gap = new
            .tokens
            .toks
            .get(hi)
            .map_or("", |tok| &new.tokens.text[new.tokens.toks[hi - 1].end..tok.start]);
        if lines_of(gap).iter().any(|line| line.0 == first.0) {
            return None;
        }
        Some(Head {
            stmt,
            file: file.to_string(),
            point,
            text: text.to_string(),
            comment: (from + first.1, next),
            lines,
            node,
        })
    }

    /// True if an edit of a different statement starts with the old comment lines as a hole
    /// and the spaces before them: a statement that changes the node below the lines and keeps
    /// them (a `replace` of that node).
    fn keeps(&self, old: &Source, edit: &Edit) -> bool {
        let (lo, hi) = self.comment;
        let spaces = old.tokens.text.get(edit.start..lo).is_some_and(|gap| gap.trim().is_empty());
        edit.stmt != self.stmt
            && edit.file == self.file
            && spaces
            && matches!(edit.parts.first(), Some(Part::Old(a, b)) if *a == edit.start && *b == hi)
    }

    /// The text of the old comment lines after the edits of the other statements inside them;
    /// `None` when an edit takes a part of them away with code around them (the comment goes).
    fn edited(&self, old: &Source, edits: &[Edit]) -> Option<String> {
        let (lo, hi) = self.comment;
        let mut inside: Vec<&Edit> = edits
            .iter()
            .filter(|edit| edit.stmt != self.stmt && edit.file == self.file && !self.keeps(old, edit))
            .filter(|edit| (edit.start < hi && edit.end > lo && edit.start < edit.end) || (lo < edit.start && edit.start < hi))
            .collect();
        let writes = |edit: &&Edit| lo <= edit.start && edit.end <= hi && edit.parts.iter().all(|part| matches!(part, Part::Text(_)));
        if !inside.iter().all(writes) {
            return None;
        }
        inside.sort_by_key(|edit| edit.start);
        let (mut text, at) = inside.iter().fold((String::new(), lo), |(mut text, at), edit| {
            text.push_str(old.tokens.text.get(at..edit.start).unwrap_or(""));
            edit.parts.iter().for_each(|part| {
                if let Part::Text(more) = part {
                    text.push_str(more);
                }
            });
            (text, edit.end.max(at))
        });
        text.push_str(old.tokens.text.get(at..hi).unwrap_or(""));
        Some(text)
    }
}

impl Eval<'_> {
    /// Each `add` under old comment lines that stay and start its new comment: the node goes
    /// under them, and the `add` writes only its comment lines after them.
    pub(crate) fn kept_heads(&mut self) {
        let heads = std::mem::take(&mut self.heads);
        for head in &heads {
            let Some(old) = self.trees.old.get(&head.file) else { continue };
            let Some(edited) = head.edited(old, &self.edits) else { continue };
            let kept = lines_of(&edited);
            let starts = !kept.is_empty() && kept.len() <= head.lines.len() && kept.iter().zip(&head.lines).all(|(a, b)| a.0 == b.0);
            if !starts {
                continue;
            }
            let from = head.lines.get(kept.len()).map_or(head.node, |line| line.1);
            let found = self.edits.iter_mut().find(|edit| {
                edit.stmt == head.stmt
                    && edit.file == head.file
                    && edit.start == head.point
                    && edit.end == head.point
                    && matches!(edit.parts.as_slice(), [Part::Text(text)] if *text == head.text)
            });
            let Some(edit) = found else { continue };
            edit.start = head.comment.1;
            edit.end = head.comment.1;
            edit.parts = vec![Part::Text(head.text[from..].to_string())];
            // The hole of a statement that keeps the lines becomes old text that no edit holds,
            // so the node goes under the lines and before the edit of that statement.
            for edit in &mut self.edits {
                if head.keeps(old, edit) {
                    edit.start = head.comment.1;
                    edit.parts.remove(0);
                }
            }
        }
    }
}
