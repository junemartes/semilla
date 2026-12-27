//! The rows of each member with a changed line.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use super::block::{Block, Language};
use super::compare::KeptLines;
use super::layout::Laid;
use super::lines::Lines;
use super::names::Names;
use super::packages::Packages;
use super::places::{Home, Places, Spot};
use super::project::Project;
use super::review::{Change, CodeLine, Line, Review, Statement};
use super::row::{Class, Code, Paint, Row, Side};
use super::text::SourceText;
use super::trees::{MemberText, Trees};

/// A member with a changed line or with the lines around a change.
pub(super) struct Card {
    pub(super) rows: Vec<Row>,
    /// The counts of the added lines and of the deleted lines.
    changed: [usize; 2],
    /// The lines that came from a different place in no move of the card.
    pub(super) arrived: BTreeSet<u32>,
    /// The counts of the lines of the moves to the member and from it.
    pub(super) moved: [usize; 2],
    /// The steps of the intent file that change the member.
    pub(super) steps: BTreeSet<usize>,
}

/// The cards by the number of their member.
pub(super) type Cards = BTreeMap<usize, Card>;

/// A line under a statement, with its member and the step of the statement.
pub(super) struct Record<'a> {
    member: usize,
    spot: Spot<'a>,
    /// The place of the statement in the list of the review.
    statement: usize,
    step: usize,
    line: Line<'a>,
}

/// What the builder of a card reads.
#[derive(Clone, Copy)]
pub(super) struct Sources<'a, 'r> {
    pub(super) project: &'r Project<'a>,
    pub(super) trees: &'r Trees<'a>,
    pub(super) names: &'r Names<'a>,
    pub(super) kept: &'r KeptLines<'a, 'r>,
}

/// What the rows of one card read.
struct Writer<'a, 'r> {
    sources: Sources<'a, 'r>,
    spot: Spot<'a>,
    language: Language,
}

impl<'a> Writer<'a, '_> {
    /// The rows with the full text of the member. A deleted line and a note go next to their
    /// line of the new tree.
    fn full(&self, lines: Lines<'a>, mut text: MemberText<'a>) -> Vec<Row> {
        text.0.extend(Self::outside(&lines, &text));
        text.0.sort_unstable();
        let texts = text.texts();
        let base = texts
            .iter()
            .filter(|text| !text.trim().is_empty())
            .map(|text| text.indent())
            .min()
            .unwrap_or(0);
        let laid = Block::lay(&texts, self.language);
        let source = text.0.iter().zip(laid);
        let kept = source.map(|(&(line, source), laid)| self.kept(line, source, laid, lines.new_line(line)));
        let kept: Vec<Vec<Row>> = kept.collect();
        let numbers: Vec<u32> = text.0.iter().map(|&(line, _)| line).collect();
        // The rows after the last line are at the last line.
        let places = numbers.iter().chain(numbers.last()).copied().chain([0]);
        let groups = lines.into_groups(self.spot, &numbers, self.sources.kept).into_iter();
        let rows = groups
            .zip(places)
            .zip(kept.into_iter().chain([Vec::new()]))
            .flat_map(|((group, place), kept)| {
                let deleted = group.deleted.iter().flat_map(|code| self.deleted_alone(code, place, base));
                let [above, below] = [group.above, group.below].map(|notes| notes.into_iter().map(|note| Row::note(note, place)).collect::<Vec<_>>());
                deleted.chain(above).chain(kept).chain(below).collect::<Vec<_>>()
            });
        rows.collect()
    }

    /// The new lines that the text of the member does not have.
    fn outside(lines: &Lines<'a>, text: &MemberText<'a>) -> Vec<(u32, &'a str)> {
        let known: HashSet<u32> = text.0.iter().map(|&(line, _)| line).collect();
        let changed = lines.new_lines().filter(|code| code.change != Change::Kept);
        changed
            .filter(|code| !known.contains(&code.line))
            .map(|code| (code.line, code.text))
            .collect()
    }

    /// The rows of one line of the new tree. `shown` is the line under a statement.
    fn kept(&self, line: u32, text: &'a str, laid: Vec<Laid>, shown: Option<&CodeLine<'a>>) -> Vec<Row> {
        let class = match shown.map(|shown| shown.change) {
            Some(Change::Added) => Class::Added,
            Some(Change::Arrived) => Class::Moved,
            _ => Class::Plain,
        };
        let text = text.trim();
        let changed = shown
            .filter(|shown| shown.text.trim() == text)
            .map_or(&[][..], |shown| shown.marks.parts());
        let links = self.sources.names.links_of_text(self.sources.trees, self.spot.file, line, text);
        let paint = Paint {
            text,
            changed,
            links: &links,
        };
        let row = |code| Row {
            class,
            code,
            line,
            old_line: None,
        };
        paint.rows(laid).into_iter().map(row).collect()
    }

    /// The rows of a deleted line next to a line of the new tree.
    fn deleted_alone(&self, code: &CodeLine<'a>, place: u32, base: usize) -> Vec<Row> {
        let laid = Block::lay(&[code.text.trim()], self.language).into_iter().flatten().collect();
        let level = match self.language {
            Language::Rust => code.text.indent().saturating_sub(base) / Block::LEVEL,
            Language::Other => 0,
        };
        Self::deleted(code, laid, place, level)
    }

    fn deleted(code: &CodeLine<'a>, laid: Vec<Laid>, place: u32, level: usize) -> Vec<Row> {
        let paint = Paint {
            text: code.text.trim(),
            changed: code.marks.parts(),
            links: &[],
        };
        let row = |mut text: Code| {
            text.indent += level;
            Row {
                class: Class::Deleted,
                code: text,
                line: place,
                old_line: Some(code.line),
            }
        };
        paint.rows(laid).into_iter().map(row).collect()
    }

    /// The rows of a member with no text: only the lines under the statements.
    fn changed_lines(&self, lines: Lines<'a>) -> Vec<Row> {
        let new: Vec<CodeLine<'a>> = lines.new_lines().cloned().collect();
        let numbers: Vec<u32> = new.iter().map(|code| code.line).collect();
        let groups = lines.into_groups(self.spot, &numbers, self.sources.kept).into_iter();
        let source = groups.zip(new.into_iter().map(Some).chain([None])).flat_map(|(group, code)| {
            let [above, below] = [group.above, group.below].map(|notes| notes.into_iter().map(|note| Line::Note(note.into())));
            let deleted = group.deleted.into_iter().map(Line::Code);
            deleted.chain(above).chain(code.map(Line::Code)).chain(below).collect::<Vec<_>>()
        });
        let source: Vec<Line<'a>> = source.collect();
        let blocks = source.chunk_by(|a, b| a.code().is_some() && b.code().is_some());
        blocks.flat_map(|block| self.block(block)).collect()
    }

    fn block(&self, block: &[Line<'a>]) -> Vec<Row> {
        if let [Line::Note(text)] = block {
            return vec![Row::note(text.to_string(), 0)];
        }
        let code: Vec<&CodeLine<'a>> = block.iter().filter_map(Line::code).collect();
        let texts: Vec<&str> = code.iter().map(|code| code.text).collect();
        let laid = Block::lay(&texts, self.language);
        let rows = code.iter().zip(laid).flat_map(|(code, laid)| match code.side() {
            Side::Old => Self::deleted(code, laid, 0, 0),
            Side::New => self.kept(code.line, code.text, laid, Some(code)),
        });
        rows.collect()
    }
}

impl<'a> Record<'a> {
    /// The lines of the statements with their members. A member that the project does not have
    /// goes to it.
    pub(super) fn all(review: &Review<'a>, places: &Places<'a, '_>, project: &mut Project<'a>, packages: &Packages<'a>) -> Vec<Self> {
        let records = review.statements.iter().enumerate().flat_map(|(number, statement)| {
            let lines = Self::spots(statement, places).into_iter().zip(&statement.lines);
            lines.filter_map(move |(spot, line)| Some((spot?, number, statement.step, line)))
        });
        let records = records.map(|(spot, statement, step, line)| Record {
            member: project.member_at(spot, packages),
            spot,
            statement,
            step,
            line: line.clone(),
        });
        records.collect()
    }

    /// The place of each line. A note goes with the line of code before it, and a note at the
    /// start goes with the first line of code. A statement with no code has its own place.
    fn spots(statement: &Statement<'a>, places: &Places<'a, '_>) -> Vec<Option<Spot<'a>>> {
        let spots = || statement.lines.iter().map(|line| line.code().map(|code| places.of_code(code)));
        let place = || statement.place().map(|(side, file, line)| places.of_line(side, file, line));
        let first = spots().flatten().next().or_else(place);
        let spots = spots().scan(first, |last, spot| {
            *last = spot.or(*last);
            Some(*last)
        });
        spots.collect()
    }
}

impl<'a> Sources<'a, '_> {
    /// A card for each member with a line under a statement.
    pub(super) fn cards(self, records: &[Record<'a>]) -> Cards {
        let mut members: BTreeMap<usize, Vec<&Record<'a>>> = BTreeMap::new();
        for record in records {
            members.entry(record.member).or_default().push(record);
        }
        let cards = members
            .into_iter()
            .map(|(member, records)| (member, self.card(member, records[0].spot, &records)));
        cards.collect()
    }

    /// The rows of a member with no change. A member with no text has none.
    pub(super) fn plain_rows(self, member: usize) -> Vec<Row> {
        let file = self.project.path(member);
        let writer = Writer {
            sources: self,
            spot: Spot {
                home: Home::Member(member),
                file,
            },
            language: Language::of(file),
        };
        let text = self.trees.member(self.project, member);
        text.map_or_default(|text| writer.full(Lines::default(), text))
    }

    fn card(self, member: usize, spot: Spot<'a>, records: &[&Record<'a>]) -> Card {
        let writer = Writer {
            sources: self,
            spot,
            language: Language::of(spot.file),
        };
        let statements = records.chunk_by(|a, b| a.statement == b.statement);
        let lines = statements.fold(Lines::default(), |lines, records| {
            records.iter().map(|record| &record.line).fold(lines, Lines::add).end_statement()
        });
        let is_change = |record: &&&Record<'a>| record.line.code().is_some_and(|code| code.change != Change::Kept);
        let changes: BTreeSet<usize> = records.iter().filter(is_change).map(|record| record.step).collect();
        let all = || records.iter().map(|record| record.step).collect();
        Card {
            changed: [Change::Added, Change::Removed].map(|change| lines.with(change).len()),
            arrived: lines.with(Change::Arrived),
            moved: [0, 0],
            steps: if changes.is_empty() { all() } else { changes },
            rows: match self.trees.member(self.project, member) {
                Some(text) => writer.full(lines, text),
                None => writer.changed_lines(lines),
            },
        }
    }
}

impl Card {
    /// The weight of the change on the map: the count of the changed lines and of the moved
    /// lines. A card with only a note counts as one line.
    pub(super) fn size(&self) -> usize {
        let lines: usize = self.counts().iter().sum();
        lines.max(usize::from(self.rows.iter().any(|row| row.class == Class::Note)))
    }

    /// The added lines, the deleted lines, and the moved lines to the member and from it.
    pub(super) fn counts(&self) -> [usize; 4] {
        let [added, deleted] = self.changed;
        [added, deleted, self.moved[0] + self.arrived.len(), self.moved[1]]
    }
}
