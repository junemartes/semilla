//! The lines of a `#if` that stand in the middle of a statement, a list, or a block.
//!
//! A grammar reads a `#if` only around whole statements. In `if (a)`, `#ifdef B`, `f();`, `#endif`,
//! it reads no function around the lines. So the grammar gets spaces in the place of such lines.
//! When the branches cannot stand one after the other, it gets the first one only. The tree keeps
//! the tokens of the lines and of the other branches.

use std::ops::Range;

use super::macros::Tokens;

/// The lines of one `#if`, from its first line to its `#endif`, or the line of another directive,
/// as ranges of tokens.
type Lines = Vec<Range<usize>>;

/// The search for the lines to hide.
struct Branches<'t, 'a> {
    tokens: &'t Tokens<'a>,
    /// True for each token that the grammar does not get.
    hidden: Vec<bool>,
    ranges: Vec<Range<usize>>,
    /// For each token, the last token before it and the first one from it on that are in no
    /// directive.
    last: Vec<Option<usize>>,
    next: Vec<Option<usize>>,
}

impl Tokens<'_> {
    /// The tokens of the `#if` lines and the branches that the grammar does not get. `known` are
    /// the tokens that are hidden for another reason.
    pub(super) fn split_branches(&self, known: &[Range<usize>]) -> Vec<Range<usize>> {
        let mut hidden = vec![false; self.0.len()];
        for range in known {
            hidden[range.clone()].fill(true);
        }
        let code = |i: usize| !self.0[i].directive;
        let last = (0..self.0.len()).scan(None, |last, i| Some(std::mem::replace(last, if code(i) { Some(i) } else { *last })));
        let back = (0..self.0.len()).rev().scan(None, |next, i| {
            *next = if code(i) { Some(i) } else { *next };
            Some(*next)
        });
        let mut next: Vec<Option<usize>> = back.collect();
        next.reverse();
        let start = Branches {
            tokens: self,
            hidden,
            ranges: Vec::new(),
            last: last.collect(),
            next,
        };
        // An inner `#if` ends first, so it comes before the one around it.
        self.conditions().iter().fold(start, |all, lines| all.hide(lines)).ranges
    }

    /// The lines of each `#if` and each other directive, in the order of their ends.
    fn conditions(&self) -> Vec<Lines> {
        let starts = (0..self.0.len()).filter(|i| self.0[*i].first && self.0[*i].directive && self.text(*i) == "#");
        let (_, done) = starts.fold((Vec::<Lines>::new(), Vec::new()), |(mut open, mut done), i| {
            let line = i..self.line_end(i);
            match self.text(i + 1) {
                "if" | "ifdef" | "ifndef" => open.push(vec![line]),
                "elif" | "elifdef" | "elifndef" | "else" => open.iter_mut().rev().take(1).for_each(|lines| lines.push(line.clone())),
                "endif" => done.extend(open.pop().map(|lines| lines.into_iter().chain([line]).collect())),
                _ => done.push(vec![line]),
            }
            (open, done)
        });
        done
    }
}

impl Branches<'_, '_> {
    /// True for a token of code that the grammar gets.
    fn is_code(&self, i: usize) -> bool {
        !self.hidden[i] && !self.tokens.0[i].directive
    }

    fn hide(mut self, lines: &[Range<usize>]) -> Self {
        let branches: Vec<Vec<usize>> = lines
            .windows(2)
            .map(|pair| (pair[0].end..pair[1].start).filter(|i| self.is_code(*i)).collect())
            .collect();
        let near = |at: Option<usize>, side: &[Option<usize>], step: usize| {
            std::iter::successors(at, |i| side.get(i + step).copied().flatten()).find(|i| !self.hidden[*i])
        };
        let end = lines.last().and_then(|end| self.next.get(end.end).copied().flatten());
        let next = near(end, &self.next, 1);
        let last = near(self.last[lines[0].start], &self.last, 0);
        let split = last.is_some_and(|last| self.is_open(last)) || branches.iter().any(|branch| self.is_part(branch, next));
        if !split {
            return self;
        }
        let ends_list = |branch: &Vec<usize>| branch.last().is_none_or(|last| self.tokens.text(*last) == ",");
        let first_only = !branches.iter().all(ends_list);
        let others = lines.windows(2).skip(1).filter(|_| first_only).map(|pair| pair[0].end..pair[1].start);
        let ranges: Vec<Range<usize>> = lines.iter().cloned().chain(others).filter(|range| !range.is_empty()).collect();
        for range in &ranges {
            self.hidden[range.clone()].fill(true);
        }
        self.ranges.extend(ranges);
        self
    }

    /// True when the code that ends with token `last` needs more code: `if (a)`, `x =`, `f(a,`.
    fn is_open(&self, last: usize) -> bool {
        let tokens = self.tokens;
        match tokens.text(last) {
            ";" | "}" | ":" => false,
            "{" => self.is_list(last),
            ")" => tokens
                .before_brackets(last)
                .is_some_and(|word| matches!(tokens.text(word), "if" | "while" | "for" | "switch")),
            _ => !(tokens.is_macro(last) && tokens.0[last].first),
        }
    }

    /// True for the `{` of the values of a list or of the names of an `enum`.
    fn is_list(&self, open: usize) -> bool {
        let tokens = self.tokens;
        let head = |at: &usize| tokens.is_word(*at) || matches!(tokens.text(*at), ":" | "::");
        let is_enum = (0..open).rev().take_while(head).any(|at| tokens.text(at) == "enum");
        let last = open.checked_sub(1);
        is_enum || last.is_some_and(|last| matches!(tokens.text(last), "=" | "," | "(" | "]" | "return"))
    }

    /// True for a branch that is a part of a statement, or that opens or closes a block. `next` is
    /// the token after the `#endif`.
    fn is_part(&self, branch: &[usize], next: Option<usize>) -> bool {
        let (Some(first), Some(last)) = (branch.first(), branch.last()) else {
            return false;
        };
        let text = |at: usize| self.tokens.text(at);
        let depths = branch.iter().scan(0_i32, |depth, at| {
            *depth += match text(*at) {
                "{" | "(" | "[" => 1,
                "}" | ")" | "]" => -1,
                _ => 0,
            };
            Some(*depth)
        });
        let depths: Vec<i32> = depths.collect();
        let closed = depths.last() == Some(&0) && depths.iter().all(|depth| *depth >= 0);
        let follows = matches!(text(*first), "else" | "," | ")" | "=" | "|" | "&" | "?" | "." | "+");
        // The head of a function, with its body after the `#endif`.
        let head = text(*last) == ")" && next.is_some_and(|next| text(next) == "{");
        !closed || follows || head || self.is_open(*last)
    }
}
