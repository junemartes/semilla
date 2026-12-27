//! Words in place of the operators of a condition.

use semilla_syntax::rs::{AstNode as _, SyntaxElement, SyntaxKind, SyntaxNode, TextRange, TextSize, ast};

use super::marks::Mark;
use super::paths::Paths;
use super::signs::Signs;
use super::source::{NodeExt as _, Part};
use super::tokens::Tokens;

/// The parts of a macro that is a question.
struct Question {
    path: SyntaxNode,
    /// The brackets with the value and the patterns.
    tree: SyntaxNode,
    /// The `!` after the path.
    sign: Option<TextRange>,
    /// The comma after the value.
    comma: TextRange,
    /// The `!` before the macro.
    negative: Option<TextRange>,
}

impl Signs<'_> {
    /// The operators are words, and a path shows only its last part, with the type before it.
    pub(super) fn words(&mut self, nodes: &[SyntaxNode]) -> Tokens {
        let tokens = Tokens::of(&self.code.root);
        let questions: Vec<Question> = nodes.iter().filter_map(|node| self.question(node)).collect();
        let hidden = questions.iter().flat_map(|question| self.question_words(question, &tokens)).collect();
        (0..tokens.all().len()).for_each(|at| self.operator(&tokens, at));
        let paths = Paths::new(self.code, &tokens, hidden, nodes);
        paths.write(&mut self.marks);
        tokens
    }

    /// A call of a macro such as `matches!(x, A | B if c)`.
    fn question(&self, node: &SyntaxNode) -> Option<Question> {
        let call = ast::MacroCall::cast(node.clone())?;
        let (path, tree) = (call.path()?, call.token_tree()?.syntax().clone());
        let name = path.segment()?.name_ref()?;
        let comma = tree.place_of(SyntaxKind::COMMA)?;
        let around = node.parent().and_then(|value| value.parent());
        self.code.facts.is_question(self.code.place(name.syntax())).then(|| Question {
            path: path.syntax().clone(),
            tree,
            sign: call.excl_token().map(|sign| sign.text_range()),
            comma,
            negative: around
                .filter(|around| around.kind() == SyntaxKind::PREFIX_EXPR)
                .and_then(|around| around.place_of(SyntaxKind::BANG)),
        })
    }

    /// `matches!(x, A | B if c)` is `x is A or B and c`. The result is the paths before the names
    /// of its patterns.
    fn question_words(&mut self, question: &Question, tokens: &Tokens) -> Vec<usize> {
        let comma = question.comma;
        let solid = question.tree.children_with_tokens().filter(|kid| kid.kind() != SyntaxKind::WHITESPACE);
        let inner: Vec<SyntaxElement> = solid.collect();
        let last_comma = inner.iter().rev().nth(1).filter(|last| last.kind() == SyntaxKind::COMMA);
        self.marks.set(question.path.tokens(), &Mark::Quiet);
        self.marks.set(question.sign.into_iter().chain(question.negative), &Mark::Quiet);
        self.marks.set(question.tree.brackets().chain(last_comma.cloned()), &Mark::Quiet);
        let is = if question.negative.is_some() { "is not" } else { "is" };
        self.marks.set([comma], &Mark::Word(is));
        let guard = inner.iter().filter(|kid| kid.kind() == SyntaxKind::IF_KW).map(SyntaxElement::text_range);
        let guard = guard.into_iter().find(|guard| guard.start() > comma.start());
        self.marks.set(guard, &Mark::Word("and"));
        let end = guard.map_or(question.tree.text_range().end(), TextRange::start);
        let patterns = tokens.within(TextRange::new(comma.end(), end));
        let choices = patterns.clone().filter(|at| tokens.kind(*at) == Some(SyntaxKind::PIPE));
        self.marks.set(tokens.ranges(choices), &Mark::Word("or"));
        let is_name = |at: &usize| {
            let kind = tokens.kind(*at);
            matches!(kind, Some(SyntaxKind::IDENT | SyntaxKind::SELF_TYPE_KW | SyntaxKind::CRATE_KW)) && tokens.joins_next(*at)
        };
        let paths = patterns.filter(is_name).filter_map(|at| Some(at..=tokens.double_colon(at + 1)?));
        paths.flatten().collect()
    }

    fn operator(&mut self, tokens: &Tokens, at: usize) {
        let token = &tokens.all()[at];
        let word = match token.parent_kind().filter(|_| !token.keeps_form) {
            Some(SyntaxKind::BIN_EXPR) => Self::word(token.syntax.text()).map(|word| (token.range, word)),
            Some(SyntaxKind::OR_PAT) if token.kind == SyntaxKind::PIPE => Some((token.range, "or")),
            Some(SyntaxKind::PREFIX_EXPR) if token.kind == SyntaxKind::BANG => Some((token.range, "not")),
            Some(SyntaxKind::TOKEN_TREE) => self.macro_operator(tokens, at),
            _ => None,
        };
        if let Some((range, word)) = word {
            self.marks.set_free([range], &Mark::Word(word));
        }
    }

    fn word(operator: &str) -> Option<&'static str> {
        match operator {
            "&&" => Some("and"),
            "||" => Some("or"),
            "==" => Some("is"),
            "!=" => Some("is not"),
            "<=" => Some("≤"),
            ">=" => Some("≥"),
            _ => None,
        }
    }

    /// An operator in the arguments of a macro. The arguments are only tokens, and an operator is
    /// one token for each character.
    fn macro_operator(&self, tokens: &Tokens, at: usize) -> Option<(TextRange, &'static str)> {
        let (before, token, after) = (tokens.before(at)?, tokens.get(at)?, tokens.get(at + 1)?);
        if !tokens.joins_next(at) {
            return None;
        }
        let pair = token.range.cover(after.range);
        let is_operator = before.ends_value() && self.has_spaces(pair) && !self.marks.is_word(before.range);
        if let Some(word) = Self::word(self.code.source.text(pair)).filter(|_| is_operator) {
            return Some((pair, word));
        }
        let is_value = matches!(
            after.kind,
            SyntaxKind::IDENT | SyntaxKind::L_PAREN | SyntaxKind::STAR | SyntaxKind::TRUE_KW | SyntaxKind::FALSE_KW | SyntaxKind::SELF_KW
        );
        // `name!(…)` is a call of a macro, and `$name!` is a part of a macro definition.
        let is_call = before.kind == SyntaxKind::DOLLAR || before.ends_value() && tokens.joins_next(at - 1);
        (token.kind == SyntaxKind::BANG && is_value && !is_call).then_some((token.range, "not"))
    }

    /// True when a space is before and after the range.
    fn has_spaces(&self, range: TextRange) -> bool {
        let one = TextSize::of(' ');
        let around = [Part::new(range.start() - one, range.start()), Part::new(range.end(), range.end() + one)];
        around
            .iter()
            .all(|part| self.code.source.text(*part).starts_with(|ch: char| ch.is_ascii_whitespace()))
    }
}
