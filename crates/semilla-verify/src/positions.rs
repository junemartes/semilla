//! The position of each fact in the line diff of the step, and the cover check (design 55.2
//! and 55.4). A position comes from the syntax tree: the range of the changed node, or the
//! lines of the changed own tokens. No part of this module searches a source text.

use std::collections::{BTreeMap, BTreeSet};

use semilla_core::{Category, Position, StepFacts};
use semilla_report::linediff::{GitHunk, StepLines, matches};
use semilla_syntax::cover::{self, LineToken, Shape, TokenClass};
use semilla_syntax::tree::Pos;
use semilla_syntax::{Item, ItemKind, Renames, Workspace};

use crate::{StepInput, StepOutcome};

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
}

/// The line diff of each file with a different text in the two trees (design 55.8): the
/// hunks of the line diff command. The second result is the line diff of the step.
fn file_diffs<'w>(input: &StepInput<'_, 'w>) -> (BTreeMap<String, FileDiff>, StepLines<'w>) {
    let lines = StepLines::of(input.before, input.after);
    let mut out = BTreeMap::new();
    for changed in &lines.files {
        let (file, old, new, git) = (changed.file, changed.old, changed.new, &changed.hunks);
        let parsed = [(old, input.before), (new, input.after)]
            .iter()
            .all(|(text, workspace)| text.is_none() || workspace.parsed_files.contains(file));
        let sides = [
            Side::new(old, parsed, input.before.editions.get(file).copied()),
            Side::new(new, parsed, input.after.editions.get(file).copied()),
        ];
        let pairs = pairs_of(&sides, git);
        out.insert(
            file.clone(),
            FileDiff {
                sides,
                pairs,
                parsed,
                alias: Default::default(),
            },
        );
    }
    (out, lines)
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

/// True if the tree compare pairs a token with an equal token (design 59, B-b and B-d). The
/// owner of the token is the smallest item that has it, and the item needs a partner of its
/// kind. A token of the body is not equal: the check of a step has no node pair of a body. A
/// token of the head of the item is equal if the head of the pair is equal: the
/// name, the signature, and the list of the members for a code token, the attributes, the docs (with the
/// plain comments of the item), or the visibility for a token of that class. The compare is
/// strict: a rename map makes no token equal here. Each other token is not equal.
fn equal_token<'w>(
    side: usize,
    file: &str,
    token: &LineToken,
    indexes: &[ItemIndex<'w>; 2],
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
    match token.class {
        TokenClass::Comment | TokenClass::Doc => return item.docs == other.docs,
        TokenClass::Attribute => return item.attrs == other.attrs,
        TokenClass::Visibility => return item.vis == other.vis,
        TokenClass::Code => {}
    }
    // The check of a step has no node pair of a body: a token in a body is not equal.
    if item
        .body
        .as_ref()
        .is_some_and(|body| body.start.0 > 0 && body.start <= at && at < body.end)
    {
        return false;
    }
    // The name of an item is not in the signature of each kind (a field): a pair by a rename has
    // two names.
    let name = |path: &str| path.rsplit(['.', ':']).next().unwrap_or("").to_string();
    name(&item.path) == name(&other.path) && item.signature == other.signature && item.members == other.members
}

fn count(value: usize, noun: &str) -> String {
    format!("{value} {noun}{}", if value == 1 { "" } else { "s" })
}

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
    indexes: [ItemIndex<'a>; 2],
    /// The map of the paths, from the new path to the old path.
    back: BTreeMap<&'a String, &'a String>,
}

/// The state of [`assign`] on the final line diffs: the lines of each fact, the open lines,
/// and the values of the facts of the cover check.
struct Assign<'a> {
    trees: Trees<'a>,
    report: &'a mut StepFacts,
    diffs: &'a BTreeMap<String, FileDiff>,
    /// The count of the facts before the facts of the cover check.
    fact_count: usize,
    /// The items of each move fact (step 2).
    moves: Vec<(usize, &'a Item, &'a Item)>,
    /// The changed lines of each file (step 3).
    changed: BTreeMap<&'a str, [BTreeSet<usize>; 2]>,
    /// The pairs of line-ending lines of each file (step 3).
    endings: BTreeMap<&'a str, Vec<(usize, usize)>>,
    claims: Claims,
    /// The lines of each fact.
    lines_of: Vec<Lines>,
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
    let StepOutcome { report, renames, .. } = outcome;
    let (mut diffs, lines) = file_diffs(input);
    if diffs.is_empty() {
        return;
    }
    let trees = Trees::new(input, renames);
    lines.report(input.step, &mut report.shown);
    let moves = trees.moved_items(report);
    Trees::slide(&mut diffs, &moves);
    let mut state = Assign::new(trees, report, &diffs, moves);
    state.changed_lines();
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
    state.fact_positions();
    state.place_and_scope_facts();
    state.layout_facts();
    state.ending_facts();
    state.comment_facts();
    state.no_fact_lines();
    state.no_fact_causes();
}

#[cfg(test)]
mod tests;
