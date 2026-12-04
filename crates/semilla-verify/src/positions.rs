//! The position of each fact in the line diff of the step, and the cover check (design 55.2
//! and 55.4). A position comes from the syntax tree: the range of the changed node, or the
//! lines of the changed own tokens. No part of this module searches a source text.

use std::collections::{BTreeMap, BTreeSet};

use semilla_core::{Category, Position, StepReport};
use semilla_syntax::cover::{self, LineToken, Shape, TokenClass};
use semilla_syntax::tree::Pos;
use semilla_syntax::{Edit, EditKind, Item, ItemKind, Node, NodePair, Refactor, Renames, Workspace};

use crate::linediff::{self, GitHunk, Texts};
use crate::{StepInput, StepOutcome};

/// [R102.2-1] The changed lines of each edit, and of each fact of the positions pass with its
/// edits (see `StepOutcome::edit_lines`).
#[derive(Clone, Debug, Default)]
pub struct EditLines {
    pub lines: BTreeMap<usize, Vec<Position>>,
    pub facts: Vec<(Vec<usize>, Vec<Position>)>,
}

mod facts;
mod open;
mod order;
mod pairs;
mod places;
mod state;

/// The tokens that only close, open, or divide a part of the tree.
const DELIMITERS: [&str; 8] = ["{", "}", "(", ")", "[", "]", ",", ";"];

const OLD: usize = 0;
const NEW: usize = 1;

/// The limit of the edit distance of one diff. A diff above the limit has no equal line (or
/// token) between its equal start and its equal end: each line there is a changed line.
const DISTANCE_LIMIT: usize = 2000;

/// The pairs of equal elements of two lists, in order (the diff of Myers). `eq(i, j)` compares
/// element `i` of the first list with element `j` of the second list.
pub(crate) fn matches(n: usize, m: usize, eq: &impl Fn(usize, usize) -> bool) -> Vec<(usize, usize)> {
    let mut start = 0;
    while start < n && start < m && eq(start, start) {
        start += 1;
    }
    let mut end = 0;
    while end < n - start && end < m - start && eq(n - 1 - end, m - 1 - end) {
        end += 1;
    }
    let mut out: Vec<(usize, usize)> = (0..start).map(|index| (index, index)).collect();
    out.extend(
        middle(n - start - end, m - start - end, &|i, j| eq(start + i, start + j))
            .into_iter()
            .map(|(i, j)| (start + i, start + j)),
    );
    out.extend((0..end).map(|index| (n - end + index, m - end + index)));
    out
}

// The names follow the paper of Myers (1986): `n`, `m`, `k`, and the points `x`, `y`. The
// casts follow the paper too: a position below 0 compares as a large unsigned value, so it is
// outside the lists.
#[allow(clippy::many_single_char_names, clippy::cast_possible_wrap, clippy::cast_sign_loss)]
fn middle(n: usize, m: usize, eq: &impl Fn(usize, usize) -> bool) -> Vec<(usize, usize)> {
    if n == 0 || m == 0 {
        return Vec::new();
    }
    let max = (n + m).min(DISTANCE_LIMIT) as isize;
    let offset = max + 1;
    // For each diagonal `k` (x - y): the last x of the path with the current distance.
    let mut ends = vec![0isize; 2 * offset as usize + 1];
    let mut trace: Vec<Vec<isize>> = Vec::new();
    for distance in 0..=max {
        // The row before this distance: the diagonals from -(distance + 1) to distance + 1.
        trace.push(ends[(offset - distance - 1) as usize..=(offset + distance + 1) as usize].to_vec());
        let mut k = -distance;
        while k <= distance {
            let get = |k: isize| ends[(offset + k) as usize];
            let mut x = if down(get, k, distance) { get(k + 1) } else { get(k - 1) + 1 };
            let mut y = x - k;
            while (x as usize) < n && (y as usize) < m && eq(x as usize, y as usize) {
                x += 1;
                y += 1;
            }
            ends[(offset + k) as usize] = x;
            if x as usize >= n && y as usize >= m {
                // The walk back: each run on a diagonal gives pairs of equal elements.
                let mut out = Vec::new();
                let (mut x, mut y) = (n as isize, m as isize);
                for back in (0..=distance).rev() {
                    let k = x - y;
                    if back == 0 {
                        while x > 0 {
                            x -= 1;
                            y -= 1;
                            out.push((x as usize, y as usize));
                        }
                        break;
                    }
                    let row = &trace[back as usize];
                    let get = |k: isize| row[(k + back + 1) as usize];
                    // The path comes from the diagonal `before` with one step, then a run.
                    let before = if down(get, k, back) { k + 1 } else { k - 1 };
                    let from_x = get(before);
                    let run_start = if before > k { from_x } else { from_x + 1 };
                    while x > run_start {
                        x -= 1;
                        y -= 1;
                        out.push((x as usize, y as usize));
                    }
                    (x, y) = (from_x, from_x - before);
                }
                out.reverse();
                return out;
            }
            k += 2;
        }
    }
    Vec::new()
}

/// The path to diagonal `k` at `distance` comes down from diagonal `k + 1` (else across from
/// `k - 1`). `row(k)` is the last x on diagonal `k` of the row before.
fn down(row: impl Fn(isize) -> isize, k: isize, distance: isize) -> bool {
    k == -distance || (k != distance && row(k - 1) < row(k + 1))
}

/// The source place of a module on one side (design 56.3).
struct ModulePlace {
    /// The file of the module, or the file of its block.
    file: String,
    /// True for a module with a block.
    inline: bool,
    /// The first and the last line of the place. A file has each of its lines.
    lines: (usize, usize),
    /// For a module with a file: the file and the lines of its `mod` line. A crate root has
    /// none.
    header: Option<(String, usize, usize)>,
    /// The name of the module.
    name: String,
}

impl ModulePlace {
    fn of(workspace: &Workspace, path: &str) -> Option<ModulePlace> {
        let item = workspace.items.get(path).filter(|item| item.kind == ItemKind::Mod);
        let name = path.rsplit("::").next().unwrap_or("").split('#').next().unwrap_or("").to_string();
        match workspace.module_files.get(path) {
            Some(file) => Some(ModulePlace {
                file: file.clone(),
                inline: false,
                lines: (1, usize::MAX),
                header: item.map(|item| (item.file.clone(), item.line_start, item.line_end)),
                name,
            }),
            None => item.map(|item| ModulePlace {
                file: item.file.clone(),
                inline: true,
                lines: (item.line_start, item.line_end),
                header: None,
                name,
            }),
        }
    }
}

/// The fact of a module with a new source place: the file of the fact, and its lines by file.
struct PlaceFact {
    file: String,
    category: Category,
    description: String,
    lines: BTreeMap<String, [BTreeSet<usize>; 2]>,
    /// The path of the module item in the old tree. A crate root has no item.
    item: Option<String>,
}

/// One side of a changed file.
#[derive(Default)]
struct Side {
    /// Each line without its line ending.
    lines: Vec<String>,
    /// The line ending of each line: 0 (none, the end of the file), 1 (LF), 2 (CRLF).
    endings: Vec<u8>,
    /// The tokens, for a file that Semilla parses.
    shape: Option<Shape>,
    /// For each line (from 0): the indexes of its tokens with a meaning.
    tokens_at: Vec<Vec<usize>>,
}

impl Side {
    fn new(text: Option<&String>, parsed: bool, edition: Option<semilla_syntax::rs::Edition>) -> Side {
        let Some(text) = text else { return Side::default() };
        let mut side = Side::default();
        for line in text.split_inclusive('\n') {
            let (body, ending) = match line.strip_suffix("\r\n") {
                Some(body) => (body, 2),
                None => match line.strip_suffix('\n') {
                    Some(body) => (body, 1),
                    None => (line, 0),
                },
            };
            side.lines.push(body.to_string());
            side.endings.push(ending);
        }
        side.tokens_at = vec![Vec::new(); side.lines.len()];
        if parsed {
            let shape = cover::shape(text, edition.unwrap_or(semilla_syntax::rs::Edition::Edition2021));
            for (index, token) in shape.tokens.iter().enumerate() {
                if token.void {
                    continue;
                }
                for line in token.start.0..=token.end_line {
                    if let Some(list) = side.tokens_at.get_mut(line - 1) {
                        list.push(index);
                    }
                }
            }
            side.shape = Some(shape);
        }
        side
    }

    fn tokens(&self) -> &[LineToken] {
        self.shape.as_ref().map_or(&[], |shape| &shape.tokens)
    }

    /// The lines (from 1) of the tokens of a class between two places, without the tokens in
    /// a `skip` range.
    fn token_lines(&self, from: Pos, to: Pos, skip: &[(Pos, Pos)], accept: &impl Fn(&LineToken) -> bool) -> BTreeSet<usize> {
        let tokens = self.tokens();
        let first = tokens.partition_point(|token| token.start < from);
        let mut out = BTreeSet::new();
        for token in tokens[first..].iter().take_while(|token| token.start < to) {
            if token.void || !accept(token) || skip.iter().any(|(start, end)| *start <= token.start && token.start < *end) {
                continue;
            }
            out.extend(token.start.0..=token.end_line);
        }
        out
    }
}

/// The line diff of one file of the step (design 55.8). The diff starts as the diff of the
/// line diff command. [`FileDiff::slide`] moves a block to the place that agrees with the
/// tree: the result is a diff with the same count of changed lines. Each changed line of the
/// result is a changed line of the command, or it has the same text as one changed line of
/// the command that is an equal line of the result (`alias`).
struct FileDiff {
    sides: [Side; 2],
    /// The pairs of equal lines (from 0), in order. A pair with two different line endings is
    /// a pair of changed lines of the command.
    pairs: Vec<(usize, usize)>,
    /// True for a Rust file that Semilla parses on each side that has it.
    parsed: bool,
    /// The hunks of the line diff command.
    git: Vec<GitHunk>,
    /// For each side: a changed line of this diff (from 1) that is an equal line of the
    /// command, to its changed line of the command. The two lines have the same text.
    alias: [BTreeMap<usize, usize>; 2],
}

/// Writes that the line `gained` (from 0) is now a changed line and the line `lost` is now an
/// equal line. The two lines have the same text: `gained` gets the line of the command of
/// `lost`.
fn swap(alias: &mut BTreeMap<usize, usize>, gained: usize, lost: usize) {
    let git = alias.remove(&(lost + 1)).unwrap_or(lost + 1);
    if git != gained + 1 {
        alias.insert(gained + 1, git);
    }
}

/// The start of one side of a hunk of the command, from 0. A side with the count 0 has the
/// number of the line before the hunk.
fn hunk_start(side: (usize, usize)) -> usize {
    if side.1 == 0 { side.0 } else { side.0.saturating_sub(1) }
}

/// The pairs of the equal lines of a diff with the hunks `hunks`. In a hunk, a pair of lines
/// with the same text and different line endings is a pair too: the two lines are changed
/// lines, and the line-ending fact has them.
fn pairs_of(sides: &[Side; 2], hunks: &[GitHunk]) -> Vec<(usize, usize)> {
    let mut pairs = Vec::new();
    let (mut a, mut b) = (0, 0);
    for hunk in hunks {
        let (next_a, next_b) = (hunk_start(hunk.old), hunk_start(hunk.new));
        pairs.extend((a..next_a).zip(b..next_b));
        let (n, m) = (hunk.old.1, hunk.new.1);
        if n > 0 && m > 0 {
            let same = |i: usize, j: usize| {
                sides[OLD].lines[next_a + i] == sides[NEW].lines[next_b + j] && sides[OLD].endings[next_a + i] != sides[NEW].endings[next_b + j]
            };
            pairs.extend(matches(n, m, &same).into_iter().map(|(i, j)| (next_a + i, next_b + j)));
        }
        (a, b) = (next_a + n, next_b + m);
    }
    pairs.extend((a..sides[OLD].lines.len()).zip(b..sides[NEW].lines.len()));
    pairs
}

/// The hunks of the diff of Semilla, in the form of the command: the result if git gives no
/// line diff. A line is equal only with an equal line ending, as in git.
fn own_hunks(texts: &Texts) -> Vec<GitHunk> {
    let (old, new) = (linediff::full_lines(texts.old), linediff::full_lines(texts.new));
    let mut out = Vec::new();
    let (mut a, mut b) = (0, 0);
    let end = (old.len(), new.len());
    for (i, j) in matches(old.len(), new.len(), &|i, j| old[i] == new[j])
        .into_iter()
        .chain(std::iter::once(end))
    {
        if i > a || j > b {
            let side = |from: usize, to: usize| if to > from { (from + 1, to - from) } else { (from, 0) };
            out.push(GitHunk {
                old: side(a, i),
                new: side(b, j),
            });
        }
        (a, b) = (i + 1, j + 1);
    }
    out
}

/// One hunk of a line diff: the changed lines (from 1, the end is not in the range) of each
/// side.
#[derive(Clone, Copy, Debug)]
struct Hunk {
    range: [(usize, usize); 2],
}

impl FileDiff {
    /// The line of the command (from 1) for a changed line of this diff.
    fn git_line(&self, side: usize, line: usize) -> usize {
        self.alias[side].get(&line).copied().unwrap_or(line)
    }

    /// True for a pair of equal lines of the command: the two line endings are equal.
    fn exact(&self, pair: (usize, usize)) -> bool {
        self.sides[OLD].endings[pair.0] == self.sides[NEW].endings[pair.1]
    }

    fn hunks(&self) -> Vec<Hunk> {
        let mut out = Vec::new();
        let (mut old, mut new) = (0, 0);
        let end = (self.sides[OLD].lines.len(), self.sides[NEW].lines.len());
        for &(a, b) in self.pairs.iter().chain(std::iter::once(&end)) {
            if a > old || b > new {
                out.push(Hunk {
                    range: [(old + 1, a + 1), (new + 1, b + 1)],
                });
            }
            (old, new) = (a + 1, b + 1);
        }
        out
    }

    /// The first rule of [`FileDiff::slide`], for each hunk: the hunk is between the pairs
    /// `gap - 1` and `gap`, from `start` to `after`. True if a pair of equal lines changed.
    fn pair_again(&mut self, gap: usize, start: (usize, usize), after: (usize, usize), good: &[BTreeSet<usize>; 2]) -> bool {
        for side in [NEW, OLD] {
            let pick = |pair: (usize, usize)| if side == OLD { pair.0 } else { pair.1 };
            let (lines, ends) = (&self.sides[side].lines, &self.sides[side].endings);
            let is_good = |line: usize| good[side].contains(&(line + 1)) || self.sides[side].tokens_at.get(line).is_some_and(std::vec::Vec::is_empty);
            let free = |line: usize, pair: usize| lines[line] == lines[pair] && ends[line] == ends[pair] && !is_good(line) && is_good(pair);
            // The equal line after the hunk: the last line of the hunk that can replace it.
            if gap < self.pairs.len() && self.exact(self.pairs[gap]) {
                let pair = pick(self.pairs[gap]);
                if let Some(line) = (pick(start)..pick(after)).rev().find(|line| free(*line, pair)) {
                    if side == OLD {
                        self.pairs[gap].0 = line;
                    } else {
                        self.pairs[gap].1 = line;
                    }
                    swap(&mut self.alias[side], pair, line);
                    return true;
                }
            }
            // The equal line before the hunk: the first line of the hunk that can replace it.
            if gap > 0 && self.exact(self.pairs[gap - 1]) {
                let pair = pick(self.pairs[gap - 1]);
                if let Some(line) = (pick(start)..pick(after)).find(|line| free(*line, pair)) {
                    if side == OLD {
                        self.pairs[gap - 1].0 = line;
                    } else {
                        self.pairs[gap - 1].1 = line;
                    }
                    swap(&mut self.alias[side], pair, line);
                    return true;
                }
            }
        }
        false
    }

    /// Moves each hunk with lines on one side only to the place with the most `good` lines
    /// (design 55.2). A block of added lines can slide if the line before it is equal to its
    /// last line, or the line after it is equal to its first line: each place is a correct diff.
    fn slide(&mut self, good: &[BTreeSet<usize>; 2], exact: &[BTreeSet<usize>; 2]) {
        let mut gap = 0;
        while gap <= self.pairs.len() {
            let before = if gap == 0 { None } else { Some(self.pairs[gap - 1]) };
            let after = self
                .pairs
                .get(gap)
                .copied()
                .unwrap_or((self.sides[OLD].lines.len(), self.sides[NEW].lines.len()));
            let start = before.map_or((0, 0), |(a, b)| (a + 1, b + 1));
            let counts = [after.0 - start.0, after.1 - start.1];
            if counts == [0, 0] {
                gap += 1;
                continue;
            }
            // The equal line after the hunk (or before it) can be equal to a line of the hunk.
            // Then the pair of equal lines can use that line of the hunk: the count of
            // changed lines is the same, and each of the two places is a correct diff. Semilla
            // takes the place with one more line of the changed tokens of an edit (`exact`).
            // Each change adds one such line: the loop ends. A block of added lines with such
            // a line becomes two blocks.
            if self.pair_again(gap, start, after, exact) {
                continue;
            }
            let side = match counts {
                [0, _] => NEW,
                [_, 0] => OLD,
                _ => {
                    gap += 1;
                    continue;
                }
            };
            let pick = |pair: (usize, usize)| if side == OLD { pair.0 } else { pair.1 };
            let other = |pair: (usize, usize)| if side == OLD { pair.1 } else { pair.0 };
            let (first, count) = (pick(start), counts[side]);
            let (lines, ends) = (&self.sides[side].lines, &self.sides[side].endings);
            let twin = |a: usize, b: usize| lines[a] == lines[b] && ends[a] == ends[b];
            let is_good = |line: usize| good[side].contains(&(line + 1)) || self.sides[side].tokens_at.get(line).is_some_and(std::vec::Vec::is_empty);
            // The count of the lines that the block can go up, and that it can go down. The
            // block goes only past a pair of equal lines of the command.
            let mut up = 0;
            while gap > up
                && self.exact(self.pairs[gap - 1 - up])
                && pick(self.pairs[gap - 1 - up]) + up + 1 == first
                && other(self.pairs[gap - 1 - up]) + up + 1 == other(start)
                && twin(first - 1 - up, first + count - 1 - up)
            {
                up += 1;
            }
            let mut down = 0;
            while gap + down < self.pairs.len()
                && self.exact(self.pairs[gap + down])
                && pick(self.pairs[gap + down]) == first + count + down
                && other(self.pairs[gap + down]) == other(start) + down
                && twin(first + down, first + count + down)
            {
                down += 1;
            }
            let score = |shift: isize| {
                (0..count)
                    .filter(|index| is_good(first.checked_add_signed(shift).expect("the shift stays in the list") + index))
                    .count()
            };
            let mut best = (score(0), 0isize);
            for shift in (1..=crate::num::signed(up)).map(|step| -step).chain(1..=crate::num::signed(down)) {
                let value = score(shift);
                if value > best.0 {
                    best = (value, shift);
                }
            }
            let shift = best.1;
            let set = |pair: &mut (usize, usize), value: usize| if side == OLD { pair.0 = value } else { pair.1 = value };
            if shift < 0 {
                // The equal lines before the block go after it.
                let steps = shift.unsigned_abs();
                for index in 0..steps {
                    let value = first + count - steps + index;
                    set(&mut self.pairs[gap - steps + index], value);
                }
                // One line at a time: the line above the block joins it, and its last line
                // leaves it. The two lines have the same text.
                for step in 1..=steps {
                    swap(&mut self.alias[side], first - step, first + count - step);
                }
                gap -= steps;
            } else if shift > 0 {
                let steps = shift.unsigned_abs();
                for index in 0..steps {
                    set(&mut self.pairs[gap + index], first + index);
                }
                for step in 1..=steps {
                    swap(&mut self.alias[side], first + count + step - 1, first + step - 1);
                }
                gap += steps;
            }
            gap += 1;
        }
    }
}

/// The lines of one edit on one side of one file.
struct Scope {
    file: String,
    side: usize,
    /// The lines of the changed tokens: the node, the own tokens, or the tokens of a class.
    lines: BTreeSet<usize>,
    /// The lines to use if no line of `lines` is a changed line.
    wide: BTreeSet<usize>,
}

/// The items of each file of one tree.
struct ItemIndex<'a> {
    by_file: BTreeMap<&'a str, Vec<&'a Item>>,
}

impl<'a> ItemIndex<'a> {
    fn new(workspace: &'a Workspace) -> ItemIndex<'a> {
        let mut by_file: BTreeMap<&str, Vec<&Item>> = BTreeMap::new();
        for item in workspace.items.values() {
            by_file.entry(item.file.as_str()).or_default().push(item);
        }
        ItemIndex { by_file }
    }

    /// The ranges of the items in the lines of `item`.
    fn nested(&self, item: &Item) -> Vec<(Pos, Pos)> {
        let (start, end) = item_range(item);
        self.by_file
            .get(item.file.as_str())
            .into_iter()
            .flatten()
            .filter(|other| other.path != item.path)
            .map(|other| item_range(other))
            .filter(|(other_start, other_end)| start <= *other_start && *other_end <= end && (start, end) != (*other_start, *other_end))
            .collect()
    }
}

fn item_range(item: &Item) -> (Pos, Pos) {
    ((item.line_start, item.col_start), (item.line_end, item.col_end))
}

fn span(from: usize, to: usize) -> BTreeSet<usize> {
    (from..=to).collect()
}

/// The lines of an item-level edit: the tokens of the class of the edit in the head of the
/// item (the item without its body and without the items in it).
fn item_scope(item: &Item, kind: EditKind, side: usize, diffs: &BTreeMap<String, FileDiff>, index: &ItemIndex) -> Option<Scope> {
    let diff = diffs.get(&item.file)?;
    let source = &diff.sides[side];
    let (start, end) = item_range(item);
    let full = span(item.line_start, item.line_end);
    if matches!(kind, EditKind::ItemAdded | EditKind::ItemRemoved) || source.shape.is_none() {
        return Some(Scope {
            file: item.file.clone(),
            side,
            lines: full.clone(),
            wide: full,
        });
    }
    let mut skip = index.nested(item);
    let body = item.body.as_ref().filter(|body| body.start.0 > 0).map(|body| (body.start, body.end));
    if matches!(
        kind,
        EditKind::Inserted | EditKind::Deleted | EditKind::Moved | EditKind::Modified | EditKind::Replaced
    ) {
        // An edit of the full body, or of the value of an item with no body node.
        let lines = match body {
            Some((from, to)) => span(from.0, to.0),
            None => source.token_lines(start, end, &skip, &|token| token.class == TokenClass::Code),
        };
        return Some(Scope {
            file: item.file.clone(),
            side,
            lines,
            wide: full,
        });
    }
    if kind == EditKind::Comment {
        // The plain comments of the lines of the item are in its `docs` (design 39.1, rule 4).
        let lines = source.token_lines((item.line_start, 0), (item.line_end + 1, 0), &[], &|token| {
            token.class == TokenClass::Comment
        });
        return Some(Scope {
            file: item.file.clone(),
            side,
            lines,
            wide: full,
        });
    }
    skip.extend(body);
    let class = match kind {
        EditKind::Visibility => TokenClass::Visibility,
        EditKind::Attrs => TokenClass::Attribute,
        EditKind::Docs => TokenClass::Doc,
        _ => TokenClass::Code,
    };
    let lines = source.token_lines(start, end, &skip, &|token| token.class == class);
    let wide = source.token_lines(start, end, &skip, &|_| true);
    Some(Scope {
        file: item.file.clone(),
        side,
        lines,
        wide,
    })
}

/// The lines of a node edit: the range of the node, or the lines of its own tokens for an
/// edit of the own tokens (design 52.1).
fn node_scope(item: &Item, node: &Node, edit: &Edit, side: usize, diffs: &BTreeMap<String, FileDiff>, index: &ItemIndex) -> Option<Scope> {
    if node.start.0 == 0 {
        // A node that is not made from the tokens of one syntax node (a part of a signature).
        return item_scope(item, EditKind::Signature, side, diffs, index);
    }
    let diff = diffs.get(&item.file)?;
    let wide = span(node.start.0, node.end.0);
    // Design 59, B-a: the position has each line of each node that the text of the fact
    // shows. An edit of the own tokens shows the own tokens only (design 52.1). A `Modified`
    // edit with the full text of the node shows the full node.
    let text = if side == OLD {
        edit.text_before.as_ref()
    } else {
        edit.text_after.as_ref()
    };
    let full_text = text == Some(&node.text);
    let mut lines = if edit.kind == EditKind::Modified && !full_text && diff.sides[side].shape.is_some() {
        let children: Vec<(Pos, Pos)> = node.children.iter().map(|child| (child.start, child.end)).collect();
        diff.sides[side].token_lines(node.start, node.end, &children, &|_| true)
    } else {
        wide.clone()
    };
    // The statements that a move passes over, and the region of an extract or an inline.
    match &edit.refactor {
        // R72.1-1 (part d): an arm edit has the lines of the whole arm.
        Some(Refactor::Moved { jumped: regions } | Refactor::Extract { region: regions, .. } | Refactor::Inline { region: regions, .. }) => {
            for (from, to) in &regions[side] {
                if from.0 > 0 {
                    lines.extend(from.0..=to.0);
                }
            }
        }
        // The point where an arm comes in (a place of no length) has no line.
        Some(Refactor::Arm { region, passed }) => {
            for (from, to) in region[side].iter().chain(&passed[side]).filter(|(from, to)| from.0 > 0 && from != to) {
                lines.extend(from.0..=to.0);
            }
        }
        None => {}
    }
    Some(Scope {
        file: item.file.clone(),
        side,
        lines,
        wide,
    })
}

/// The lines of an edit on each side.
fn edit_scopes(edit: &Edit, input: &StepInput, diffs: &BTreeMap<String, FileDiff>, indexes: &[ItemIndex; 2]) -> Vec<Scope> {
    // The lines of an edit of a file: an inner attribute, an inner doc comment, or the full
    // file. `files` gives the file of each side.
    let file_scopes = |files: [Option<&String>; 2]| -> Vec<Scope> {
        let mut out = Vec::new();
        for side in [OLD, NEW] {
            let Some(file) = files[side] else { continue };
            let Some(diff) = diffs.get(file) else { continue };
            let source = &diff.sides[side];
            let full = span(1, source.lines.len());
            let class = match edit.kind {
                EditKind::Docs => Some(TokenClass::Doc),
                EditKind::Attrs => Some(TokenClass::Attribute),
                _ => None,
            };
            out.push(match class {
                Some(class) if source.shape.is_some() => {
                    let end = (source.lines.len() + 1, 0);
                    Scope {
                        file: file.clone(),
                        side,
                        lines: source.token_lines((0, 0), end, &[], &|token| token.top && token.class == class),
                        wide: source.token_lines((0, 0), end, &[], &|token| token.top),
                    }
                }
                _ => Scope {
                    file: file.clone(),
                    side,
                    lines: full.clone(),
                    wide: full,
                },
            });
        }
        out
    };
    // The inner attributes and the inner doc lines of a module file: the edit names the
    // module, and its lines are in the file of the module. The `mod` item of the module is in
    // a different file. An edit of the outer attributes of the `mod` item has the file of the
    // item.
    if matches!(edit.kind, EditKind::Docs | EditKind::Attrs) {
        let inner: [Option<&String>; 2] = [(input.before, &edit.before), (input.after, &edit.after)].map(|(workspace, anchor)| {
            anchor
                .as_ref()
                .filter(|anchor| anchor.path.is_empty())
                .and_then(|anchor| workspace.inner_attrs.get(&anchor.item))
                .map(|(file, _)| file)
        });
        if edit.file.as_ref().is_some_and(|file| inner.iter().flatten().any(|inner| *inner == file)) {
            return file_scopes(inner.map(|file| file.or(edit.file.as_ref())));
        }
    }
    let mut out = Vec::new();
    for (side, (anchor, workspace)) in [(&edit.before, input.before), (&edit.after, input.after)].into_iter().enumerate() {
        let Some(anchor) = anchor else { continue };
        let scope = match semilla_syntax::resolve(workspace, anchor) {
            Some(semilla_syntax::Resolved::Item(item)) => item_scope(item, edit.kind, side, diffs, &indexes[side]).map(|mut scope| {
                // Design 59, B-a: a body that a step adds to a function or removes from it is
                // in the text of the fact ("body removed from …: `{ … }`"). The position has
                // each line of the body.
                let node = if side == OLD { edit.node_before } else { edit.node_after };
                if edit.kind == EditKind::Signature
                    && node == Some("body")
                    && let Some(body) = item.body.as_ref().filter(|body| body.start.0 > 0)
                {
                    scope.lines.extend(body.start.0..=body.end.0);
                }
                scope
            }),
            Some(semilla_syntax::Resolved::Node(item, node)) => node_scope(item, node, edit, side, diffs, &indexes[side]),
            // The node is not in the tree (a part of a signature with no node): the item.
            None => workspace.items.get(&anchor.item).and_then(|item| {
                item_scope(
                    item,
                    if anchor.path.is_empty() { edit.kind } else { EditKind::Signature },
                    side,
                    diffs,
                    &indexes[side],
                )
            }),
        };
        out.extend(scope);
    }
    if out.is_empty() {
        out = file_scopes([edit.file.as_ref(), edit.file.as_ref()]);
    }
    out
}

/// The line diff of each file with a different text in the two trees (design 55.8): the
/// hunks of the line diff command. The second result is true if git gave no line diff: then
/// the hunks are the hunks of the diff of Semilla.
fn file_diffs(input: &StepInput) -> (BTreeMap<String, FileDiff>, bool) {
    fn text<'w>(workspace: &'w Workspace, file: &str) -> Option<&'w String> {
        workspace.rust_files.get(file).or_else(|| workspace.other_files.get(file))
    }
    let mut files: BTreeSet<&String> = BTreeSet::new();
    for workspace in [input.before, input.after] {
        files.extend(workspace.rust_files.keys());
        files.extend(workspace.other_files.keys());
    }
    let changed: Vec<(&String, Option<&String>, Option<&String>)> = files
        .into_iter()
        .map(|file| (file, text(input.before, file), text(input.after, file)))
        .filter(|(_, old, new)| old != new)
        .collect();
    let texts: Vec<Texts> = changed
        .iter()
        .map(|(_, old, new)| Texts {
            old: old.map(String::as_str),
            new: new.map(String::as_str),
        })
        .collect();
    let (hunks, own) = if texts.is_empty() {
        (Vec::new(), false)
    } else {
        match linediff::git_hunks(&texts) {
            Some(hunks) => (hunks, false),
            None => (texts.iter().map(own_hunks).collect(), true),
        }
    };
    let mut out = BTreeMap::new();
    for ((file, old, new), git) in changed.into_iter().zip(hunks) {
        let parsed = [(old, input.before), (new, input.after)]
            .iter()
            .all(|(text, workspace)| text.is_none() || workspace.parsed_files.contains(file));
        let sides = [
            Side::new(old, parsed, input.before.editions.get(file).copied()),
            Side::new(new, parsed, input.after.editions.get(file).copied()),
        ];
        let pairs = pairs_of(&sides, &git);
        out.insert(
            file.clone(),
            FileDiff {
                sides,
                pairs,
                parsed,
                git,
                alias: Default::default(),
            },
        );
    }
    (out, own)
}

/// What the cover check knows about a changed line with no fact.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Open {
    /// The tokens of the line are equal on the two sides, or the line has no token.
    Equal,
    /// Each changed token of the line is a plain comment.
    Comment,
    /// A token of the line changes and no fact has the line.
    Token,
    /// The tokens of the line are equal, and its hunk has a changed token with no fact. A
    /// later rule can give that token a fact (a moved item, the same items in a new order).
    Pending,
}

/// The lines of the facts: (file, side, line) to the indexes of the facts.
type Claims = BTreeMap<(String, usize, usize), Vec<usize>>;

/// True if the pair of paths (`old`, `new`) of the map follows the pair (`from`, `to`) of a
/// fact: the same pair, or a path with the same change of the module and of the name.
fn follows(old: &str, new: &str, from: &str, to: &str) -> bool {
    if old == from {
        return new == to;
    }
    let (from_module, from_name) = from.rsplit_once("::").unwrap_or(("", from));
    let (to_module, to_name) = to.rsplit_once("::").unwrap_or(("", to));
    let Some(rest) = old.strip_prefix(from_module).filter(|_| !from_module.is_empty()) else {
        return false;
    };
    format!("{to_module}{}", rest.replace(from_name, to_name)) == new
}

fn claim(claims: &mut Claims, file: &str, side: usize, line: usize, fact: usize) {
    let list = claims.entry((file.to_string(), side, line)).or_default();
    if !list.contains(&fact) {
        list.push(fact);
    }
}

/// The positions of the changed lines `lines` of a file, as lines of the line diff command
/// (design 55.8).
fn position_list(diffs: &BTreeMap<String, FileDiff>, file: &str, lines: &[BTreeSet<usize>; 2]) -> Vec<Position> {
    let diff = diffs.get(file);
    let mut out = Vec::new();
    for side in [NEW, OLD] {
        out.extend(lines[side].iter().map(|line| {
            let line = diff.map_or(*line, |diff| diff.git_line(side, *line));
            Position {
                file: file.to_string(),
                old: side == OLD,
                start: line,
                end: line,
            }
        }));
    }
    Position::normal(out)
}

/// True if a `use` item can name a macro in textual scope: a path of the item has one
/// segment (`use two;`, `pub(crate) use two as three;`, `use {two, a::b};`). `key`: the tokens
/// of the item with one space between them. A key that the function cannot read gives true.
pub(crate) fn one_segment_use(key: &str) -> bool {
    let tokens: Vec<&str> = key.split(' ').collect();
    let Some(start) = tokens.iter().position(|token| *token == "use") else {
        return true;
    };
    // For each open group: true if a path is before the group.
    let mut rooted = vec![false];
    for index in start + 1..tokens.len() {
        let (before, after) = (tokens[index - 1], tokens.get(index + 1).copied());
        match tokens[index] {
            "{" => rooted.push(rooted.last().copied().unwrap_or(false) || before == "::"),
            "}" => {
                rooted.pop();
            }
            "::" | "," | ";" | "as" | "*" | "self" | "super" | "crate" => {}
            _ => {
                if before != "::" && before != "as" && after != Some("::") && !rooted.last().copied().unwrap_or(false) {
                    return true;
                }
            }
        }
    }
    false
}

/// The ranges of lines of the nodes around an edit on one side, from the smallest one: each
/// node above the node of the edit, the item, each item around it, and the file.
fn wider_ranges(
    edit: &Edit,
    side: usize,
    input: &StepInput,
    diffs: &BTreeMap<String, FileDiff>,
    indexes: &[ItemIndex; 2],
) -> Vec<(String, (usize, usize))> {
    let (anchor, workspace) = if side == OLD {
        (&edit.before, input.before)
    } else {
        (&edit.after, input.after)
    };
    let mut out: Vec<(String, (usize, usize))> = Vec::new();
    // An edit with a node on the other side only has no node on this side.
    if anchor.is_none() && (edit.before.is_some() || edit.after.is_some()) {
        return out;
    }
    let mut file = edit.file.clone();
    if let Some(item) = anchor.as_ref().and_then(|anchor| workspace.items.get(&anchor.item)) {
        let anchor = anchor.as_ref().unwrap();
        for depth in (1..anchor.path.len()).rev() {
            let above = semilla_core::Anchor {
                item: anchor.item.clone(),
                path: anchor.path[..depth].to_vec(),
            };
            if let Some(semilla_syntax::Resolved::Node(_, node)) = semilla_syntax::resolve(workspace, &above)
                && node.start.0 > 0
            {
                out.push((item.file.clone(), (node.start.0, node.end.0)));
            }
        }
        out.push((item.file.clone(), (item.line_start, item.line_end)));
        let mut around: Vec<(usize, usize)> = indexes[side]
            .by_file
            .get(item.file.as_str())
            .into_iter()
            .flatten()
            .filter(|other| other.line_start <= item.line_start && item.line_end <= other.line_end)
            .map(|other| (other.line_start, other.line_end))
            .collect();
        around.sort_by_key(|(start, end)| end - start);
        out.extend(around.into_iter().map(|lines| (item.file.clone(), lines)));
        file = Some(item.file.clone());
    }
    if let Some(file) = file
        && let Some(diff) = diffs.get(&file)
    {
        out.push((file, (1, diff.sides[side].lines.len())));
    }
    out.dedup();
    out
}

/// True if the tree compare pairs a token with an equal token (design 59, B-b and B-d). The
/// owner of the token is the smallest item that has it, and the item needs a partner of its
/// kind. A token of the body is equal if the lowest node pair around it has equal tokens, or
/// if the token is an own token of that pair (in no child) and the own tokens of the pair are
/// equal. A token of the head of the item is equal if the head of the pair is equal: the
/// name, the signature, and the list of the members for a code token, the attributes, the docs (with the
/// plain comments of the item), or the visibility for a token of that class. The compare is
/// strict: a rename map makes no token equal here. Each other token is not equal.
fn equal_token<'w>(
    side: usize,
    file: &str,
    token: &LineToken,
    indexes: &[ItemIndex<'w>; 2],
    node_pairs: &BTreeMap<String, Vec<semilla_syntax::NodePair>>,
    partner: &impl Fn(usize, &Item) -> Option<&'w Item>,
) -> bool {
    let at = token.start;
    let Some(item) = indexes[side]
        .by_file
        .get(file)
        .into_iter()
        .flatten()
        .copied()
        .filter(|item| (item.line_start, item.col_start) <= at && at < (item.line_end, item.col_end))
        .max_by_key(|item| ((item.line_start, item.col_start), std::cmp::Reverse((item.line_end, item.col_end))))
    else {
        return false;
    };
    if item.kind == ItemKind::Use {
        return false;
    }
    let Some(other) = partner(side, item).filter(|other| other.kind == item.kind) else {
        return false;
    };
    let old_item = if side == OLD { item } else { other };
    match token.class {
        TokenClass::Comment | TokenClass::Doc => return item.docs == other.docs,
        TokenClass::Attribute => return item.attrs == other.attrs,
        TokenClass::Visibility => return item.vis == other.vis,
        TokenClass::Code => {}
    }
    let Some(body) = item.body.as_ref().filter(|body| body.start.0 > 0 && body.start <= at && at < body.end) else {
        // The name of an item is not in the signature of each kind (a field): a pair by a
        // rename has two names.
        let name = |path: &str| path.rsplit(['.', ':']).next().unwrap_or("").to_string();
        return name(&item.path) == name(&other.path) && item.signature == other.signature && item.members == other.members;
    };
    if other.body.is_none() {
        return false;
    }
    // The nodes around the token, from the body down.
    let mut chain: Vec<&Node> = vec![body];
    while let Some(child) = chain.last().and_then(|node| {
        node.children
            .iter()
            .find(|child| child.start.0 > 0 && child.start <= at && at < child.end)
    }) {
        chain.push(child);
    }
    let Some(pairs) = node_pairs.get(&old_item.path) else { return false };
    for (depth, node) in chain.iter().enumerate().rev() {
        // A pair only for the control flow graph (R60.3-10) does not count here.
        let Some(pair) = pairs
            .iter()
            .find(|pair| !pair.graph_only && pair.ranges[side] == (node.start, node.end) && pair.kinds[side] == node.kind)
        else {
            continue;
        };
        return pair.equal || (depth + 1 == chain.len() && pair.own_equal);
    }
    false
}

fn count(value: usize, noun: &str) -> String {
    format!("{value} {noun}{}", if value == 1 { "" } else { "s" })
}

/// The ranges of the two sides of each pair.
type RangePairs = Vec<[Vec<(String, (usize, usize))>; 2]>;

/// The equal places and their partners.
type EqualPlaces<'a> = Vec<(&'a (String, usize, usize), Option<usize>)>;

/// The groups of the items of a module.
type ItemGroups<'a> = BTreeMap<&'a str, (&'a Item, &'a Item, Vec<(String, usize, usize)>)>;

/// The items in a scope: the module, the path, and the two places.
type ScopedItems = Vec<(Option<String>, String, (usize, usize), (usize, usize))>;

/// The facts of each scope.
type ScopeFacts = Vec<(String, Option<String>, String, [BTreeSet<usize>; 2])>;

/// The lines of each file: the old lines and the new lines (from 1).
type Lines = BTreeMap<String, [BTreeSet<usize>; 2]>;

/// The names of each rename: (old word, new word) to the fact.
#[derive(Default)]
struct Words(BTreeMap<(String, String), usize>);

/// The two trees of a step, the items of each file, and the maps between the two sides.
struct Trees<'a> {
    input: &'a StepInput<'a, 'a>,
    renames: &'a Renames,
    node_pairs: &'a BTreeMap<String, Vec<NodePair>>,
    indexes: [ItemIndex<'a>; 2],
    /// The map of the paths, from the new path to the old path.
    back: BTreeMap<&'a String, &'a String>,
}

/// The lines of the edits that have a fact (step 1 of [`assign`]).
struct EditScopes {
    /// The fact of each edit with a fact, and the lines of the edit.
    scopes: Vec<(usize, Vec<Scope>)>,
    /// The edit of each entry of `scopes`.
    scope_edit: Vec<usize>,
    /// The edits of each fact.
    edits_of: Vec<Vec<usize>>,
}

/// The state of [`assign`] on the final line diffs: the lines of each fact, the open lines,
/// and the values of the facts of the cover check.
struct Assign<'a> {
    trees: Trees<'a>,
    report: &'a mut StepReport,
    edits: &'a [Edit],
    edit_lines: &'a mut EditLines,
    diffs: &'a BTreeMap<String, FileDiff>,
    /// The count of the facts before the facts of the cover check.
    fact_count: usize,
    scopes: EditScopes,
    /// The items of each move fact (step 2).
    moves: Vec<(usize, &'a Item, &'a Item)>,
    /// The changed lines of each file (step 3).
    changed: BTreeMap<&'a str, [BTreeSet<usize>; 2]>,
    /// The pairs of line-ending lines of each file (step 3).
    endings: BTreeMap<&'a str, Vec<(usize, usize)>>,
    claims: Claims,
    /// The lines of each fact.
    lines_of: Vec<Lines>,
    /// [R102.2-1] The changed lines of each edit.
    own_lines: BTreeMap<usize, Lines>,
    words: Words,
    /// The facts of the modules with a new source place (step 6a).
    place_facts: Vec<PlaceFact>,
    /// The lines of a source place (step 6a).
    seen_places: BTreeSet<(String, usize, usize)>,
    /// The changed lines with no fact yet (step 7).
    open: BTreeMap<(String, usize, usize), Open>,
    /// The lines of the layout fact of each file.
    layout: Lines,
    hunks_of: BTreeMap<&'a str, Vec<Hunk>>,
    /// The count of the items in a new order of each file (step 9).
    reordered: BTreeMap<String, usize>,
    scope_facts: ScopeFacts,
    /// The module items with one identity on the two sides (file, side, first line): the order
    /// check of design 56.5 has each of them.
    checked: BTreeSet<(String, usize, usize)>,
    /// The lines of the items in a new order of each file (step 9).
    order: Lines,
    /// The lines with equal tokens in the pairs of the tree compare (step 9a2).
    equal_lines: BTreeMap<(String, String), [BTreeSet<usize>; 2]>,
}

/// Gives each fact its position, adds the facts of the cover check (layout, line endings, a
/// comment that is in no item), and writes the changed lines with no fact into the report.
pub(crate) fn assign(input: &StepInput, outcome: &mut StepOutcome) {
    let StepOutcome {
        report,
        edits,
        fact_of,
        renames,
        node_pairs,
        edit_lines,
        ..
    } = outcome;
    let (mut diffs, own) = file_diffs(input);
    if diffs.is_empty() {
        return;
    }
    let trees = Trees::new(input, renames, node_pairs);
    trees.report_diff(report, &diffs, own);
    let scopes = EditScopes::new(&trees, edits, fact_of, &diffs, report.facts.len());
    let moves = trees.moved_items(report);
    scopes.slide(&mut diffs, &moves);
    let mut state = Assign::new(trees, report, edits, edit_lines, &diffs, scopes, moves);
    state.changed_lines();
    state.edit_positions();
    state.move_pair_lines();
    state.unparsed_files();
    state.removed_file_attributes();
    state.rename_words();
    let list_start = |text: &str| matches!(text, "[" | "(" | ",");
    state.module_places(&list_start);
    state.open_lines();
    state.moved_item_lines();
    state.item_orders();
    state.item_pairs();
    state.equal_tree_tokens();
    state.pending_lines();
    state.wider_lines();
    state.fact_positions();
    state.place_and_scope_facts();
    state.layout_facts();
    state.ending_facts();
    state.comment_facts();
    state.no_fact_lines();
    state.no_fact_causes();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree(text: &str) -> (tempfile::TempDir, Workspace) {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("src")).unwrap();
        std::fs::write(
            dir.path().join("Cargo.toml"),
            "[package]\nname = \"depot\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        )
        .unwrap();
        std::fs::write(dir.path().join("src/lib.rs"), text).unwrap();
        let workspace = Workspace::load_for_tests(dir.path()).unwrap();
        (dir, workspace)
    }

    /// Design 59, B-b and B-c: a token is equal only if the tree compare pairs it with an equal
    /// token. The own tokens of a call with equal own tokens are equal; a literal in a pair
    /// with a difference is not; a token of an item with no partner is not.
    // rule+ R59.2-2 R59.2-3 R59.2-4
    // rule- R59.2-2 R59.2-3 R59.2-4
    #[test]
    fn a_token_is_equal_only_in_a_pair_of_the_tree_compare() {
        let old_text = "pub fn f(a: u32) -> u32 {\n    g(\n        a,\n        1,\n    )\n}\nfn g(a: u32, b: u32) -> u32 { a + b }\npub fn gone() -> u32 { 5 }\n";
        let new_text = "pub fn f(a: u32) -> u32 {\n    g(a, 2)\n}\nfn g(a: u32, b: u32) -> u32 { a + b }\n";
        let ((_old_dir, old), (_new_dir, new)) = (tree(old_text), tree(new_text));
        let (_, maps) = semilla_syntax::diff_maps(&old, &new, &semilla_syntax::Renames::default());
        // The tree compare keeps the pairs of the body of `f`: the call with a difference, and
        // the argument `a` with equal tokens.
        let pairs = &maps.pairs["depot::f"];
        assert!(
            pairs.iter().any(|pair| pair.kinds == ["call", "call"] && !pair.equal && pair.own_equal),
            "{pairs:?}"
        );
        assert!(pairs.iter().any(|pair| pair.equal && pair.ranges[OLD].0 == (3, 8)), "{pairs:?}");
        let indexes = [ItemIndex::new(&old), ItemIndex::new(&new)];
        let partner = |side: usize, item: &Item| -> Option<&Item> { [&new, &old][side].items.get(&item.path) };
        let shape = cover::shape(old_text, semilla_syntax::rs::Edition::Edition2021);
        let equal = |line: usize, text: &str| -> bool {
            let token = shape.tokens.iter().find(|token| token.start.0 == line && token.text == text).unwrap();
            equal_token(OLD, "src/lib.rs", token, &indexes, &maps.pairs, &partner)
        };
        // An own token of the call, and a token in a pair with equal tokens.
        assert!(equal(2, "g") && equal(2, "(") && equal(3, "a") && equal(5, ")"));
        // A token in a pair with a difference (B-c): `1` → `2`.
        assert!(!equal(4, "1"));
        // A token of an item with no partner.
        assert!(!equal(8, "5"));
        // A token of the head: equal for a pair with one name, not equal for a pair with two
        // names (a pair by a rename).
        assert!(equal(1, "f") && equal(1, "u32"));
        let renamed_item = |side: usize, item: &Item| -> Option<&Item> {
            [&new, &old][side]
                .items
                .get(if item.path == "depot::f" { "depot::g" } else { item.path.as_str() })
        };
        let head = shape.tokens.iter().find(|token| token.start.0 == 1 && token.text == "u32").unwrap();
        assert!(!equal_token(OLD, "src/lib.rs", head, &indexes, &maps.pairs, &renamed_item));
        // A rename map makes no token equal here: the compare of the pair is strict.
        let renamed = semilla_syntax::NodePair {
            ranges: [((3, 8), (3, 9)), ((2, 6), (2, 7))],
            kinds: ["path", "path"],
            equal: false,
            own_equal: false,
            graph_only: false,
        };
        let strict: BTreeMap<String, Vec<semilla_syntax::NodePair>> = [("depot::f".to_string(), vec![renamed])].into_iter().collect();
        assert!(!equal_token(
            OLD,
            "src/lib.rs",
            shape.tokens.iter().find(|token| token.start.0 == 3 && token.text == "a").unwrap(),
            &indexes,
            &strict,
            &partner
        ));
        // The own tokens of a pair count only for the lowest node of the token. A token in a
        // child with no pair is not equal, also when the pair of an ancestor has equal own tokens.
        let call = pairs.iter().find(|pair| pair.kinds == ["call", "call"]).unwrap().clone();
        let ancestor_only: BTreeMap<String, Vec<semilla_syntax::NodePair>> = [("depot::f".to_string(), vec![call])].into_iter().collect();
        assert!(!equal_token(
            OLD,
            "src/lib.rs",
            shape.tokens.iter().find(|token| token.start.0 == 3 && token.text == "a").unwrap(),
            &indexes,
            &ancestor_only,
            &partner
        ));
        // A pair of two fields with an equal type and two names (a pair by a rename): the head
        // tokens are not equal. The signatures are equal, so only the name makes the difference.
        let (field_old, field_new) = ("pub struct P {\n    pub x: u32,\n}\n", "pub struct P {\n    pub y: u32,\n}\n");
        let ((_fo_dir, fo), (_fn_dir, fnew)) = (tree(field_old), tree(field_new));
        let field_of = |ws: &Workspace| ws.items.values().find(|item| item.kind == ItemKind::Field).unwrap().path.clone();
        let (x, y) = (field_of(&fo), field_of(&fnew));
        assert_eq!(fo.items[&x].signature, fnew.items[&y].signature);
        let field_indexes = [ItemIndex::new(&fo), ItemIndex::new(&fnew)];
        let field_pair = |side: usize, item: &Item| -> Option<&Item> {
            if side == OLD {
                fnew.items.get(if item.path == x { &y } else { &item.path })
            } else {
                fo.items.get(if item.path == y { &x } else { &item.path })
            }
        };
        let field_shape = cover::shape(field_old, semilla_syntax::rs::Edition::Edition2021);
        let field_type = field_shape.tokens.iter().find(|token| token.start.0 == 2 && token.text == "u32").unwrap();
        assert!(!equal_token(OLD, "src/lib.rs", field_type, &field_indexes, &BTreeMap::new(), &field_pair));
    }

    /// The tree compare keeps a pair of each arm of a replaced `match` for the control flow
    /// graph (design 60, R60.3-10): the arms with equal parts, then the arms with an equal
    /// pattern. The positions of the facts do not read these pairs.
    // rule+ R72.1-1
    // rule- R72.1-1
    #[test]
    fn the_arms_of_a_match_pair_by_their_pattern_and_compare_their_parts() {
        let old_text = "pub enum S { A, B, C }\npub fn f(s: S) -> u32 {\n    match s {\n        S::A => g(1),\n        S::B => g(2),\n    }\n}\nfn g(a: u32) -> u32 { a }\n";
        let new_text = "pub enum S { A, B, C }\npub fn f(s: S) -> u32 {\n    match s {\n        S::C => g(9),\n        S::A => g(1),\n        S::B => g(3),\n    }\n}\nfn g(a: u32) -> u32 { a }\n";
        let ((_old_dir, old), (_new_dir, new)) = (tree(old_text), tree(new_text));
        let (edits, maps) = semilla_syntax::diff_maps(&old, &new, &semilla_syntax::Renames::default());
        let found: Vec<(usize, usize, bool)> = maps.pairs["depot::f"]
            .iter()
            .map(|pair| (pair.ranges[OLD].0.0, pair.ranges[NEW].0.0, pair.equal))
            .collect();
        // R72.1-1 (part d): the scrutinee; the arm `S::A` (equal parts); the arm `S::B` (an equal
        // pattern, a new body `g(2)` → `g(3)`). The pairs are pairs of the compare, not only of
        // the graph.
        assert!(
            found.contains(&(3, 3, true)) && found.contains(&(4, 5, true)) && found.contains(&(5, 6, true)) && found.contains(&(5, 6, false)),
            "{found:?}"
        );
        assert!(maps.pairs["depot::f"].iter().all(|pair| !pair.graph_only), "{found:?}");
        // The negative case: the new arm `S::C` has no pair; it is an added arm.
        assert!(!found.iter().any(|(_, line, _)| *line == 4), "{found:?}");
        assert!(
            edits.iter().any(|edit| edit.kind == semilla_syntax::EditKind::Inserted
                && edit.node_after == Some("arm")
                && edit.text_after.as_deref() == Some("S :: C => g (9)")),
            "{edits:#?}"
        );
        // A token of the equal arm is an equal token for the positions of the facts: the arm
        // is a pair of the compare.
        let indexes = [ItemIndex::new(&old), ItemIndex::new(&new)];
        let partner = |side: usize, item: &Item| -> Option<&Item> { [&new, &old][side].items.get(&item.path) };
        let shape = cover::shape(old_text, semilla_syntax::rs::Edition::Edition2021);
        let token = shape.tokens.iter().find(|token| token.start.0 == 4 && token.text == "1").unwrap();
        assert!(equal_token(OLD, "src/lib.rs", token, &indexes, &maps.pairs, &partner));
    }

    fn pairs(a: &str, b: &str) -> Vec<(usize, usize)> {
        let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
        matches(a.len(), b.len(), &|i, j| a[i] == b[j])
    }

    #[test]
    fn the_diff_gives_the_pairs_of_equal_elements() {
        assert_eq!(pairs("abc", "abc"), [(0, 0), (1, 1), (2, 2)]);
        assert_eq!(pairs("abc", "axc"), [(0, 0), (2, 2)]);
        assert_eq!(pairs("abcd", "ad"), [(0, 0), (3, 1)]);
        assert_eq!(pairs("ad", "abcd"), [(0, 0), (1, 3)]);
        assert_eq!(pairs("", "ab"), []);
        // Each pair is a pair of equal elements, in order, and the count is the longest.
        for (a, b, length) in [
            ("abcabba", "cbabac", 4),
            ("xaxbxcx", "abc", 3),
            ("abcdef", "badcfe", 3),
            ("aaaa", "aa", 2),
            ("abc", "def", 0),
        ] {
            let found = pairs(a, b);
            assert_eq!(found.len(), length, "{a} {b}");
            assert!(found.windows(2).all(|pair| pair[0].0 < pair[1].0 && pair[0].1 < pair[1].1), "{a} {b}");
            assert!(found.iter().all(|(i, j)| a.as_bytes()[*i] == b.as_bytes()[*j]), "{a} {b}");
        }
    }
}
