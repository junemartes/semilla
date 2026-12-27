//! The text of a file with the place of each byte, and the helpers for the nodes of its tree.

use std::borrow::Cow;
use std::iter;

use semilla_syntax::rs::{SyntaxElement, SyntaxKind, SyntaxNode, SyntaxToken, TextRange, TextSize};

use super::{Span, Spot};

/// The count of characters in one row of the phone.
pub(super) const ROW: u8 = 42;

/// The text from a byte to the byte before `end`. A block with no closing brace can have an end
/// before its start: then the part has no text.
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

pub(super) struct Source<'a> {
    text: &'a str,
    /// See [`LineText::returns`].
    returns: &'a [(TextSize, u32)],
    /// The first byte of each line.
    starts: Vec<TextSize>,
    /// The spot of each byte, and of the end of the text.
    spots: Vec<Spot>,
}

impl<'a> Source<'a> {
    pub(super) fn new(file: &'a LineText<'a>) -> Source<'a> {
        let text = file.text();
        let starts = text.match_indices('\n').map(|(at, line)| TextSize::of(&text[..at + line.len()]));
        // The parser accepts a text of 4 GiB at most, so a count of its characters fits a `u32`.
        let spots = text.chars().chain(iter::once('\n')).scan(Spot { line: 1, at: 0 }, |next, ch| {
            let spot = *next;
            *next = match ch {
                '\n' => Spot { line: spot.line + 1, at: 0 },
                _ if ch.is_whitespace() => spot,
                _ => Spot { at: spot.at + 1, ..spot },
            };
            Some(iter::repeat_n(spot, ch.len_utf8()))
        });
        Source {
            text,
            returns: &file.returns,
            starts: iter::once(TextSize::new(0)).chain(starts).collect(),
            spots: spots.flatten().collect(),
        }
    }

    pub(super) fn text(&self, part: impl Into<Part>) -> &'a str {
        let part = part.into();
        self.text.get(usize::from(part.start)..usize::from(part.end)).unwrap_or_default()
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
            let row = self.returns.partition_point(|(end, _)| *end < at);
            let returns = row.checked_sub(1).map_or(0, |row| self.returns[row].1);
            // A place in the file, and the parser accepts a file of 4 GiB at most.
            u32::from(at) + returns
        };
        (place(range.start()), place(range.end()))
    }

    /// The count of the characters of a range that are not white space.
    pub(super) fn solid(&self, range: TextRange) -> u32 {
        self.text(range).chars().map(|ch| u32::from(!ch.is_whitespace())).sum()
    }

    /// The line and the byte column of a place.
    pub(super) fn column(&self, at: TextSize) -> (u32, u32) {
        let row = self.starts.partition_point(|start| *start <= at) - 1;
        (self.spot(at).line, (at - self.starts[row]).into())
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
        let end = self.starts.get(next).map_or(self.text.len(), |start| usize::from(*start));
        let row = &self.text[usize::from(self.starts[next - 1])..end];
        row.trim().chars().nth(ROW.into()).is_none()
    }

    /// True when the part has more than closing brackets.
    pub(super) fn has_code(&self, part: Part) -> bool {
        !self
            .text(part)
            .chars()
            .all(|ch| ch.is_ascii_whitespace() || matches!(ch, ']' | ')' | '}' | ';' | ','))
    }

    /// The end of a comment that follows on the same line, or the start of the part.
    pub(super) fn line_note(&self, part: Part) -> TextSize {
        let text = self.text(part);
        let note = text.strip_prefix([',', ';']).unwrap_or(text).trim_start_matches([' ', '\t']);
        let line = note.split('\n').next().filter(|line| line.starts_with("//"));
        line.map_or(part.start, |line| {
            part.start + TextSize::of(text) - TextSize::of(note) + TextSize::of(line)
        })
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
    /// The part in the braces of a block or of a list of cases.
    fn inside(&self) -> Part;
    /// The two braces of a block.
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

    fn inside(&self) -> Part {
        let [open, close] = self.braces();
        Part::new(open.end(), close.start())
    }

    fn braces(&self) -> [TextRange; 2] {
        let range = self.kid(SyntaxKind::STMT_LIST).map_or(self.text_range(), |list| list.text_range());
        let brace = TextSize::of('{');
        [TextRange::at(range.start(), brace), TextRange::at(range.end() - brace, brace)]
    }
}
