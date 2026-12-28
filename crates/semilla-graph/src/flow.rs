//! The control flow boxes and the signs of one source file.
//!
//! A box holds ranges of source text. A sign tells the page what to show in place of some
//! characters. The rows of a card can have line breaks that the source does not have, so a
//! place counts only the characters that are not white space.

mod boxes;
mod chains;
mod closures;
mod code;
mod controls;
mod facts;
mod lanes;
mod marks;
mod paths;
mod quiet;
mod rows;
mod scopes;
mod signs;
mod source;
mod strings;
mod switches;
#[cfg(test)]
mod tests;
mod tokens;
mod types;
mod variables;
mod words;

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

use boxes::Boxes;
use code::Code;
use controls::Controls;
pub use facts::{FlowFacts, ProjectFacts};
use signs::Signs;
use source::LineText;

use crate::tree::FileTree;

/// The text of one file and what the project knows about it.
pub struct FlowInput<'a> {
    /// The path gives the language.
    pub path: &'a Path,
    /// The unchanged text of the file: the facts count its bytes. A line can end with `\r\n`, and
    /// the flow is the same as with `\n`.
    pub text: &'a str,
    pub facts: FlowFacts<'a>,
}

impl FlowInput<'_> {
    /// The boxes and the signs of a file of the new tree.
    #[must_use]
    pub fn flow(&self) -> FileFlow {
        let text = LineText::new(self.text);
        let tree = FileTree::parse(self.path, text.text());
        let code = Code::new(&text, &tree, &self.facts);
        let controls = Controls::new(&code);
        let mut boxes = Boxes::new(&controls);
        let functions = boxes.functions();
        let mut signs = Signs {
            code: &code,
            marks: boxes.marks,
            closures: boxes.closures,
        };
        signs.add();
        FileFlow { functions, ..signs.file() }
    }

    /// The signs, the strings, and the types of a file of the old tree. Only its deleted lines
    /// show, and they have no box. A line has the signs that it has in a new file.
    #[must_use]
    pub fn old_flow(&self) -> FileFlow {
        FileFlow {
            functions: BTreeMap::new(),
            captures: Vec::new(),
            ..self.flow()
        }
    }
}

/// A line, and the count of the characters before the place on that line with no white space.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Spot {
    pub line: u32,
    pub at: u32,
}

/// The text from the first spot to the character before the second spot.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Span(pub Spot, pub Spot);

/// All that the syntax tree gives for the cards of one file.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileFlow {
    /// Each function with a body on more than one line, by the line of its name.
    pub functions: BTreeMap<u32, FunctionFlow>,
    /// The variables in the text of a format string. The index does not have them.
    pub captures: Vec<Capture>,
    /// The signs of each line, in the order of the line.
    pub signs: BTreeMap<u32, Vec<Sign>>,
    /// The patterns that touch each line. The rows of one pattern stay one row.
    pub patterns: BTreeMap<u32, Vec<Span>>,
    pub strings: Vec<MacroString>,
    pub types: Vec<ExplicitType>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FunctionFlow {
    /// The end of the head: the place after the opening brace.
    pub body: Spot,
    pub boxes: Vec<FlowBox>,
    /// The line of each `return` that leaves an inner function with no box, from the first line.
    pub inner_returns: Vec<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlowBox {
    pub kind: BoxKind,
    /// The statements of a run, or the head of a decision, a loop, or a chain.
    pub head: Vec<Span>,
    pub lanes: Vec<Lane>,
    pub exit: Exit,
    /// The chains in the head, in the order of the text.
    pub chains: Vec<HeadChain>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum BoxKind {
    /// Statements that run one after the other.
    Run,
    If,
    Match,
    Loop,
    /// A method chain. Each lane is one call.
    Chain,
    /// A closure that is not an argument of a chain.
    Closure,
    /// A closure with a name, or an inner function.
    Definition,
    /// A block with a head, which runs one time: `try` with its handlers, or `with`.
    Scope,
}

/// How the last statement of a box leaves it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Exit {
    /// The next box runs.
    #[default]
    Next,
    Return,
    Break,
    Continue,
    /// A call that does not return, such as `panic!()` or `exit(1)`.
    Stop,
    /// No path goes from the box to the next box: a chain at the end of a `return` or a `break`, or a
    /// scope that always leaves. For a loop, only a `break` goes to the next box.
    Leaves,
}

/// One way through a box: a branch, a case, the body of a loop, or a call of a chain.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lane {
    /// The label of the page: `yes`, `no`, a call, `each`, …
    pub label: String,
    pub head: Vec<Span>,
    pub boxes: Vec<FlowBox>,
    /// True when no path of the lane goes to the box after it.
    pub ends: bool,
    /// True for a case that runs on into the next case.
    pub falls: bool,
    /// The text after the inner boxes.
    pub tail: Vec<Span>,
    pub chains: Vec<HeadChain>,
}

/// A chain in a head, and the text of the head after it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeadChain {
    pub calls: Vec<Lane>,
    pub after: Vec<Span>,
}

/// A variable in the text of a format string.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Capture {
    pub line: u32,
    /// The bytes of the name on the line.
    pub first: u32,
    pub last: u32,
    /// The line and the byte column of the definition.
    pub home: (u32, u32),
}

/// What the page shows in place of some characters. The place and the size count the characters
/// that are not white space.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sign {
    /// The count of the characters before the sign on its line.
    pub at: u32,
    /// The count of the characters from the first one to the last one. The last one can be on a
    /// line below.
    pub size: u32,
    /// The kind of the sign, as the page knows it.
    pub letter: char,
    /// The word that the page shows, for a sign that has one.
    pub word: Option<String>,
}

/// A string literal that is one argument of a macro.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MacroString {
    pub name: String,
    pub argument: u32,
    /// The count of the places in the string that take an argument after it.
    pub places: u32,
    /// The count of the arguments after the string that have no name.
    pub after: u32,
    /// The arguments that can go into the string.
    pub moves: Option<StringMoves>,
    /// From the string to the end of the call.
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StringMoves {
    /// Each place in the string, the count of its characters, and its argument.
    pub places: Vec<(Spot, u32, Span)>,
    /// The text that goes: from the comma after the string to the end of the arguments.
    pub gone: Span,
}

/// The explicit type of a variable or of an argument.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExplicitType {
    /// The line and the byte column of each name of the pattern.
    pub names: Vec<(u32, u32)>,
    /// The pattern and the type with no white space.
    pub pattern: String,
    pub text: String,
    /// From the colon to the end of the type.
    pub span: Span,
    /// The `=` before the value.
    pub equal: Option<Spot>,
}
