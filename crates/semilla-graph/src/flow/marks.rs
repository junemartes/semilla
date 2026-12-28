//! The signs of a file by their place.

use std::collections::BTreeMap;

use semilla_syntax::rs::{SyntaxKind, SyntaxNode, TextRange, TextSize};

use super::source::{NodeExt as _, Part, Placed, Source};
use super::{Sign, Span};

/// What the page shows in place of a part of the text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Mark {
    /// The word `let`, which does not show.
    Let,
    /// The `=` between a pattern and its value.
    Value,
    /// The colon between a field and its pattern.
    FieldPattern,
    /// The arrow before the type of a result.
    Result,
    /// The word `match`.
    Match,
    /// The word `return` with a value.
    Return,
    /// The word `return` with no value.
    Exit,
    /// The word `fn` of an inner function.
    InnerFunction,
    /// The word `break` that leaves a switch, and not the loop around it.
    CaseEnd,
    /// The opening brace of a block. The layout can replace it, and no other bracket of a language
    /// whose objects also have braces.
    Brace,
    /// The name of a call of a chain.
    CallName,
    /// The dot and the brackets of a call of a chain.
    CallSyntax,
    /// The type that a call such as `collect()` makes.
    Makes(String),
    /// A part of the head of an item: the title of the card shows it.
    Title,
    /// A parenthesis of the arguments of a function with no type parameter.
    Parameters,
    /// A bracket of type parameters that are too long for the title.
    TypeParameters,
    /// A comma that has no use when the code is on one line.
    Comma,
    /// A sign around an attribute.
    Attribute,
    /// The word `derive`.
    Derive,
    /// The body of a method in a trait.
    TraitBody,
    /// The colon of a field.
    Field,
    /// The visibility of a field.
    Visible,
    /// The first part of a field with no visibility.
    Private,
    /// Code that says only who owns a value, or that has no effect.
    Quiet,
    /// A word in place of an operator.
    Word(&'static str),
    /// A text in place of the syntax of a closure.
    Closure(&'static str),
    /// The first part of a path.
    PathStart,
    /// A name that shows with no path. The text is the full path.
    FullPath(String),
}

impl Mark {
    /// The letter and the word of the sign, as the page knows them.
    fn sign(&self) -> (char, Option<&str>) {
        match self {
            Mark::Let => ('l', None),
            Mark::Value => ('=', None),
            Mark::FieldPattern => (':', None),
            Mark::Result => ('>', None),
            Mark::Match => ('x', None),
            Mark::Return => ('r', None),
            Mark::Exit => ('R', None),
            Mark::InnerFunction => ('y', None),
            Mark::CaseEnd => ('s', None),
            Mark::Brace => ('b', None),
            Mark::CallName => ('m', None),
            Mark::CallSyntax => ('c', None),
            Mark::Makes(name) => ('K', Some(name)),
            Mark::Title => ('n', None),
            Mark::Parameters => ('p', None),
            Mark::TypeParameters => ('G', None),
            Mark::Comma => ('h', None),
            Mark::Attribute => ('a', None),
            Mark::Derive => ('D', None),
            Mark::TraitBody => ('B', None),
            Mark::Field => ('F', None),
            Mark::Visible => ('v', None),
            Mark::Private => ('o', None),
            Mark::Quiet => ('u', None),
            Mark::Word(word) => ('w', Some(word)),
            Mark::Closure(text) => ('W', Some(text)),
            Mark::PathStart => ('q', None),
            Mark::FullPath(path) => ('P', Some(path)),
        }
    }
}

/// One mark for each place, and the parts of the text that stay in one row.
#[derive(Default)]
pub(super) struct Marks {
    /// The end and the mark, by the start.
    found: BTreeMap<TextSize, (TextSize, Mark)>,
    rows: Vec<Part>,
}

impl Marks {
    /// Puts the mark on each part. It replaces a mark that is there.
    pub(super) fn set(&mut self, parts: impl IntoIterator<Item = impl Placed>, mark: &Mark) {
        let ranges = parts.into_iter().map(|part| part.range());
        self.found.extend(ranges.map(|range| (range.start(), (range.end(), mark.clone()))));
    }

    /// Puts the mark on each part that has no mark.
    pub(super) fn set_free(&mut self, parts: impl IntoIterator<Item = impl Placed>, mark: &Mark) {
        parts.into_iter().map(|part| part.range()).for_each(|range| {
            self.found.entry(range.start()).or_insert_with(|| (range.end(), mark.clone()));
        });
    }

    pub(super) fn set_return(&mut self, node: &SyntaxNode) {
        let mark = if node.first_child().is_some() { Mark::Return } else { Mark::Exit };
        self.set(node.place_of(SyntaxKind::RETURN_KW), &mark);
    }

    /// Keeps the part in one row.
    pub(super) fn keep_row(&mut self, part: impl Into<Part>) {
        self.rows.push(part.into());
    }

    fn at(&self, range: TextRange) -> Option<&Mark> {
        self.found.get(&range.start()).map(|(_, mark)| mark)
    }

    pub(super) fn is_quiet(&self, range: TextRange) -> bool {
        self.at(range) == Some(&Mark::Quiet)
    }

    pub(super) fn is_word(&self, range: TextRange) -> bool {
        matches!(self.at(range), Some(Mark::Word(_)))
    }

    /// True for a token that the flow view does not show.
    pub(super) fn is_hidden(&self, range: TextRange) -> bool {
        matches!(self.at(range), Some(Mark::Quiet | Mark::PathStart))
    }

    /// The signs of each line, in the order of the line.
    pub(super) fn signs(&self, source: &Source) -> BTreeMap<u32, Vec<Sign>> {
        let mut signs: BTreeMap<u32, Vec<Sign>> = BTreeMap::new();
        self.found.iter().for_each(|(start, (end, mark))| {
            let spot = source.spot(*start);
            let (letter, word) = mark.sign();
            signs.entry(spot.line).or_default().push(Sign {
                at: spot.at,
                size: source.solid(TextRange::new(*start, *end)),
                letter,
                word: word.map(str::to_string),
            });
        });
        signs
    }

    /// The parts that stay in one row, by each line that they touch.
    pub(super) fn patterns(&self, source: &Source) -> BTreeMap<u32, Vec<Span>> {
        let mut patterns: BTreeMap<u32, Vec<Span>> = BTreeMap::new();
        let spans = self.rows.iter().map(|part| source.span(*part));
        spans
            .flat_map(|span| (span.0.line..=span.1.line).map(move |line| (line, span)))
            .for_each(|(line, span)| patterns.entry(line).or_default().push(span));
        patterns
    }
}
