//! The strings in the arguments of a macro, and the arguments that can go into them.

use std::sync::LazyLock;

use regex::{Captures, Regex};
use semilla_syntax::rs::{AstNode as _, SyntaxElement, SyntaxKind, SyntaxNode, TextRange, TextSize, ast};

use super::code::Code;
use super::source::Part;
use super::{MacroString, StringMoves};

/// A place in a format string, and the text that only looks like one: an escape and a double brace.
static HOLE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\\u\{[^}]*\}|\\[^u]|\{\{|\}\}|\{(?<name>\w*)(?<format>:[^{}]*)?\}").expect("a correct pattern"));

/// An argument with more bytes does not go into the string.
const SHORT_ARGUMENT: u32 = 40;

/// The arguments of one call of a macro.
struct Arguments {
    name: String,
    /// The parts between the commas, with their comments.
    parts: Vec<Vec<SyntaxElement>>,
    commas: Vec<TextRange>,
    end: TextSize,
}

/// One place in a format string.
struct Hole<'a> {
    /// The byte after the opening brace, from the start of the string.
    start: usize,
    name: &'a str,
    /// The number of the argument, for a place with a number.
    number: Option<u32>,
    format: &'a str,
}

impl<'a> Hole<'a> {
    fn all(text: &'a str) -> Vec<Hole<'a>> {
        HOLE.captures_iter(text).filter_map(|found| Self::of(&found)).collect()
    }

    fn of(found: &Captures<'a>) -> Option<Hole<'a>> {
        let name = found.name("name")?;
        Some(Hole {
            start: name.start(),
            name: name.as_str(),
            number: name.as_str().parse().ok(),
            format: found.name("format").map_or("", |format| format.as_str()),
        })
    }

    /// True for a place that takes an argument after the string.
    fn takes_argument(&self) -> bool {
        self.name.is_empty() || self.number.is_some()
    }
}

impl Arguments {
    fn of(node: &SyntaxNode) -> Option<Arguments> {
        let call = ast::MacroCall::cast(node.clone())?;
        let tree = call.token_tree()?.syntax().clone();
        let kids: Vec<SyntaxElement> = tree.children_with_tokens().collect();
        let inner = kids.get(1..kids.len().checked_sub(1)?)?;
        let is_comma = |kid: &SyntaxElement| kid.kind() == SyntaxKind::COMMA;
        let solid = |part: &[SyntaxElement]| {
            part.iter()
                .filter(|kid| kid.kind() != SyntaxKind::WHITESPACE)
                .cloned()
                .collect::<Vec<_>>()
        };
        let mut parts: Vec<Vec<SyntaxElement>> = inner.split(is_comma).map(solid).collect();
        parts.pop_if(|last| last.is_empty());
        Some(Arguments {
            name: call.path()?.segment()?.name_ref()?.text().to_string(),
            parts,
            commas: inner.iter().filter(|kid| is_comma(kid)).map(SyntaxElement::text_range).collect(),
            end: tree.text_range().end(),
        })
    }

    /// The text of an argument.
    fn range(part: &[SyntaxElement]) -> TextRange {
        part.iter().map(SyntaxElement::text_range).reduce(TextRange::cover).unwrap_or_default()
    }

    /// The argument `at` when it is only a string.
    fn string(&self, at: usize) -> Option<&SyntaxElement> {
        match self.parts[at].as_slice() {
            [only] if only.kind() == SyntaxKind::STRING => Some(only),
            _ => None,
        }
    }
}

impl Code<'_> {
    /// Each string that is one argument of a macro.
    pub(super) fn strings(&self) -> Vec<MacroString> {
        let calls: Vec<Arguments> = self.root.descendants().filter_map(|node| Arguments::of(&node)).collect();
        let strings = calls.iter().flat_map(|call| (0..call.parts.len()).filter_map(|at| self.string(call, at)));
        strings.collect()
    }

    fn string(&self, call: &Arguments, at: usize) -> Option<MacroString> {
        let range = call.string(at)?.text_range();
        let text = self.source.text(range);
        let holes = Hole::all(text);
        let own: Vec<&Hole> = holes.iter().filter(|hole| hole.takes_argument()).collect();
        let numbers: Vec<u32> = own.iter().filter_map(|hole| hole.number).collect();
        let after = &call.parts[at + 1..];
        let named = after
            .iter()
            .filter(|part| part.get(1).is_some_and(|sign| sign.kind() == SyntaxKind::EQ))
            .count();
        let in_order = numbers.is_empty() || numbers.len() == own.len() && numbers.is_sorted_by(|one, two| one < two);
        // A `$` or a `*` in the format takes one more argument.
        let is_simple = text.is_ascii() && in_order && !holes.iter().any(|hole| hole.format.contains(['$', '*']));
        let one_each = named == 0 && !own.is_empty() && own.len() == after.len();
        // `{0}` can be there two times, so the largest number gives the count.
        let without_number = u32::try_from(own.len() - numbers.len()).ok()?;
        Some(MacroString {
            name: call.name.clone(),
            argument: u32::try_from(at).ok()?,
            places: numbers.iter().filter_map(|number| number.checked_add(1)).fold(without_number, u32::max),
            after: u32::try_from(after.len() - named).ok()?,
            moves: (is_simple && one_each && after.iter().all(|part| self.is_short_argument(part)))
                .then(|| self.moves(call, at, range.start(), &own))
                .flatten(),
            span: self.source.span(Part::new(range.start(), call.end)),
        })
    }

    /// True for an argument that has room in the string.
    fn is_short_argument(&self, part: &[SyntaxElement]) -> bool {
        let range = Arguments::range(part);
        let (first, last) = self.source.lines(range);
        first == last && range.len() <= TextSize::new(SHORT_ARGUMENT) && !part.iter().any(|kid| kid.kind() == SyntaxKind::COMMENT)
    }

    /// The arguments after the string number `at`, each with its place in the string.
    fn moves(&self, call: &Arguments, at: usize, start: TextSize, holes: &[&Hole]) -> Option<StringMoves> {
        let arguments = call.parts[at + 1..].iter().map(|part| Arguments::range(part));
        let places = holes.iter().zip(arguments).map(|(hole, argument)| {
            let place = start + TextSize::try_from(hole.start).ok()?;
            Some((self.source.spot(place), TextSize::of(hole.name).into(), self.source.span(argument)))
        });
        let last_comma = call.commas.get(call.parts.len() - 1).copied();
        let last = last_comma.unwrap_or_else(|| Arguments::range(call.parts.last().map_or(&[], Vec::as_slice)));
        Some(StringMoves {
            places: places.collect::<Option<_>>()?,
            gone: self.source.span(Part::new(call.commas.get(at)?.start(), last.end())),
        })
    }
}
