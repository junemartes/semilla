//! The changed lines that the check does not show.
//!
//! The check shows no line for some changes: a fold, an equal change at a second place, or words
//! that only have a different place. The comparison of the two texts gives these lines. The page
//! shows an old one as removed, and a new one as new or as moved.

use std::collections::{BTreeMap, HashMap};

use super::compare::{Compared, Hidden, KeptLines, ShownLines};
use super::diff::{Sequences, Step};
use super::found::Found;
use super::marks::Marks;
use super::places::Places;
use super::review::{Block, Change, CodeLine, Line, Review, Statement};
use super::row::Side;
use super::text::WordChar;
use super::trees::{FilePair, Trees};

/// The step of each place of the statements.
struct Steps<'a> {
    sites: Vec<(Side, Block<'a>, usize)>,
    lines: HashMap<(Side, &'a str), BTreeMap<u32, usize>>,
    files: HashMap<&'a str, usize>,
    first: usize,
}

impl<'a> Steps<'a> {
    fn of(review: &Review<'a>) -> Self {
        let mut steps = Steps {
            sites: Vec::new(),
            lines: HashMap::new(),
            files: HashMap::new(),
            first: review.statements.first().map_or(1, |statement| statement.step),
        };
        for statement in &review.statements {
            steps.add(statement);
        }
        steps
    }

    fn add(&mut self, statement: &Statement<'a>) {
        let step = statement.step;
        self.sites.extend(statement.sites.iter().map(|&(side, block)| (side, block, step)));
        statement.files.iter().for_each(|file| {
            self.files.entry(file).or_insert(step);
        });
        let code = statement.lines.iter().filter_map(Line::code);
        code.filter(|code| code.change != Change::Kept).for_each(|code| {
            self.lines.entry((code.side(), code.file)).or_default().entry(code.line).or_insert(step);
        });
    }

    /// The step of a line: of the statement with this place, or of the nearest changed line, or
    /// of the first statement with the file.
    fn at(&self, side: Side, file: &str, line: u32) -> usize {
        let has = |block: &Block<'_>| block.file == file && block.lines().contains(&line);
        let place = self
            .sites
            .iter()
            .find(|(other, block, _)| *other == side && has(block))
            .map(|&(.., step)| step);
        let near = || {
            let lines = self.lines.get(&(side, file))?;
            let near = lines.range(..=line).next_back().into_iter().chain(lines.range(line..).next());
            near.min_by_key(|(other, _)| other.abs_diff(line)).map(|(_, step)| *step)
        };
        place.or_else(near).or_else(|| self.files.get(file).copied()).unwrap_or(self.first)
    }
}

impl<'a> Review<'a> {
    /// Adds the lines of the moves, the changed lines that no statement shows, and the moves
    /// that no statement gives. Each round shows more lines, so the rounds have an end.
    pub(super) fn complete<'r>(&mut self, places: &Places<'a, 'r>, found: &mut Vec<Found<'a>>) -> KeptLines<'a, 'r> {
        let steps = Steps::of(self);
        let trees = places.trees;
        self.statements.extend(found.iter().map(|one| one.statement(trees)));
        let mut cards = HashMap::new();
        let mut open: Vec<FilePair<'a>> = trees.changed().into_values().collect();
        while !open.is_empty() {
            let shown = self.shown();
            let compared: Vec<(FilePair<'a>, Compared<'a>)> = open.iter().map(|&pair| (pair, Compared::of(places, pair, &shown))).collect();
            open = compared
                .iter()
                .filter(|(_, compared)| !compared.hidden.is_empty())
                .map(|(pair, _)| *pair)
                .collect();
            let strays: Vec<Found<'a>> = compared
                .iter()
                .flat_map(|(pair, compared)| steps.strays(trees, *pair, compared))
                .collect();
            self.statements.extend(strays.iter().map(|one| one.statement(trees)));
            self.statements.extend(steps.hidden(&compared, trees));
            let done = compared.iter().filter(|(_, compared)| compared.hidden.is_empty());
            self.statements.extend(done.flat_map(|(pair, compared)| steps.misplaced(*pair, compared)));
            found.extend(strays);
            cards.extend(compared.into_iter().flat_map(|(_, compared)| compared.cards));
        }
        KeptLines { trees, cards }
    }

    fn shown(&self) -> ShownLines<'a> {
        self.changed().fold(ShownLines::default(), |mut shown, code| {
            shown.add(code.side(), code.file, code.line, &code.marks);
            shown
        })
    }
}

impl<'a> Steps<'a> {
    /// The hidden lines of some files with their steps. New lines with a text that is also in
    /// the hidden old lines came from there.
    fn hidden(&self, compared: &[(FilePair<'a>, Compared<'a>)], trees: &Trees<'a>) -> Vec<Statement<'a>> {
        let old: Vec<String> = compared
            .iter()
            .map(|(pair, compared)| {
                let lines = compared
                    .hidden
                    .iter()
                    .filter(|hidden| hidden.side == Side::Old && hidden.marks == Marks::Full);
                Hidden::text(lines, pair.old, trees)
            })
            .collect();
        let runs = compared.iter().flat_map(|(pair, compared)| {
            let is_run =
                |a: &Hidden<'_>, b: &Hidden<'_>| a.side == b.side && a.marks == b.marks && trees.has_blank(a.side, pair.of(a.side), [a.line, b.line]);
            compared.hidden.chunk_by(is_run).map(move |run| (pair.of(run[0].side), run))
        });
        let statements = runs.map(|(file, run)| {
            let is_moved = || run[0].marks == Marks::Full && old.iter().any(|old| old.contains(&Hidden::text(run, file, trees)));
            let change = match run[0].side {
                Side::Old => Change::Removed,
                Side::New if is_moved() => Change::Arrived,
                Side::New => Change::Added,
            };
            let lines = run.iter().filter_map(|hidden| {
                Some(Line::Code(CodeLine {
                    marks: hidden.marks.clone(),
                    ..CodeLine::full(change, file, hidden.line, trees.line(hidden.side, file, hidden.line)?)
                }))
            });
            Statement::found(self.at(run[0].side, file, run[0].line), lines.collect())
        });
        statements.collect()
    }

    /// The hidden lines that only go from one card to a different card: an item starts or ends
    /// at a different line. Brackets alone are no move.
    fn strays(&self, trees: &Trees<'a>, pair: FilePair<'a>, compared: &Compared<'a>) -> Vec<Found<'a>> {
        let [old, new] = [Side::Old, Side::New].map(|side| {
            let lines = compared.hidden.iter().filter(|hidden| hidden.side == side && hidden.marks == Marks::Full);
            lines
                .map(|hidden| (hidden, Hidden::text([hidden], pair.of(side), trees)))
                .collect::<Vec<_>>()
        });
        let [old_texts, new_texts] = [&old, &new].map(|lines| lines.iter().map(|(_, text)| text.as_str()).collect::<Vec<_>>());
        let steps = Sequences::new(&old_texts, &new_texts).steps();
        let equal = steps.into_iter().filter_map(|step| match step {
            Step::Equal(old, new) => Some(old.zip(new)),
            Step::Change(..) => None,
        });
        let lines: Vec<[&Hidden<'a>; 2]> = equal.flatten().map(|(before, after)| [old[before].0, new[after].0]).collect();
        let is_run = |a: &[&Hidden<'a>; 2], b: &[&Hidden<'a>; 2]| {
            (0..2).all(|side| a[side].spot == b[side].spot && trees.has_blank(a[side].side, pair.of(a[side].side), [a[side].line, b[side].line]))
        };
        let runs = lines.chunk_by(is_run).filter(|run| run[0][0].spot != run[0][1].spot);
        let has_word = |run: &&[[&Hidden<'a>; 2]]| Hidden::text(run.iter().map(|lines| lines[0]), pair.old, trees).contains(WordChar::in_word);
        let found = runs.filter(has_word).map(|run| {
            let block = |side: usize| Block {
                file: pair.of(run[0][side].side),
                first: run[0][side].line,
                last: run[run.len() - 1][side].line,
            };
            Found {
                step: self.at(Side::New, pair.new, run[0][1].line),
                spots: run[0].map(|hidden| hidden.spot),
                blocks: [block(0), block(1)],
            }
        });
        found.collect()
    }

    /// A note on each card with a different place in its file.
    fn misplaced(&self, pair: FilePair<'a>, compared: &Compared<'a>) -> Vec<Statement<'a>> {
        let misplaced = compared.misplaced().into_iter().map(|(_, [old, new])| Statement {
            sites: vec![(
                Side::New,
                Block {
                    file: pair.new,
                    first: new,
                    last: new,
                },
            )],
            ..Statement::found(self.at(Side::New, pair.new, new), vec![Line::Note(Compared::place_note(old).into())])
        });
        misplaced.collect()
    }
}

impl Hidden<'_> {
    /// The text of some lines with no white space.
    fn text<'h>(lines: impl IntoIterator<Item = &'h Self>, file: &str, trees: &Trees<'_>) -> String
    where
        Self: 'h,
    {
        let texts = lines.into_iter().filter_map(|hidden| trees.line(hidden.side, file, hidden.line));
        texts.flat_map(str::split_whitespace).collect()
    }
}
