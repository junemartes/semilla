//! The tokens of a file that are not white space and not comments, by their number.

use std::ops::Range;

use semilla_syntax::rs::{NodeOrToken, SyntaxKind, SyntaxNode, SyntaxToken, TextRange, TextSize, WalkEvent};

pub(super) struct Tokens {
    all: Vec<Token>,
}

pub(super) struct Token {
    pub(super) syntax: SyntaxToken,
    pub(super) range: TextRange,
    pub(super) kind: SyntaxKind,
    /// True in code that keeps its form.
    pub(super) keeps_form: bool,
}

impl Token {
    pub(super) fn parent_kind(&self) -> Option<SyntaxKind> {
        self.syntax.parent().map(|parent| parent.kind())
    }

    /// True for a token that can end a value.
    pub(super) fn ends_value(&self) -> bool {
        // An identifier or a keyword.
        self.kind.is_any_identifier()
            || matches!(
                self.kind,
                SyntaxKind::R_PAREN
                    | SyntaxKind::R_BRACK
                    | SyntaxKind::R_CURLY
                    | SyntaxKind::QUESTION
                    | SyntaxKind::STRING
                    | SyntaxKind::CHAR
                    | SyntaxKind::BYTE
                    | SyntaxKind::BYTE_STRING
                    | SyntaxKind::INT_NUMBER
                    | SyntaxKind::FLOAT_NUMBER
            )
    }
}

impl Tokens {
    pub(super) fn of(root: &SyntaxNode) -> Tokens {
        let mut keepers = 0usize;
        let all = root.preorder_with_tokens().filter_map(|event| {
            match &event {
                WalkEvent::Enter(NodeOrToken::Node(node)) => keepers += usize::from(Self::keeps_form(node.kind())),
                WalkEvent::Leave(NodeOrToken::Node(node)) => keepers -= usize::from(Self::keeps_form(node.kind())),
                WalkEvent::Enter(NodeOrToken::Token(_)) | WalkEvent::Leave(NodeOrToken::Token(_)) => {}
            }
            let WalkEvent::Enter(NodeOrToken::Token(token)) = event else {
                return None;
            };
            (!token.kind().is_trivia()).then(|| Token {
                range: token.text_range(),
                kind: token.kind(),
                syntax: token,
                keeps_form: keepers > 0,
            })
        });
        Tokens { all: all.collect() }
    }

    /// True for a node whose code keeps its form: an import, a visibility, an attribute, or the
    /// definition of a macro.
    pub(super) fn keeps_form(kind: SyntaxKind) -> bool {
        matches!(
            kind,
            SyntaxKind::USE | SyntaxKind::VISIBILITY | SyntaxKind::ATTR | SyntaxKind::MACRO_RULES | SyntaxKind::MACRO_DEF | SyntaxKind::EXTERN_CRATE
        )
    }

    pub(super) fn all(&self) -> &[Token] {
        &self.all
    }

    pub(super) fn get(&self, at: usize) -> Option<&Token> {
        self.all.get(at)
    }

    pub(super) fn before(&self, at: usize) -> Option<&Token> {
        self.get(at.checked_sub(1)?)
    }

    pub(super) fn kind(&self, at: usize) -> Option<SyntaxKind> {
        self.get(at).map(|token| token.kind)
    }

    pub(super) fn ranges(&self, numbers: impl IntoIterator<Item = usize>) -> impl Iterator<Item = TextRange> {
        numbers.into_iter().map(|at| self.all[at].range)
    }

    /// The numbers of the tokens that start in a range.
    pub(super) fn within(&self, range: TextRange) -> Range<usize> {
        let count = |place: TextSize| self.all.partition_point(|token| token.range.start() < place);
        count(range.start())..count(range.end())
    }

    /// True when the next token follows with no space.
    pub(super) fn joins_next(&self, at: usize) -> bool {
        let pair = self.get(at).zip(self.get(at + 1));
        pair.is_some_and(|(one, two)| one.range.end() == two.range.start())
    }

    /// The last token of the `::` that starts at a token. In the arguments of a macro, `::` is
    /// two tokens.
    pub(super) fn double_colon(&self, at: usize) -> Option<usize> {
        match self.kind(at)? {
            SyntaxKind::COLON2 => Some(at),
            SyntaxKind::COLON if self.kind(at + 1) == Some(SyntaxKind::COLON) && self.joins_next(at) => Some(at + 1),
            _ => None,
        }
    }
}
