//! The layout of the languages other than Rust in an edit: the marks that end a statement, and the
//! lists with no brackets.

use std::borrow::Cow;
use std::collections::BTreeSet;

use semilla_syntax::lang::{Lang, Layout, marks};
use semilla_syntax::rs::{NodeOrToken, SyntaxKind, SyntaxNode};

use crate::edits::Part;
use crate::eval::Eval;
use crate::source::Source;

/// The levels of the indent of some lines of code.
pub(crate) struct Levels {
    /// The spaces of a line at level 0.
    base: usize,
    /// The spaces of one level.
    unit: usize,
}

impl Levels {
    /// One level is 4 spaces in Rust, and in another language the least indent of a line over
    /// the base: a file of JavaScript often has 2 spaces.
    pub(crate) fn of<'t>(lang: Lang, base: usize, lines: impl Iterator<Item = &'t str>) -> Levels {
        let over = lines.filter_map(|line| Levels::indent(line).checked_sub(base).filter(|over| *over > 0));
        let least = if lang.is_lowered() { over.min() } else { None };
        Levels {
            base,
            unit: least.unwrap_or(4),
        }
    }

    /// The count of the spaces at the start of a line.
    pub(crate) fn indent(line: &str) -> usize {
        line.len() - line.trim_start_matches(' ').len()
    }

    pub(crate) fn depth(&self, line: &str) -> usize {
        Levels::indent(line).saturating_sub(self.base) / self.unit
    }
}

impl Source {
    /// The separators at the ends of the lists of a language other than Rust: no statement makes
    /// or removes one of them, because the layout gives it. Rust has none.
    pub(crate) fn layout_ends(&self) -> Cow<'_, BTreeSet<usize>> {
        if self.lang.is_lowered() {
            Cow::Borrowed(&self.end_commas)
        } else {
            Cow::Owned(BTreeSet::new())
        }
    }

    /// The end of a site with the mark that ends its last statement: the layout writes that
    /// mark, so no pattern has it. Each other site keeps its end.
    pub(crate) fn statement_end(&self, lo: usize, hi: usize) -> usize {
        let marked = self
            .tokens
            .toks
            .get(hi)
            .is_some_and(|tok| self.tokens.text[tok.start..].starts_with(marks::END));
        let ends = || (lo..hi).any(|i| self.nodes_at(i).iter().any(|(end, _)| *end == hi + 1));
        if marked && ends() { hi + 1 } else { hi }
    }

    /// True if the site `lo..hi` is whole statements that end with a block or with a `;` of the
    /// file, so that no mark ends the last one.
    pub(crate) fn ends_with_no_mark(&self, lo: usize, hi: usize) -> bool {
        let lists = [
            SyntaxKind::SOURCE_FILE,
            SyntaxKind::STMT_LIST,
            SyntaxKind::ITEM_LIST,
            SyntaxKind::ASSOC_ITEM_LIST,
        ];
        self.lang.layout() != Layout::Free
            && hi.checked_sub(1).is_some_and(|last| match self.tokens.toks[last].text.as_str() {
                "}" => true,
                text => text == ";" && !self.tokens.is_mark(last),
            })
            && self.list_of(lo, hi).is_some_and(|list| lists.contains(&list.kind()))
    }

    /// True for a comma list with no brackets, as the names of `from a import b, c`: it takes no
    /// `,` at its end.
    pub(crate) fn bare_list(&self, list: &SyntaxNode) -> bool {
        let kinds = [
            SyntaxKind::USE_TREE_LIST,
            SyntaxKind::TUPLE_EXPR,
            SyntaxKind::TUPLE_PAT,
            SyntaxKind::PARAM_LIST,
            SyntaxKind::ARG_LIST,
            SyntaxKind::TYPE_BOUND_LIST,
        ];
        let (lo, _) = self.tok_range(&NodeOrToken::Node(list.clone()));
        let bracket = self.tokens.toks.get(lo).is_some_and(|tok| matches!(tok.text.as_str(), "(" | "[" | "{"));
        self.lang.is_lowered() && kinds.contains(&list.kind()) && !bracket
    }

    /// For a gap between two tokens at an end of a comma list with no brackets: true for each
    /// of them that is outside the list.
    pub(crate) fn bare_ends(&self, (before, after): (Option<usize>, usize)) -> (bool, bool) {
        let range_at = |at: usize| {
            let node = self.covering(at, at + 1);
            let list = node.ancestors().find(|node| self.bare_list(node))?;
            Some(self.tok_range(&NodeOrToken::Node(list)))
        };
        let outside = |range: Option<(usize, usize)>, at: usize| range.is_some_and(|(lo, hi)| at < lo || hi <= at);
        let last = self.tokens.toks.len();
        (
            before.is_some_and(|before| after < last && outside(range_at(after), before)),
            before.is_some_and(|before| outside(range_at(before), after)),
        )
    }
}

impl Eval<'_> {
    /// Takes away the spaces at the two ends of a NEW text: between the children of a JSX
    /// element, a space is text that the page shows, and the spaces of `{ NEW }` are not.
    pub(crate) fn trim_ends(parts: &mut [Part]) {
        if let Some(Part::Text(text)) = parts.first_mut() {
            *text = text.trim_start().to_string();
        }
        if let Some(Part::Text(text)) = parts.last_mut() {
            *text = text.trim_end().to_string();
        }
    }

    /// The mark after a NEW text in the place of the statements `lo..hi`, when they end with no
    /// mark and the text needs its own.
    pub(crate) fn own_end(src: &Source, (lo, hi): (usize, usize), parts: &[Part]) -> Option<Part> {
        (src.ends_with_no_mark(lo, hi) && Eval::needs_end(src, parts)).then(|| Part::Text(marks::END.to_string()))
    }

    /// True if a NEW text needs a mark at its end, and its last part does not give one. The last
    /// part can be code of the old tree that ends with a mark: the run of the statements of a
    /// Python block holds the end of its last statement.
    fn needs_end(src: &Source, parts: &[Part]) -> bool {
        let text = parts.iter().map(|part| match part {
            Part::Text(text) => text.as_str(),
            Part::Old(lo, hi) | Part::Copy(lo, hi) => &src.tokens.text[*lo..*hi],
            Part::Export(..) | Part::Import(_) | Part::CopyOut => "",
        });
        let text = text.collect::<String>();
        !text.trim_end().ends_with(marks::is_mark) && marks::is_ended(src.lang, &text)
    }
}
