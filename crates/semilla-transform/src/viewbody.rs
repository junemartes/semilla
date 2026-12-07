//! The code under each statement of the review view, from the groups (see `viewgroups.rs`).
//!
//! - A group prints one time, under its first owner in the order of the view: its old lines
//!   with `-`, then its new lines with `+`, with the marks of the group. Each other owner gets a
//!   line `see [a]: FILE:LINES`. A group with no owner prints in the part "layout only" at the
//!   end of the view, as one line `FILE:OLD -> NEW, layout only` that counts its lines.
//! - Context: at most `CONTEXT` same lines of the new side before and after each group.
//! - A BLOCK is the groups of one statement in one item of one file, in the order of the file,
//!   with a place line whose ranges cover exactly the lines below it. A file that only one side
//!   has is one block.
//! - Moved code prints one time, under its statement: `moved OLD -> NEW`, then its lines as kept
//!   lines; above `MOVED_LIMIT` lines, the first `MOVED_FIRST` lines and a fold of the others.
//! - A run of more than `REMOVED_LIMIT` removed lines with no marks prints its first
//!   `REMOVED_FIRST` lines and a fold of the others, unless the view prints each line.
//! - The counts of a statement are its lines with a sign, by the kind of the place of their
//!   block, and its lines of moved code. The head of the view counts each line one time.

use std::collections::{BTreeMap, BTreeSet};

use crate::review::{Counts, View};
use crate::viewdata::{LineSide, PlaceKind, ReviewBlock, ReviewLine, ReviewPlace};
use crate::viewgroups::{FileLine, Group, Groups, MovedRun};
use crate::viewlines::Spot;

/// The count of same lines before and after a group.
const CONTEXT: usize = 2;

/// The count of moved lines above which moved code folds, and the lines that print then.
const MOVED_LIMIT: usize = 12;
const MOVED_FIRST: usize = 3;

/// The count of removed lines above which a run folds, and the lines that print then.
const REMOVED_LIMIT: usize = 40;
const REMOVED_FIRST: usize = 10;

/// The place of a group in the new file: the file, the new line (or the line after the last
/// same line before an old group), and false for a group with no new line (it prints before a
/// group with new lines at the same line).
type Place = (String, usize, bool);

/// The groups of one item of one file: the file and the label, and each group with its place.
type ItemRun = ((String, String), Vec<(Place, usize)>);

/// The pieces of the view of one statement.
#[derive(Default)]
struct Pieces {
    groups: Vec<usize>,
    moved: Vec<usize>,
    sees: BTreeMap<usize, Vec<String>>,
}

impl View<'_> {
    /// Writes the code of each statement from the groups, the layout part, and the counts.
    pub(crate) fn regroup(&mut self) {
        let groups = Groups::of(self.review.pairs, &self.review.context());
        let order = self.line_stmts.order.clone();
        let rank = |stmt: &usize| order.get(stmt).copied().unwrap_or(usize::MAX);
        let mut pieces: BTreeMap<usize, Pieces> = BTreeMap::new();
        let mut layout = Vec::new();
        groups.list.iter().enumerate().for_each(|(k, group)| {
            let mut owners = group.owners.clone();
            owners.sort_by_key(rank);
            match owners.split_first() {
                Some((first, others)) => {
                    pieces.entry(*first).or_default().groups.push(k);
                    let place = Self::group_place(group);
                    for other in others {
                        pieces.entry(*other).or_default().sees.entry(*first).or_default().push(place.clone());
                    }
                }
                None => layout.push(k),
            }
        });
        groups
            .moved
            .iter()
            .enumerate()
            .for_each(|(k, run)| pieces.entry(run.stmt).or_default().moved.push(k));
        let statements: Vec<(usize, usize)> = self
            .out
            .data
            .steps
            .iter()
            .enumerate()
            .flat_map(|(s, step)| step.statements.iter().enumerate().map(move |(k, _)| (s, k)))
            .collect();
        for (s, k) in statements {
            self.statement_code((s, k), &groups, &pieces);
        }
        let lines = groups.list.iter().flat_map(|group| group.old.iter().chain(&group.new));
        self.files
            .extend(lines.chain(groups.moved.iter().flat_map(|run| &run.new)).map(|(file, _)| file.clone()));
        self.out.data.layout = View::layout_part(&groups, &layout);
        self.recount_all(&groups, &layout);
        self.signed_lines();
        self.no_repeats();
    }

    /// The place of a group for a `see` line: `FILE:LINES`, or `old FILE:LINES`.
    fn group_place(group: &Group) -> String {
        let (lines, word) = if group.new.is_empty() { (&group.old, "old ") } else { (&group.new, "") };
        let numbers: BTreeSet<usize> = lines.iter().map(|(_, line)| *line).collect();
        format!("{word}{}:{}", lines[0].0, View::ranges(&numbers))
    }

    /// Writes the code of one statement: its blocks of groups, its moved runs, its `see`
    /// lines, and the blocks of files that are not Rust and the flags that it has already.
    fn statement_code(&mut self, (s, k): (usize, usize), groups: &Groups, pieces: &BTreeMap<usize, Pieces>) {
        let stmt = &self.out.data.steps[s].statements[k];
        let (number, indent) = (stmt.number, stmt.indent());
        let kept: Vec<ReviewBlock> = stmt
            .blocks
            .iter()
            .filter(|block| block.place.as_ref().is_some_and(|place| place.kind == PlaceKind::File))
            .cloned()
            .collect();
        let flags: Vec<ReviewLine> = stmt
            .blocks
            .iter()
            .flat_map(|block| &block.lines)
            .filter(|line| matches!(line, ReviewLine::Flag(_)))
            .cloned()
            .collect();
        let empty = Pieces::default();
        let own = pieces.get(&number).unwrap_or(&empty);
        let mut blocks = self.group_blocks(groups, &own.groups, indent);
        blocks.extend(own.moved.iter().map(|run| self.moved_block(&groups.moved[*run], indent)));
        blocks.extend(kept);
        let sees = own.sees.iter().map(|(target, places)| ReviewLine::See {
            target: *target,
            places: places.clone(),
        });
        let tail: Vec<ReviewLine> = sees.chain(flags).collect();
        if !tail.is_empty() {
            blocks.push(ReviewBlock {
                indent,
                place: None,
                lines: tail,
            });
        }
        self.sees.remove(&number);
        own.sees.keys().for_each(|target| {
            self.sees.entry(number).or_default().insert(*target);
        });
        self.out.data.steps[s].statements[k].blocks = blocks;
    }

    /// The spot of a group in the order of the file.
    fn spot(groups: &Groups, group: &Group) -> Place {
        if let Some((file, line)) = group.new.first() {
            return (file.clone(), *line, true);
        }
        let (file, line) = &group.old[0];
        let before = groups.same.range(..(file.clone(), *line)).next_back().filter(|(old, _)| old.0 == *file);
        let after = groups.same.range((file.clone(), *line)..).next().filter(|(old, _)| old.0 == *file);
        match (before, after) {
            (Some((_, new)), _) => (new.0.clone(), new.1 + 1, false),
            (None, Some((_, new))) => (new.0.clone(), new.1, false),
            _ => (file.clone(), *line, false),
        }
    }

    /// The label of the item of a line: the path of the named items that hold its first
    /// token, empty for a file that only one side has.
    fn item(&self, (old, (file, line)): (bool, &FileLine)) -> String {
        let pairs = self.review.pairs;
        let (map, other) = if old {
            (&pairs.map.old, &pairs.map.new)
        } else {
            (&pairs.map.new, &pairs.map.old)
        };
        let Some(src) = map.get(file).filter(|_| other.contains_key(file)) else {
            return String::new();
        };
        let tok = src.tokens.line_toks(*line).start;
        let els = self.flags.els(old, file);
        let at = (tok..src.tokens.toks.len()).find_map(|t| els.at_tok(t));
        at.map_or_else(String::new, |i| self.flags.item_path((file, i), old))
    }

    /// The blocks of the groups of one statement.
    fn group_blocks(&self, groups: &Groups, own: &[usize], indent: usize) -> Vec<ReviewBlock> {
        let mut list: Vec<(Place, usize)> = own.iter().map(|k| (View::spot(groups, &groups.list[*k]), *k)).collect();
        list.sort();
        let keyed = list.into_iter().map(|(spot, k)| {
            let group = &groups.list[k];
            let first = group.new.first().map_or_else(|| (true, &group.old[0]), |line| (false, line));
            ((spot.0.clone(), self.item(first)), spot, k)
        });
        let runs = keyed.fold(Vec::new(), |mut runs: Vec<ItemRun>, (key, spot, k)| {
            match runs.last_mut() {
                Some((before, members)) if *before == key => members.push((spot, k)),
                _ => runs.push((key, vec![(spot, k)])),
            }
            runs
        });
        runs.into_iter().map(|(key, list)| self.block(groups, (&key, &list), indent)).collect()
    }

    /// One block: the groups of one item in the order of the file, with their context.
    fn block(&self, groups: &Groups, ((file, label), list): (&(String, String), &[(Place, usize)]), indent: usize) -> ReviewBlock {
        let mut lines: Vec<ReviewLine> = Vec::new();
        let mut printed_to: Option<usize> = None;
        let starts: Vec<usize> = list.iter().map(|(spot, _)| spot.1).skip(1).chain([usize::MAX]).collect();
        list.iter().zip(starts).for_each(|((spot, k), next)| {
            let group = &groups.list[*k];
            let (start, end) = (spot.1, spot.1 + group.new.len());
            let before: Vec<usize> = (start.saturating_sub(CONTEXT)..start)
                .filter(|line| *line > 0 && printed_to.is_none_or(|l| *line > l) && groups.same_new.contains(&(file.clone(), *line)))
                .collect();
            let gap = printed_to.is_some_and(|l| before.first().map_or(start, |b| *b) > l + 1);
            lines.extend(gap.then_some(ReviewLine::Gap));
            lines.extend(before.iter().map(|line| self.code_line((LineSide::Both, file, *line), &[], Vec::new())));
            lines.extend(
                group
                    .old
                    .iter()
                    .map(|(f, l)| self.code_line((LineSide::Old, f, *l), &group.owners, Self::line_marks(group, true, (f, *l)))),
            );
            lines.extend(
                group
                    .new
                    .iter()
                    .map(|(f, l)| self.code_line((LineSide::New, f, *l), &group.owners, Self::line_marks(group, false, (f, *l)))),
            );
            let after: Vec<usize> = (end..(end + CONTEXT).min(next))
                .take_while(|line| groups.same_new.contains(&(file.clone(), *line)))
                .filter(|line| printed_to.is_none_or(|l| *line > l))
                .collect();
            lines.extend(after.iter().map(|line| self.code_line((LineSide::Both, file, *line), &[], Vec::new())));
            printed_to = Some(after.last().copied().unwrap_or(end.saturating_sub(1)).max(start));
        });
        let lines = self.fold_removed(lines);
        ReviewBlock {
            indent,
            place: Some(Self::place_of(file, label, &lines)),
            lines,
        }
    }

    /// The marks of one line of a group.
    fn line_marks(group: &Group, old: bool, (file, line): (&String, usize)) -> Vec<(usize, usize)> {
        group.marks.get(&(old, (file.clone(), line))).cloned().unwrap_or_default()
    }

    /// One line of code with its text from the tree of its side.
    fn code_line(&self, (side, file, line): (LineSide, &String, usize), owners: &[usize], changed: Vec<(usize, usize)>) -> ReviewLine {
        let text = self
            .lines
            .get(&(side == LineSide::Old, file.clone()))
            .and_then(|lines| lines.get(line - 1))
            .cloned()
            .unwrap_or_default();
        ReviewLine::Code {
            side,
            file: file.clone(),
            line,
            text,
            marks: owners.to_vec(),
            changed,
        }
    }

    /// The place line of a block: the ranges of its old lines and of its other lines.
    fn place_of(file: &str, label: &str, lines: &[ReviewLine]) -> ReviewPlace {
        let numbers = |old: bool| -> BTreeSet<usize> {
            let codes = lines.iter().flat_map(|line| match line {
                ReviewLine::Code { side, line, .. } if (*side == LineSide::Old) == old => vec![*line],
                ReviewLine::Fold { counted, .. } => counted
                    .iter()
                    .filter(|(sign, ..)| (*sign == '-') == old)
                    .map(|(.., line)| *line)
                    .collect(),
                _ => Vec::new(),
            });
            codes.collect()
        };
        let (old, new) = (numbers(true), numbers(false));
        let kept = lines.iter().any(|line| matches!(line, ReviewLine::Code { side: LineSide::Both, .. }));
        let at = |numbers: &BTreeSet<usize>| {
            let first = numbers.first().copied().unwrap_or_default();
            let last = numbers.last().copied().unwrap_or_default();
            let range = if first == last { first.to_string() } else { format!("{first}-{last}") };
            format!("{file}:{range} {label}").trim_end().to_string()
        };
        let place = |kind, old: Option<String>, new: Option<String>| ReviewPlace { kind, old, new };
        match (old.is_empty(), new.is_empty()) {
            (false, true) => place(PlaceKind::Removed, Some(at(&old)), None),
            (true, false) if !kept => place(PlaceKind::Added, None, Some(at(&new))),
            (true, _) => place(PlaceKind::Changed, None, Some(at(&new))),
            (false, false) => place(PlaceKind::Changed, Some(at(&old)), Some(at(&new))),
        }
    }

    /// Folds each run of more than `REMOVED_LIMIT` removed lines with no marks.
    fn fold_removed(&self, lines: Vec<ReviewLine>) -> Vec<ReviewLine> {
        if !self.fold.folds(true) {
            return lines;
        }
        let plain = |line: &ReviewLine| matches!(line, ReviewLine::Code { side: LineSide::Old, changed, .. } if changed.is_empty());
        lines
            .chunk_by(|a, b| plain(a) == plain(b))
            .flat_map(|run| match run {
                [first, ..] if plain(first) && run.len() > REMOVED_LIMIT => {
                    let counted = run[REMOVED_FIRST..]
                        .iter()
                        .filter_map(View::counted_line)
                        .map(|(file, line)| ('-', file, line))
                        .collect();
                    let text = format!("… {} more removed lines{}", run.len() - REMOVED_FIRST, self.fold.tail(true));
                    run[..REMOVED_FIRST].iter().cloned().chain([ReviewLine::Fold { text, counted }]).collect()
                }
                _ => run.to_vec(),
            })
            .collect()
    }

    /// The file and the number of a line of code.
    fn counted_line(line: &ReviewLine) -> Option<(String, usize)> {
        match line {
            ReviewLine::Code { file, line, .. } => Some((file.clone(), *line)),
            _ => None,
        }
    }

    /// The block of one run of moved code.
    fn moved_block(&self, run: &MovedRun, indent: usize) -> ReviewBlock {
        let range = |lines: &[FileLine]| {
            let numbers: BTreeSet<usize> = lines.iter().map(|(_, line)| *line).collect();
            let label = self.item((false, &lines[0]));
            format!("{}:{} {label}", lines[0].0, View::ranges(&numbers)).trim_end().to_string()
        };
        let (old, new) = (range(&run.old), range(&run.new));
        let kind = if run.is_move { PlaceKind::Moved } else { PlaceKind::Copied };
        let code = run
            .new
            .iter()
            .map(|(file, line)| self.code_line((LineSide::Both, file, *line), &[], Vec::new()));
        let shown = if run.new.len() > MOVED_LIMIT { MOVED_FIRST } else { run.new.len() };
        let mut lines: Vec<ReviewLine> = code.take(shown).collect();
        if shown < run.new.len() {
            let counted = run.new[shown..].iter().map(|(file, line)| (' ', file.clone(), *line)).collect();
            let text = format!("… {} more moved lines", run.new.len() - shown);
            lines.push(ReviewLine::Fold { text, counted });
        }
        ReviewBlock {
            indent,
            place: Some(ReviewPlace {
                kind,
                old: Some(old),
                new: Some(new),
            }),
            lines,
        }
    }

    /// The part "layout only": one block for each file, one line for each group with no owner.
    fn layout_part(groups: &Groups, layout: &[usize]) -> Vec<ReviewBlock> {
        let lines = layout.iter().map(|k| {
            let group = &groups.list[*k];
            let numbers = |lines: &[FileLine]| lines.iter().map(|(_, line)| *line).collect::<BTreeSet<usize>>();
            let file = group.new.first().or(group.old.first()).map_or_else(String::new, |(file, _)| file.clone());
            let text = format!(
                "{file}:{} -> {}, layout only",
                View::ranges(&numbers(&group.old)),
                View::ranges(&numbers(&group.new))
            );
            let counted = group
                .old
                .iter()
                .map(|(f, l)| ('-', f.clone(), *l))
                .chain(group.new.iter().map(|(f, l)| ('+', f.clone(), *l)));
            ReviewLine::Fold {
                text,
                counted: counted.collect(),
            }
        });
        let lines: Vec<ReviewLine> = lines.collect();
        if lines.is_empty() {
            return Vec::new();
        }
        vec![ReviewBlock {
            indent: 2,
            place: None,
            lines,
        }]
    }

    /// Keeps each line that prints with a sign, with its statement (the property of the view
    /// lines in `viewcover.rs` reads them).
    fn signed_lines(&mut self) {
        let statements = self.out.data.steps.iter().flat_map(|step| &step.statements);
        let lines = statements.flat_map(|stmt| stmt.blocks.iter().flat_map(|block| &block.lines).map(move |line| (stmt.number, line)));
        let signed: Vec<(usize, char, Spot)> = lines
            .flat_map(|(number, line)| match line {
                ReviewLine::Code {
                    side: side @ (LineSide::Old | LineSide::New),
                    file,
                    line,
                    ..
                } => vec![(number, side.sign(), file.clone(), *line)],
                ReviewLine::Fold { counted, .. } => counted
                    .iter()
                    .filter(|(sign, ..)| *sign != ' ')
                    .map(|(sign, file, line)| (number, *sign, file.clone(), *line))
                    .collect(),
                _ => Vec::new(),
            })
            .map(|(number, sign, file, line)| (number, sign, Spot { file, line }))
            .collect();
        self.signed = signed.iter().map(|(_, sign, spot)| (*sign, spot.clone())).collect();
        self.placed = signed;
    }

    /// The count of the old and of the new lines of code with a sign under statement `number`.
    pub(crate) fn signed_of(&self, number: usize) -> (usize, usize) {
        let statements = self.out.data.steps.iter().flat_map(|step| &step.statements);
        let counts = statements
            .filter(|stmt| stmt.number == number)
            .map(crate::viewdata::ReviewStatement::signed);
        counts.fold((0, 0), |(old, new), (more_old, more_new)| (old + more_old, new + more_new))
    }

    /// The counts of each statement and of the head, from the lines that print.
    fn recount_all(&mut self, groups: &Groups, layout: &[usize]) {
        let statements = self.out.data.steps.iter().flat_map(|step| &step.statements);
        let per: Vec<(usize, Counts)> = statements.map(|stmt| (stmt.number, Self::counts_of(&stmt.blocks))).collect();
        self.per = per.iter().fold(BTreeMap::new(), |mut map: BTreeMap<usize, Counts>, (number, counts)| {
            let sum = map.entry(*number).or_default().plus(counts);
            map.insert(*number, sum);
            map
        });
        let all = self.per.values().fold(Counts::default(), |sum, counts| sum.plus(counts));
        let (old, new) = layout
            .iter()
            .fold((0, 0), |(old, new), k| (old + groups.list[*k].old.len(), new + groups.list[*k].new.len()));
        self.counts = all.plus(&Counts {
            changed: (old, new),
            ..Counts::default()
        });
    }

    /// The counts of the lines of some blocks: by the kind of the place of each block.
    fn counts_of(blocks: &[ReviewBlock]) -> Counts {
        blocks.iter().fold(Counts::default(), |counts, block| {
            let kind = block.place.as_ref().map(|place| place.kind);
            let signs = block.lines.iter().flat_map(|line| match line {
                ReviewLine::Code { side: LineSide::Old, .. } => vec!['-'],
                ReviewLine::Code { side: LineSide::New, .. } => vec!['+'],
                ReviewLine::Code { side: LineSide::Both, .. } if matches!(kind, Some(PlaceKind::Moved | PlaceKind::Copied)) => vec![' '],
                ReviewLine::Fold { counted, .. } => counted.iter().map(|(sign, ..)| *sign).collect(),
                _ => Vec::new(),
            });
            let (old, new, carried) = signs.fold((0, 0, 0), |(o, n, c), sign| match sign {
                '-' => (o + 1, n, c),
                '+' => (o, n + 1, c),
                _ => (o, n, c + 1),
            });
            let more = match kind {
                Some(PlaceKind::Added) => Counts { new, ..Counts::default() },
                Some(PlaceKind::Removed) => Counts {
                    removed: old,
                    ..Counts::default()
                },
                Some(PlaceKind::Moved) => Counts {
                    moved: carried,
                    ..Counts::default()
                },
                Some(PlaceKind::Copied) => Counts {
                    copied: carried,
                    ..Counts::default()
                },
                _ => Counts {
                    changed: (old, new),
                    ..Counts::default()
                },
            };
            counts.plus(&more)
        })
    }
}
