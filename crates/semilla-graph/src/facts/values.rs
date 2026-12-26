//! The types of the values in a tree.
//!
//! The view hides a call that only borrows, copies, or converts a value. The type before the call
//! and the type after it decide this. So the collector asks for the type of each method call with
//! no argument, and for the type of its receiver. It also asks for the type of each macro call
//! with a string literal: the type tells if the macro gives a text.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use anyhow::Result;
use semilla_syntax::rs::{Edition, SyntaxKind, SyntaxNode, TextRange, ast};

use super::ValueType;
use super::hover::Hover;
use super::server::{Position, Question, Server};
use super::sources::Uri;
use super::text::{Text, on_all_cores};

/// The expressions of one file whose types the view needs.
struct Expressions {
    path: String,
    text: Text,
    /// The first byte of each expression, and the byte after it.
    ranges: BTreeSet<(u32, u32)>,
}

impl Expressions {
    /// The expressions of a file, or `None` for a file that is not a UTF-8 text: rust-analyzer
    /// does not load such a file.
    fn of(tree: &Path, path: &str) -> Option<Expressions> {
        let text = Text::read(&tree.join(path)).ok()?;
        let root = ast::SourceFile::parse(&text.text, Edition::Edition2021).syntax_node();
        let ranges = root.descendants().flat_map(|node| Expressions::at(&node));
        Some(Expressions {
            path: path.to_string(),
            ranges: ranges.map(|range| (range.start().into(), range.end().into())).collect(),
            text,
        })
    }

    /// The expressions at one node of the syntax tree.
    fn at(node: &SyntaxNode) -> Vec<TextRange> {
        let child = |node: &SyntaxNode, kind| node.children().find(|child| child.kind() == kind);
        match node.kind() {
            SyntaxKind::METHOD_CALL_EXPR => {
                let plain = child(node, SyntaxKind::ARG_LIST).is_some_and(|arguments| arguments.first_child().is_none());
                let receiver = node.first_child_or_token().filter(|_| plain);
                receiver.map_or(Vec::new(), |receiver| vec![node.text_range(), receiver.text_range()])
            }
            SyntaxKind::MACRO_EXPR => {
                let arguments = child(node, SyntaxKind::MACRO_CALL).and_then(|call| child(&call, SyntaxKind::TOKEN_TREE));
                let mut tokens = arguments.iter().flat_map(SyntaxNode::children_with_tokens);
                let text = tokens.any(|token| token.kind() == SyntaxKind::STRING);
                text.then(|| node.text_range()).into_iter().collect()
            }
            _ => Vec::new(),
        }
    }

    fn questions(&self, tree: &Path) -> impl Iterator<Item = Question> {
        let file = Uri::of(&tree.join(&self.path));
        self.ranges.iter().map(move |(start, end)| Question {
            file: file.clone(),
            position: Position::Over {
                start: self.text.point(*start).into(),
                end: self.text.point(*end).into(),
            },
        })
    }
}

impl Server {
    /// The types of the values in `files` of a tree, by file. A value with no known type has no
    /// entry.
    pub(super) fn values(&mut self, tree: &Path, files: &[String]) -> Result<BTreeMap<String, Vec<ValueType>>> {
        let files = on_all_cores(files, |path| Expressions::of(tree, path));
        let files: Vec<Expressions> = files.into_iter().flatten().collect();
        let questions: Vec<Question> = files.iter().flat_map(|file| file.questions(tree)).collect();
        let mut answers = self.ask::<Hover>("hover", &questions)?.into_iter();
        let known = files.into_iter().map(|file| {
            let values = file.ranges.iter().zip(answers.by_ref());
            let values = values.filter_map(|(range, answer)| ValueType::of(*range, &answer?)).collect();
            (file.path, values)
        });
        Ok(known.filter(|(_, values): &(String, Vec<ValueType>)| !values.is_empty()).collect())
    }
}

impl ValueType {
    fn of((start, end): (u32, u32), answer: &Hover) -> Option<ValueType> {
        let shown = answer.expression()?;
        Some(ValueType {
            start,
            end,
            text: shown.kind.to_string(),
            coerced: shown.coerced.map(str::to_string),
            item: shown.item.map(str::to_string),
        })
    }
}
