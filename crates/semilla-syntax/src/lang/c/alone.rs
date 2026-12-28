//! The lowering of the code between two declarations that the grammar does not get.
//!
//! A macro on a line of its own is a statement of its own, and a line of a directive too. A macro
//! before a declaration, on the same line, is a part of the declaration.

use super::super::lower::Lower;
use super::super::marks::END;
use super::super::scan::{Piece, Scan};
use super::CFamily;
use crate::rs::SyntaxKind;

/// A run of tokens: its start, its end, and the count of its open round brackets.
type Run = (usize, usize, usize);

impl Lower<'_, CFamily> {
    /// Writes each statement that the grammar does not get before byte `to`, where the next node
    /// or the end of a list is.
    pub(super) fn alone(&mut self, to: usize) {
        let runs = self.runs(to);
        let next = self.text[to..].chars().next();
        let joined = |end: usize| !self.text[..end].ends_with(END) && !self.text[end..to].contains('\n') && next.is_some_and(|next| next != '}');
        let own = runs.into_iter().filter(|(_, end, _)| !joined(*end)).collect::<Vec<Run>>();
        for (start, end, _) in own {
            self.wrap(SyntaxKind::EXPR_STMT, start, |me| me.gap(end));
        }
    }

    /// The first token of a declaration whose first node is at byte `to`: the grammar does not get
    /// a macro before it.
    pub(super) fn led(&self, to: usize) -> usize {
        self.runs(to).first().map_or(to, |(start, _, _)| *start)
    }

    /// The runs of tokens before byte `to` that no node holds so far, one for each line. The
    /// arguments of a macro can have more than one line.
    fn runs(&self, to: usize) -> Vec<Run> {
        if self.at >= to {
            return Vec::new();
        }
        let text = &self.text[..to];
        let mut scan = Scan::new(self.lang, text, self.at);
        let tokens = std::iter::from_fn(|| scan.step().map(|(start, piece)| (start, scan.at, piece)));
        let tokens = tokens.filter(|(_, _, piece)| !matches!(piece, Piece::Space | Piece::Comment));
        tokens.fold(Vec::new(), |mut runs: Vec<Run>, (start, end, _)| {
            let depth = |depth: usize| match &text[start..end] {
                "(" => depth + 1,
                ")" => depth.saturating_sub(1),
                _ => depth,
            };
            match runs
                .last_mut()
                .filter(|last| last.2 > 0 || !(text[..last.1].ends_with(END) || text[last.1..start].contains('\n')))
            {
                Some(last) => *last = (last.0, end, depth(last.2)),
                None => runs.push((start, end, depth(0))),
            }
            runs
        })
    }
}
