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
    /// A sign (` `, `-`, `+`), the file and the number of the line, and the text. A `-` line
    /// is a line of the old tree, each other line a line of the new tree.
    Code(char, Spot, String),
    /// A note in place of lines.
    Note(String),
    /// A note in place of lines that the view counts with a sign: the lines of new or removed
    /// code above a limit, and the lines of a table of literals.
    Fold(String, Vec<(char, Spot)>),
    /// A note in place of the changed lines of a place that are equal to the lines of an
    /// earlier place of the statement: the view counts them with a sign.
    Same(String, Vec<(char, Spot)>),
}

/// The file and the number of a line.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Spot {
    pub(crate) file: String,
    pub(crate) line: usize,
}

/// Two runs of lines, each with its file and the number of its first line.
pub(crate) struct LineDiff<'a> {
    pub(crate) old: (&'a [String], usize),
    pub(crate) new: (&'a [String], usize),
    pub(crate) files: (&'a str, &'a str),
}

impl LineDiff<'_> {
    /// The changed lines, each with at most `CONTEXT` kept lines around it. Lines are equal
    /// when their texts are equal without the spaces at the start and at the end.
    pub(crate) fn hunks(&self) -> Vec<Line> {
        self.hunks_by(|_, _| true)
    }

    /// The hunks, where two lines with equal texts are kept only when `same` holds for their
    /// numbers (the old line and the new line).
    pub(crate) fn hunks_by(&self, same: impl Fn(usize, usize) -> bool) -> Vec<Line> {
        let ops = self.ops_by(same);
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
                let file = if *sign == '-' { self.files.0 } else { self.files.1 };
                let spot = Spot {
                    file: file.to_string(),
                    line: *number,
                };
                gap.then(|| Line::Note("…".to_string()))
                    .into_iter()
                    .chain(std::iter::once(Line::Code(*sign, spot, (*text).to_string())))
            })
            .collect()
    }

    /// Each line as kept (` `), removed (`-`), or added (`+`), with its line number, in the
    /// order of a unified diff. Two lines with equal texts are kept only when `same` holds for
    /// their numbers.
    pub(crate) fn ops_by(&self, same: impl Fn(usize, usize) -> bool) -> Vec<(char, usize, &str)> {
        let ((a, a0), (b, b0)) = (self.old, self.new);
        let eq = |i: usize, j: usize| a[i].trim() == b[j].trim() && same(a0 + i, b0 + j);
        let head = (0..a.len().min(b.len())).take_while(|k| eq(*k, *k)).count();
        let tail = (1..=(a.len() - head).min(b.len() - head))
            .take_while(|k| eq(a.len() - k, b.len() - k))
            .count();
        let (mid_a, mid_b) = (&a[head..a.len() - tail], &b[head..b.len() - tail]);
        let matched = if mid_a.len() * mid_b.len() <= ALIGN_LIMIT {
            Lcs {
                k: mid_a.len(),
                m: mid_b.len(),
            }
            .run(|i, j| eq(head + i, head + j))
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
    /// that each of its lines has. When `marks` is not empty, it has the marks of each line,
    /// which print in a column after the line number.
    pub(crate) fn text(lines: &[Line], marks: &[String], indent: usize, out: &mut String) {
        let margin = lines
            .iter()
            .filter_map(|line| match line {
                Line::Code(_, _, text) if !text.trim().is_empty() => Some(text.len() - text.trim_start().len()),
                _ => None,
            })
            .min()
            .unwrap_or(0);
        let pad = " ".repeat(indent);
        let width = marks.iter().map(|mark| mark.chars().count()).max().unwrap_or(0);
        let text: String = lines
            .iter()
            .enumerate()
            .map(|(k, line)| match line {
                Line::Code(sign, spot, text) => {
                    let code = text.get(margin..).unwrap_or(text.trim_start()).trim_end();
                    let mark = marks.get(k).map_or_else(String::new, |mark| format!(" {mark:<width$}"));
                    format!("{pad}{sign}{:>5}{mark}  {code}\n", spot.line)
                }
                Line::Note(note) | Line::Fold(note, ..) | Line::Same(note, ..) => format!("{pad}       {note}\n"),
            })
            .collect();
        out.push_str(&text);
    }

    /// The lines with each kept line that is more than `CONTEXT` lines away from a changed line
    /// of its run (the lines between two notes) left out, and a note "…" for each gap. A run
    /// with no changed line goes; a note other than "…" stays.
    pub(crate) fn trim(lines: &[Line]) -> Vec<Line> {
        let runs = lines.split(|line| matches!(line, Line::Note(note) if note == "…"));
        let kept: Vec<Vec<Line>> = runs
            .map(|run| {
                let changed: Vec<usize> = run
                    .iter()
                    .enumerate()
                    .filter(|(_, line)| !matches!(line, Line::Code(' ', ..)))
                    .map(|(k, _)| k)
                    .collect();
                let near = |k: usize| changed.iter().any(|c| c.abs_diff(k) <= CONTEXT);
                let shown: Vec<usize> = (0..run.len()).filter(|k| near(*k)).collect();
                shown
                    .iter()
                    .enumerate()
                    .flat_map(|(n, k)| {
                        let gap = n > 0 && shown[n - 1] + 1 < *k;
                        gap.then(|| Line::Note("…".to_string()))
                            .into_iter()
                            .chain(std::iter::once(run[*k].clone()))
                    })
                    .collect()
            })
            .filter(|run: &Vec<Line>| !run.is_empty())
            .collect();
        kept.join(&Line::Note("…".to_string()))
    }

    /// The lines with each blank line with a sign left out when no line of its run of lines
    /// with that sign has text: a blank line is no change of its own.
    pub(crate) fn no_lone_blanks(lines: &[Line]) -> Vec<Line> {
        let blank = |line: &Line| matches!(line, Line::Code(sign, _, text) if *sign != ' ' && text.trim().is_empty());
        let sign = |line: &Line| match line {
            Line::Code(sign, _, _) => *sign,
            _ => ' ',
        };
        let runs = lines.chunk_by(|a, b| sign(a) == sign(b) && sign(a) != ' ');
        runs.flat_map(|run| {
            let lone = run.iter().all(blank);
            run.iter().filter(move |line| !(lone && blank(line))).cloned()
        })
        .collect()
    }

    /// True if the line is a removed or an added line of code.
    pub(crate) fn is_change(&self, sign: char) -> bool {
        matches!(self, Line::Code(s, _, _) if *s == sign)
    }

    /// A line of code of the new or the old side of a file.
    pub(crate) fn code(sign: char, file: &str, line: usize, text: String) -> Line {
        Line::Code(
            sign,
            Spot {
                file: file.to_string(),
                line,
            },
            text,
        )
    }

    /// The lines that this line prints or counts with a sign other than ` `.
    pub(crate) fn signed(&self) -> Vec<(char, &Spot)> {
        match self {
            Line::Code(sign, spot, _) if *sign != ' ' => vec![(*sign, spot)],
            Line::Fold(_, spots) | Line::Same(_, spots) => spots.iter().map(|(sign, spot)| (*sign, spot)).collect(),
            _ => Vec::new(),
        }
    }
}
