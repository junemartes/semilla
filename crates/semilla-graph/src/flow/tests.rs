//! Tests of the flow. A [`Fixture`] draws the result as lines of text, with one space in place of
//! each white space of the source.

mod boxes;
mod chains;
mod closures;
mod exits;
mod facts;
mod items;
mod lanes;
mod languages;
mod lines;
mod paths;
mod quiet;
mod rows;
mod strings;
mod types;
mod variables;
mod words;

use std::iter;
use std::path::Path;

use super::{Exit, FileFlow, FlowBox, FlowFacts, FlowInput, HeadChain, Lane, ProjectFacts, Sign, Span, Spot};
use crate::facts::{Facts, FileNames, Home, LibraryFile, Meaning, Name, Place, Symbol, ValueType};

const FILE: &str = "src/lib.rs";
const LIBRARY: &str = "/core/lib.rs";

/// A drawing with no line.
const NONE: &[String] = &[];

/// A small file and the facts about it.
struct Fixture {
    path: &'static str,
    text: &'static str,
    facts: Facts,
}

impl Fixture {
    fn new(text: &'static str) -> Fixture {
        Fixture::at(FILE, text)
    }

    /// The path gives the language.
    fn at(path: &'static str, text: &'static str) -> Fixture {
        Fixture {
            path,
            text,
            facts: Facts::default(),
        }
    }

    /// Each use of the word means the item.
    fn item(mut self, word: &str, symbol: Symbol) -> Fixture {
        let item = Meaning::Item(Self::number(self.facts.symbols.len()));
        self.facts.symbols.push(symbol);
        let part_of_word = |ch: char| ch.is_alphanumeric() || ch == '_';
        let lines = (1..).zip(self.text.lines());
        let names = lines.flat_map(|(line, text)| {
            let alone = move |at: &usize| !text[..*at].ends_with(part_of_word) && !text[at + word.len()..].starts_with(part_of_word);
            text.match_indices(word).map(|(at, _)| at).filter(alone).map(move |at| Name {
                line,
                first: Self::number(at),
                last: Self::number(at + word.len()),
                meaning: item,
                definition: false,
            })
        });
        self.facts.files.entry(self.path.to_string()).or_default().names.extend(names);
        self
    }

    /// Each use of the word means the item with this symbol text.
    fn id(self, word: &str, id: &str) -> Fixture {
        let symbol = Symbol {
            id: id.to_string(),
            ..Symbol::default()
        };
        self.item(word, symbol)
    }

    /// Each use of the word means a macro of the library with this text.
    fn library_macro(mut self, word: &str, text: &str) -> Fixture {
        let file = LibraryFile {
            text: text.to_string(),
            names: FileNames::default(),
        };
        self.facts.library.files.insert(LIBRARY.to_string(), file);
        let place = Place {
            path: LIBRARY.to_string(),
            line: 1,
            column: 0,
        };
        let symbol = Symbol {
            id: format!("core/{word}!"),
            home: Home::At {
                place,
                name: word.to_string(),
            },
            ..Symbol::default()
        };
        self.item(word, symbol)
    }

    /// The first expression with this text has the type.
    fn value(self, code: &str, text: &str) -> Fixture {
        self.coerced(code, text, None)
    }

    /// The first expression with this text has the type, and the compiler can change it.
    fn coerced(mut self, code: &str, text: &str, coerced: Option<&str>) -> Fixture {
        let start = self.text.find(code).expect("the source has the code");
        let value = ValueType {
            start: Self::number(start),
            end: Self::number(start + code.len()),
            text: text.to_string(),
            coerced: coerced.map(str::to_string),
            item: None,
        };
        self.facts.new_values.entry(self.path.to_string()).or_default().push(value);
        self
    }

    fn number(count: usize) -> u32 {
        u32::try_from(count).expect("a small source")
    }

    fn flow(&self) -> FileFlow {
        let project = ProjectFacts::new(&self.facts);
        self.input(project.new_file(self.path)).flow()
    }

    fn old_flow(&self) -> FileFlow {
        let project = ProjectFacts::new(&self.facts);
        self.input(project.old_file(self.path)).old_flow()
    }

    fn input<'a>(&'a self, facts: FlowFacts<'a>) -> FlowInput<'a> {
        FlowInput {
            path: Path::new(self.path),
            text: self.text,
            facts,
        }
    }

    /// The boxes of each function. A lane has its label in brackets.
    fn boxes(&self) -> Vec<String> {
        let functions = self.flow().functions.into_values();
        functions.flat_map(|function| self.draw_boxes(&function.boxes, 0)).collect()
    }

    fn draw_boxes(&self, boxes: &[FlowBox], depth: usize) -> Vec<String> {
        boxes.iter().flat_map(|flow_box| self.draw_box(flow_box, depth)).collect()
    }

    fn draw_box(&self, flow_box: &FlowBox, depth: usize) -> Vec<String> {
        let exit = match flow_box.exit {
            Exit::Next => String::new(),
            exit => format!(" -> {exit:?}"),
        };
        let head = Self::row(depth, &format!("{:?}: {}{exit}", flow_box.kind, self.texts(&flow_box.head)));
        let chains = self.draw_chains(&flow_box.chains, depth + 1);
        let lanes = flow_box.lanes.iter().flat_map(|lane| self.draw_lane(lane, depth + 1));
        iter::once(head).chain(chains).chain(lanes).collect()
    }

    fn draw_lane(&self, lane: &Lane, depth: usize) -> Vec<String> {
        let head = format!("[{}] {}", lane.label, self.texts(&lane.head));
        let ends = if lane.ends { " -> ends" } else { "" };
        let falls = if lane.falls { " -> next case" } else { "" };
        let head = Self::row(depth, &format!("{}{falls}{ends}", head.trim_end()));
        let tail = lane.tail.iter().map(|tail| Self::row(depth, &format!("tail {}", self.cut(*tail))));
        iter::once(head)
            .chain(self.draw_chains(&lane.chains, depth + 1))
            .chain(self.draw_boxes(&lane.boxes, depth + 1))
            .chain(tail)
            .collect()
    }

    fn draw_chains(&self, chains: &[HeadChain], depth: usize) -> Vec<String> {
        let draw = |chain: &HeadChain| {
            let calls: Vec<String> = chain.calls.iter().flat_map(|call| self.draw_lane(call, depth)).collect();
            calls
                .into_iter()
                .chain([Self::row(depth, &format!("after {}", self.texts(&chain.after)))])
        };
        chains.iter().flat_map(draw).collect()
    }

    fn row(depth: usize, text: &str) -> String {
        format!("{}{}", "  ".repeat(depth), text.trim_end())
    }

    /// Each sign with one of the letters: the letter, its text, and its word.
    fn signs(&self, letters: &str) -> Vec<String> {
        self.draw_signs(&self.flow(), letters)
    }

    fn draw_signs(&self, flow: &FileFlow, letters: &str) -> Vec<String> {
        let signs = flow.signs.iter().flat_map(|(line, signs)| signs.iter().map(move |sign| (*line, sign)));
        signs
            .filter(|(_, sign)| letters.contains(sign.letter))
            .map(|(line, sign)| self.draw_sign(line, sign))
            .collect()
    }

    fn draw_sign(&self, line: u32, sign: &Sign) -> String {
        let start = Spot { line, at: sign.at };
        let end = Spot {
            line,
            at: sign.at + sign.size,
        };
        let word = sign.word.as_ref().map_or_else(String::new, |word| format!(" = {word}"));
        let row = format!("{} {}{word}", sign.letter, self.cut(Span(start, end)));
        row.trim_end().to_string()
    }

    /// The parts that stay in one row, each one time.
    fn rows(&self) -> Vec<String> {
        let patterns = self.flow().patterns;
        let first = patterns
            .iter()
            .flat_map(|(line, spans)| spans.iter().filter(move |span| span.0.line == *line));
        first.map(|span| self.cut(*span)).collect()
    }

    fn texts(&self, spans: &[Span]) -> String {
        spans.iter().map(|span| self.cut(*span)).collect::<Vec<_>>().join(" | ")
    }

    /// The text of a span.
    fn cut(&self, span: Span) -> String {
        let spots = self.text.char_indices().scan(Spot { line: 1, at: 0 }, |next, (at, ch)| {
            let spot = *next;
            next.at += u32::from(!ch.is_whitespace());
            if ch == '\n' {
                *next = Spot { line: spot.line + 1, at: 0 };
            }
            Some((at, ch, spot))
        });
        let shown: Vec<(usize, char)> = spots
            .filter(|(_, ch, spot)| !ch.is_whitespace() && (span.0..span.1).contains(spot))
            .map(|(at, ch, _)| (at, ch))
            .collect();
        let range = shown.first().zip(shown.last());
        let text = range.map_or("", |((start, _), (last, ch))| &self.text[*start..last + ch.len_utf8()]);
        text.split_whitespace().collect::<Vec<_>>().join(" ")
    }
}
