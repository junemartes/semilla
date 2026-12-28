//! The grammar of constrained rewrites and shared binding blocks.

use crate::intent::{Entry, Op, Parser};
use crate::shown::Shown as _;

type Parsed<T> = Result<(T, usize), String>;

impl Parser {
    pub(crate) fn binding(&mut self, i: usize) -> Parsed<Entry> {
        let (mut pattern, next) = self.block(i + 1)?;
        let (conditions, next) = crate::conditions::Clause::parse(&self.intent.src, next)?;
        pattern.conditions = conditions.into_boxed_slice();
        let span = self.span(i, next);
        let head = self.intent.src.tokens.text[span.0..span.1].line();
        let (body, end) = self.body(next)?;
        Ok((
            Entry::Bind {
                pattern,
                head,
                line: self.line(i),
                body,
            },
            end,
        ))
    }

    pub(crate) fn pair(&mut self, i: usize, word: &str) -> Parsed<Op> {
        let (mut old, next) = self.block(i)?;
        let (new, next) = self.block(self.arrow(next)?)?;
        let (conditions, next) = crate::conditions::Clause::parse(&self.intent.src, next)?;
        old.conditions = conditions.into_boxed_slice();
        let (except, next) = self.except(next)?;
        let (inner, end) = self.inner(next)?;
        let op = if word == "replace" {
            Op::Replace { old, new, inner }
        } else {
            Op::Rewrite { old, new, inner, except }
        };
        Ok((op, end))
    }
}
