//! The syntax tree of one file, with places that count the bytes of the file.

use std::path::Path;

use semilla_syntax::lang::{Lang, marks};
use semilla_syntax::rs::{SyntaxElement, SyntaxKind, SyntaxNode, SyntaxToken, TextRange, TextSize};

/// The tree of a file. The text of the tree has a mark at each end that only the layout gives, and
/// the file has none.
pub(crate) struct FileTree {
    pub(crate) root: SyntaxNode,
    pub(crate) lang: Lang,
    /// The text of the tree, with its marks.
    pub(crate) text: String,
    /// The place of each mark in the text of the tree, and the count of the bytes of the marks up
    /// to its end.
    marks: Vec<(TextSize, TextSize)>,
}

impl FileTree {
    /// The tree of `text`. A file of no known language is read as the first language, Rust: a macro
    /// of Rust can include a file with each name.
    pub(crate) fn parse(path: &Path, text: &str) -> FileTree {
        let lang = path.to_str().and_then(Lang::of_path).unwrap_or(Lang::ALL[0]);
        let marked = marks::mark(lang, text);
        let places = marks::places(&marked).into_iter();
        let size = |at: usize| marked[at..].chars().next().map_or(0, char::len_utf8);
        let sizes = places.scan(0, |sum, at| {
            *sum += size(at);
            Some((FileTree::size(at), FileTree::size(*sum)))
        });
        let marks = sizes.collect();
        FileTree {
            root: lang.parse(&marked).root,
            lang,
            text: marked,
            marks,
        }
    }

    /// The parser accepts a text of 4 GiB at most, so a place in it fits a `TextSize`.
    fn size(at: usize) -> TextSize {
        TextSize::try_from(at).unwrap_or_default()
    }

    /// The place in the file of a place in the tree.
    pub(crate) fn place(&self, at: TextSize) -> TextSize {
        let before = self.marks.partition_point(|(mark, _)| *mark < at);
        at - before.checked_sub(1).map_or(TextSize::new(0), |last| self.marks[last].1)
    }

    /// The range in the file of a range in the tree.
    pub(crate) fn range(&self, range: TextRange) -> TextRange {
        TextRange::new(self.place(range.start()), self.place(range.end()))
    }

    /// The identifiers in the order of the text.
    pub(crate) fn words(&self) -> impl Iterator<Item = SyntaxToken> {
        let tokens = self.root.descendants_with_tokens().filter_map(SyntaxElement::into_token);
        tokens.filter(|token| token.kind() == SyntaxKind::IDENT)
    }

    /// The strings that name a package in an import, and the range of the name in each of them.
    pub(crate) fn packages(&self) -> impl Iterator<Item = (SyntaxToken, TextRange)> {
        let trees = self.root.descendants().filter(|node| node.kind() == SyntaxKind::USE_TREE);
        let tokens = trees.flat_map(|tree| tree.descendants_with_tokens().filter_map(SyntaxElement::into_token));
        tokens.filter(|token| token.kind() == SyntaxKind::STRING).filter_map(|string| {
            let name = self.lang.import_name(string.text())?;
            let first = self.place(string.text_range().start());
            let at = |offset: usize| first + FileTree::size(offset);
            Some((string, TextRange::new(at(name.start), at(name.end))))
        })
    }
}
