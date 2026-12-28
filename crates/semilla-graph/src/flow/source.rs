//! The text of a file with the place of each byte, and the helpers for the nodes of its tree.

use std::borrow::Cow;
use std::iter;

use semilla_syntax::lang::marks;
use semilla_syntax::rs::{Direction, SyntaxElement, SyntaxKind, SyntaxNode, SyntaxToken, TextRange, TextSize};

use super::{Span, Spot};
use crate::tree::FileTree;

/// The count of characters in one row of the phone.
pub(super) const ROW: u8 = 42;

/// The text from a byte to the byte before `end`. The end can be before the start: then the part has
/// no text.
#[derive(Clone, Copy, Debug)]
pub(super) struct Part {
    pub(super) start: TextSize,
    pub(super) end: TextSize,
}

impl Part {
    pub(super) fn new(start: TextSize, end: TextSize) -> Part {
        Part { start, end }
    }
}

impl From<TextRange> for Part {
    fn from(range: TextRange) -> Part {
        Part::new(range.start(), range.end())
    }
}

/// The text of a file with only `\n` at the end of a line. The file can have `\r\n`.
pub(super) struct LineText<'a> {
    text: Cow<'a, str>,
    /// The end of each line that has a `\r` in the file, and the count of the `\r` up to it.
    returns: Vec<(TextSize, u32)>,
}

impl<'a> LineText<'a> {
    pub(super) fn new(file: &'a str) -> LineText<'a> {
        let lines = file.split_inclusive("\r\n").filter_map(|line| line.strip_suffix("\r\n"));
        let ends = lines.scan(TextSize::new(0), |next, line| {
            let end = *next + TextSize::of(line);
            *next = end + TextSize::of('\n');
            Some(end)
        });
        let returns: Vec<(TextSize, u32)> = ends.zip(1..).collect();
        let text = if returns.is_empty() {
            Cow::Borrowed(file)
        } else {
            Cow::Owned(file.replace("\r\n", "\n"))
        };
        LineText { text, returns }
    }

    pub(super) fn text(&self) -> &str {
        &self.text
    }
}

/// The text of a tree. The marks of the layout count as white space.
pub(super) struct Source<'a> {
    tree: &'a FileTree,
    /// See [`LineText::returns`].
    returns: &'a [(TextSize, u32)],
    /// The first byte of each line.
    starts: Vec<TextSize>,
    /// The spot of each byte, and of the end of the text.
    spots: Vec<Spot>,
}

impl<'a> Source<'a> {
    /// The source of the tree of a file.
    pub(super) fn new(file: &'a LineText<'a>, tree: &'a FileTree) -> Source<'a> {
        let text = tree.text.as_str();
        let starts = text.match_indices('\n').map(|(at, line)| TextSize::of(&text[..at + line.len()]));
        // The parser accepts a text of 4 GiB at most, so a count of its characters fits a `u32`.
        let spots = text.chars().chain(iter::once('\n')).scan(Spot { line: 1, at: 0 }, |next, ch| {
            let spot = *next;
            *next = match ch {
                '\n' => Spot { line: spot.line + 1, at: 0 },
                _ if Self::is_space(ch) => spot,
                _ => Spot { at: spot.at + 1, ..spot },
            };
            Some(iter::repeat_n(spot, ch.len_utf8()))
        });
        Source {
            tree,
            returns: &file.returns,
            starts: iter::once(TextSize::new(0)).chain(starts).collect(),
            spots: spots.flatten().collect(),
        }
    }

    fn is_space(ch: char) -> bool {
        ch.is_whitespace() || marks::is_mark(ch)
    }

    pub(super) fn text(&self, part: impl Into<Part>) -> &'a str {
        let part = part.into();
        self.tree.text.get(usize::from(part.start)..usize::from(part.end)).unwrap_or_default()
    }

    pub(super) fn spot(&self, at: TextSize) -> Spot {
        self.spots[usize::from(at)]
    }

    pub(super) fn span(&self, part: impl Into<Part>) -> Span {
        let part = part.into();
        Span(self.spot(part.start), self.spot(part.end))
    }

    /// The bytes of a range in the file.
    pub(super) fn bytes(&self, range: TextRange) -> (u32, u32) {
        let place = |at: TextSize| {
            let at = self.tree.place(at);
            let row = self.returns.partition_point(|(end, _)| *end < at);
            let returns = row.checked_sub(1).map_or(0, |row| self.returns[row].1);
            // A place in the file, and the parser accepts a file of 4 GiB at most.
            u32::from(at) + returns
        };
        (place(range.start()), place(range.end()))
    }

    /// The count of the characters of a range that are not white space.
    pub(super) fn solid(&self, range: TextRange) -> u32 {
        self.text(range).chars().map(|ch| u32::from(!Self::is_space(ch))).sum()
    }

    /// The line and the byte column of a place.
    pub(super) fn column(&self, at: TextSize) -> (u32, u32) {
        let row = self.starts.partition_point(|start| *start <= at) - 1;
        (self.spot(at).line, (self.tree.place(at) - self.tree.place(self.starts[row])).into())
    }

    /// The line of the first byte and the line of the last byte.
    pub(super) fn lines(&self, range: TextRange) -> (u32, u32) {
        // A node with no text has the line of its start.
        let last = usize::from(range.end()).saturating_sub(1).max(range.start().into());
        (self.spot(range.start()).line, self.spots[last].line)
    }

    pub(super) fn one_line(&self, node: &SyntaxNode) -> bool {
        let (first, last) = self.lines(node.text_range());
        first == last
    }

    /// True when the line of the node fits on one row of the phone.
    pub(super) fn short(&self, node: &SyntaxNode) -> bool {
        let next = self.starts.partition_point(|start| *start <= node.text_range().start());
        let text = &self.tree.text;
        let end = self.starts.get(next).map_or(text.len(), |start| usize::from(*start));
        let row = marks::strip(&text[usize::from(self.starts[next - 1])..end]);
        row.trim().chars().nth(ROW.into()).is_none()
    }

    pub(super) fn is_blank(&self, part: Part) -> bool {
        self.text(part).chars().all(Self::is_space)
    }

    /// True when the part has more than closing brackets.
    pub(super) fn has_code(&self, part: Part) -> bool {
        !self
            .text(part)
            .chars()
            .all(|ch| Self::is_space(ch) || matches!(ch, ']' | ')' | '}' | ';' | ','))
    }

    /// The end of a comment that follows on the same line, or the start of the part.
    pub(super) fn line_note(&self, part: Part) -> TextSize {
        let text = self.text(part);
        let blank = |ch| matches!(ch, ' ' | '\t') || marks::is_mark(ch);
        let note = text.strip_prefix([',', ';']).unwrap_or(text).trim_start_matches(blank);
        let sign = self.tree.lang.comments().line;
        let line = note.split('\n').next().filter(|line| line.starts_with(sign));
        line.map_or(part.start, |line| {
            part.start + TextSize::of(text) - TextSize::of(note) + TextSize::of(line)
        })
    }

    /// The part in the braces of a block or of a list of cases. A comment on the line of the opening
    /// brace is a part of the head.
    pub(super) fn inside(&self, block: &SyntaxNode) -> Part {
        let [open, close] = block.braces();
        let start = if open.is_empty() { Self::start(block) } else { open.end() };
        let end = if self.is_brace(close) { close.start() } else { self.end(block) };
        Part::new(self.line_note(Part::new(start, end)), end)
    }

    /// The start of a block with no brace: the comments above its first statement are a part of it.
    fn start(block: &SyntaxNode) -> TextSize {
        let mut before = block.siblings_with_tokens(Direction::Prev).skip(1);
        let word = before.find(|kid| !kid.kind().is_trivia());
        word.map_or(block.text_range().start(), |word| word.text_range().end())
    }

    /// The end of a block with its closing brace.
    pub(super) fn past(&self, block: &SyntaxNode) -> TextSize {
        block.braces()[1].end().max(self.inside(block).end)
    }

    /// The part, when it has more than closing brackets.
    pub(super) fn tail(&self, part: Part) -> Vec<Span> {
        self.has_code(part).then(|| self.span(part)).into_iter().collect()
    }

    /// True for a brace of the file. The brace of a block can also be a mark of the layout, or have
    /// no text.
    pub(super) fn is_brace(&self, range: TextRange) -> bool {
        !self.is_blank(range.into())
    }

    /// The end of a node. When its last block has no closing brace, the comment that follows on the
    /// line is a part of the block.
    pub(super) fn end(&self, node: &SyntaxNode) -> TextSize {
        let end = node.text_range().end();
        let parts = iter::successors(Some(node.clone()), SyntaxNode::last_child);
        let mut parts = parts.take_while(|part| part.text_range().end() == end);
        let is_bare = parts.any(|part| {
            let is_list = matches!(part.kind(), SyntaxKind::STMT_LIST | SyntaxKind::MATCH_ARM_LIST);
            is_list && !self.is_brace(part.braces()[1])
        });
        if is_bare {
            self.line_note(Part::new(end, TextSize::of(&self.tree.text)))
        } else {
            end
        }
    }

    /// The text with no white space.
    pub(super) fn dense(&self, range: TextRange) -> String {
        self.text(range).split_whitespace().collect()
    }
}

/// What a walk does at a node.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Step {
    /// The walk goes to the nodes in it.
    Enter,
    /// The walk gives this node and does not enter it.
    Take,
    /// The walk leaves out this node.
    Skip,
}

/// A part of the syntax tree with a place in the text.
pub(super) trait Placed {
    fn range(&self) -> TextRange;
}

impl Placed for TextRange {
    fn range(&self) -> TextRange {
        *self
    }
}

impl Placed for SyntaxNode {
    fn range(&self) -> TextRange {
        self.text_range()
    }
}

impl Placed for SyntaxToken {
    fn range(&self) -> TextRange {
        self.text_range()
    }
}

impl Placed for SyntaxElement {
    fn range(&self) -> TextRange {
        self.text_range()
    }
}

pub(super) trait NodeExt {
    /// The first child node of a kind.
    fn kid(&self, kind: SyntaxKind) -> Option<SyntaxNode>;
    /// The place of the first child of a kind, a node or a token.
    fn place_of(&self, kind: SyntaxKind) -> Option<TextRange>;
    fn has(&self, kind: SyntaxKind) -> bool;
    /// The children that are not white space and not a comment.
    fn solid(&self) -> impl Iterator<Item = SyntaxElement>;
    /// Each token in the node that is not white space.
    fn tokens(&self) -> impl Iterator<Item = SyntaxToken>;
    /// The first and the last child: the brackets of a list.
    fn brackets(&self) -> impl Iterator<Item = SyntaxElement>;
    /// The nodes that `step` takes, in the order of the text.
    fn walk(&self, step: impl FnMut(&SyntaxNode) -> Step) -> Vec<SyntaxNode>;
    /// True for an expression with the operator `&&` or `||`.
    fn is_condition(&self) -> bool;
    /// The operands of a condition, or the expression itself.
    fn operands(&self) -> Vec<SyntaxNode>;
    /// The two braces of a block or of a list of cases. A block with no braces has an empty range at
    /// each end.
    fn braces(&self) -> [TextRange; 2];
}

impl NodeExt for SyntaxNode {
    fn kid(&self, kind: SyntaxKind) -> Option<SyntaxNode> {
        self.children().find(|kid| kid.kind() == kind)
    }

    fn place_of(&self, kind: SyntaxKind) -> Option<TextRange> {
        self.children_with_tokens().find(|kid| kid.kind() == kind).map(|kid| kid.text_range())
    }

    fn has(&self, kind: SyntaxKind) -> bool {
        self.children_with_tokens().any(|kid| kid.kind() == kind)
    }

    fn solid(&self) -> impl Iterator<Item = SyntaxElement> {
        self.children_with_tokens().filter(|kid| !kid.kind().is_trivia())
    }

    fn tokens(&self) -> impl Iterator<Item = SyntaxToken> {
        self.descendants_with_tokens()
            .filter_map(SyntaxElement::into_token)
            .filter(|token| token.kind() != SyntaxKind::WHITESPACE)
    }

    fn brackets(&self) -> impl Iterator<Item = SyntaxElement> {
        [self.first_child_or_token(), self.last_child_or_token()].into_iter().flatten()
    }

    fn walk(&self, mut step: impl FnMut(&SyntaxNode) -> Step) -> Vec<SyntaxNode> {
        let mut open = vec![self.clone()];
        iter::from_fn(|| {
            let node = open.pop()?;
            let step = step(&node);
            let kids: Vec<_> = (step == Step::Enter).then(|| node.children()).into_iter().flatten().collect();
            open.extend(kids.into_iter().rev());
            Some((node, step))
        })
        .filter_map(|(node, step)| (step == Step::Take).then_some(node))
        .collect()
    }

    fn operands(&self) -> Vec<SyntaxNode> {
        self.walk(|node| if node.is_condition() { Step::Enter } else { Step::Take })
    }

    fn is_condition(&self) -> bool {
        self.kind() == SyntaxKind::BIN_EXPR && (self.has(SyntaxKind::AMP2) || self.has(SyntaxKind::PIPE2))
    }

    fn braces(&self) -> [TextRange; 2] {
        let list = self.kid(SyntaxKind::STMT_LIST).unwrap_or_else(|| self.clone());
        let brace = |end: Option<SyntaxElement>, kind: SyntaxKind, none: TextSize| {
            let brace = end.filter(|end| end.kind() == kind);
            brace.map_or(TextRange::empty(none), |brace| brace.text_range())
        };
        let range = list.text_range();
        [
            brace(list.first_child_or_token(), SyntaxKind::L_CURLY, range.start()),
            brace(list.last_child_or_token(), SyntaxKind::R_CURLY, range.end()),
        ]
    }
}
