//! The lines of code of the review view: a line diff of two runs of lines with a context of
//! kept lines, and the text of the lines with a sign and a line number.

use crate::pairs::Lcs;

/// The kept lines that the view shows on each side of a changed line.
const CONTEXT: usize = 2;

/// The largest product of the line counts that the diff aligns. Above it, each line between
/// the equal start and the equal end of the two runs is removed and added.
const ALIGN_LIMIT: usize = 4_000_000;

/// One line of the view.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Line {
    /// A sign (` `, `-`, `+`), a line number, and the text.
    Code(char, usize, String),
    /// A note in place of lines.
    Note(String),
}

/// Two runs of lines, each with the number of its first line.
pub(crate) struct LineDiff<'a> {
    pub(crate) old: (&'a [String], usize),
    pub(crate) new: (&'a [String], usize),
}

impl LineDiff<'_> {
    /// The changed lines, each with at most `CONTEXT` kept lines around it. Lines are equal
    /// when their texts are equal without the spaces at the start and at the end.
    pub(crate) fn hunks(&self) -> Vec<Line> {
        let ops = self.ops();
        let changed: Vec<usize> = ops.iter().enumerate().filter(|(_, op)| op.0 != ' ').map(|(k, _)| k).collect();
        let near = |k: usize| {
            let at = changed.partition_point(|c| *c + CONTEXT < k);
            changed.get(at).is_some_and(|c| c.abs_diff(k) <= CONTEXT)
        };
        let shown: Vec<usize> = (0..ops.len()).filter(|k| near(*k)).collect();
        shown
            .iter()
            .enumerate()
            .flat_map(|(n, k)| {
                let gap = n > 0 && shown[n - 1] + 1 < *k;
                let (sign, number, text) = &ops[*k];
                gap.then(|| Line::Note("…".to_string()))
                    .into_iter()
                    .chain(std::iter::once(Line::Code(*sign, *number, (*text).to_string())))
            })
            .collect()
    }

    /// Each line as kept (` `), removed (`-`), or added (`+`), with its line number, in the
    /// order of a unified diff.
    pub(crate) fn ops(&self) -> Vec<(char, usize, &str)> {
        let ((a, a0), (b, b0)) = (self.old, self.new);
        let eq = |x: &String, y: &String| x.trim() == y.trim();
        let head = a.iter().zip(b).take_while(|(x, y)| eq(x, y)).count();
        let tail = a[head..].iter().rev().zip(b[head..].iter().rev()).take_while(|(x, y)| eq(x, y)).count();
        let (mid_a, mid_b) = (&a[head..a.len() - tail], &b[head..b.len() - tail]);
        let matched = if mid_a.len() * mid_b.len() <= ALIGN_LIMIT {
            Lcs {
                k: mid_a.len(),
                m: mid_b.len(),
            }
            .run(|i, j| eq(&mid_a[i], &mid_b[j]))
        } else {
            Vec::new()
        };
        let kept = |j: usize| (' ', b0 + j, b[j].as_str());
        let mut at = (head, head);
        let middle: Vec<(char, usize, &str)> = matched
            .into_iter()
            .map(|(i, j)| (i + head, j + head))
            .chain(std::iter::once((a.len() - tail, b.len() - tail)))
            .flat_map(|(i, j)| {
                let from = at;
                at = (i + 1, j + 1);
                let removed = (from.0..i).map(|k| ('-', a0 + k, a[k].as_str()));
                let added = (from.1..j).map(|k| ('+', b0 + k, b[k].as_str()));
                let same = (i < a.len() - tail).then(|| kept(j));
                removed.chain(added).chain(same).collect::<Vec<_>>()
            })
            .collect();
        let start = (0..head).map(kept);
        let end = (b.len() - tail..b.len()).map(|j| (' ', b0 + j, b[j].as_str()));
        start.chain(middle).chain(end).collect()
    }
}

impl Line {
    /// The lines as text, each with `indent` spaces before it; the code without the indent
    /// that each of its lines has.
    pub(crate) fn text(lines: &[Line], indent: usize, out: &mut String) {
        let margin = lines
            .iter()
            .filter_map(|line| match line {
                Line::Code(_, _, text) if !text.trim().is_empty() => Some(text.len() - text.trim_start().len()),
                _ => None,
            })
            .min()
            .unwrap_or(0);
        let pad = " ".repeat(indent);
        let text: String = lines
            .iter()
            .map(|line| match line {
                Line::Code(sign, number, text) => {
                    let code = text.get(margin..).unwrap_or(text.trim_start()).trim_end();
                    format!("{pad}{sign}{number:>5}  {code}\n")
                }
                Line::Note(note) => format!("{pad}       {note}\n"),
            })
            .collect();
        out.push_str(&text);
    }

    /// True if the line is a removed or an added line of code.
    pub(crate) fn is_change(&self, sign: char) -> bool {
        matches!(self, Line::Code(s, _, _) if *s == sign)
    }
}
