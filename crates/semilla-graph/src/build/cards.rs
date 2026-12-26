//! The rows of each member with a changed line.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use semilla_core::treereview::RowSide;
use semilla_core::view::Status;

use super::block::{Block, Language};
use super::layout::Laid;
use super::names::Names;
use super::places::Places;
use super::project::Project;
use super::review::{CodeLine, Line, Review, Statement};
use super::row::{Class, Code, Paint, Range, Row, Side};
use super::text::SourceText;
use super::trees::{MemberText, Trees};

/// A member with a changed line or with the lines around a change.
pub(super) struct Card {
    pub(super) rows: Vec<Row>,
    /// The changed lines of the card: the added lines and the deleted lines.
    changed: [BTreeSet<u32>; 2],
    /// The counts of the lines that came from an other member, and that went to one.
    pub(super) moved: [usize; 2],
    /// The steps of the intent file that change the member.
    pub(super) steps: BTreeSet<usize>,
}

/// The cards by the number of their member.
pub(super) type Cards = BTreeMap<usize, Card>;

/// A line under a statement, with the step of the statement.
type Record<'a> = (usize, Line<'a>);

/// What the builder of a card reads.
#[derive(Clone, Copy)]
pub(super) struct Sources<'a, 'r> {
    pub(super) project: &'r Project<'a>,
    pub(super) trees: &'r Trees<'a>,
    pub(super) names: &'r Names<'a>,
}

/// The lines of one card, in the order of the statements.
#[derive(Default)]
struct Lines<'a> {
    /// Each line one time: the notes, the deleted lines, and the lines of the new tree.
    all: Vec<Line<'a>>,
    /// The place in `all` of each line of the new tree.
    new: BTreeMap<u32, usize>,
    old: BTreeSet<u32>,
    notes: HashSet<String>,
    /// The deleted lines and the notes before a line of the new tree.
    before: BTreeMap<u32, Vec<Line<'a>>>,
    /// The notes after a line of the new tree.
    after: BTreeMap<u32, Vec<Line<'a>>>,
    /// The deleted lines and the notes after the last line of the new tree.
    pending: Vec<Line<'a>>,
    last: Option<u32>,
}

/// The notes of the check name a statement by its number. The page has no such numbers.
trait NoteText {
    fn note(&self) -> String;
}

impl NoteText for str {
    fn note(&self) -> String {
        let mut parts = self.trim().split(" under [");
        let first = parts.next().unwrap_or_default().to_string();
        parts.fold(first, |text, part| {
            let number = part
                .split_once(']')
                .filter(|(number, _)| !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit()));
            match number {
                Some((_, after)) => text + after,
                None => text + " under [" + part,
            }
        })
    }
}

impl CodeLine<'_> {
    /// The changed characters. They count from the first character that is not white space.
    fn ranges(&self) -> Vec<Range> {
        let cut = self.text.indent();
        self.changed
            .iter()
            .map(|&(first, last)| [first, last].map(|at| at.saturating_sub(cut)))
            .collect()
    }
}

impl<'a> Lines<'a> {
    fn add(mut self, line: Line<'a>) -> Self {
        match line {
            Line::Code(code) if code.tree() == Side::Old => self.add_old(code),
            Line::Code(code) => self.add_new(code),
            Line::Note(text) => self.add_note(text),
        }
        self
    }

    fn add_old(&mut self, code: CodeLine<'a>) {
        if self.old.insert(code.line) {
            self.pending.push(Line::Code(code));
            self.all.push(Line::Code(code));
        }
    }

    /// A line can come one time as an added line and one time as a kept line around a different
    /// change. The added line stays.
    fn add_new(&mut self, code: CodeLine<'a>) {
        self.before.entry(code.line).or_default().append(&mut self.pending);
        self.last = Some(code.line);
        match self.new.get(&code.line) {
            None => {
                self.new.insert(code.line, self.all.len());
                self.all.push(Line::Code(code));
            }
            Some(&at) if code.side == RowSide::New => self.all[at] = Line::Code(code),
            Some(_) => {}
        }
    }

    fn add_note(&mut self, text: &'a str) {
        if !self.notes.insert(text.note()) {
            return;
        }
        let note = Line::Note(text);
        self.all.push(note);
        match self.last {
            Some(last) if self.pending.is_empty() => self.after.entry(last).or_default().push(note),
            _ => self.pending.push(note),
        }
    }

    fn new_line(&self, line: u32) -> Option<CodeLine<'a>> {
        match self.all[*self.new.get(&line)?] {
            Line::Code(code) => Some(code),
            Line::Note(_) => None,
        }
    }

    /// The added lines and the deleted lines.
    fn changed(&self) -> [BTreeSet<u32>; 2] {
        let added = self
            .new
            .keys()
            .copied()
            .filter(|&line| self.new_line(line).is_some_and(|code| code.side == RowSide::New));
        [added.collect(), self.old.clone()]
    }

    /// The lines of the new tree that the text of the member does not have.
    fn outside(&self, text: &MemberText<'a>) -> Vec<(u32, &'a str)> {
        let known: HashSet<u32> = text.0.iter().map(|&(line, _)| line).collect();
        let lines = self
            .new
            .keys()
            .filter(|line| !known.contains(line))
            .filter_map(|&line| self.new_line(line));
        lines
            .filter(|code| code.side == RowSide::New)
            .map(|code| (code.line, code.text))
            .collect()
    }
}

/// What the rows of one card read.
struct Writer<'a, 'r> {
    sources: Sources<'a, 'r>,
    path: &'a str,
    language: Language,
    /// The class of a line that the statements show and do not change. In a new item, such a
    /// line came from a different place.
    kept: Class,
}

impl<'a> Writer<'a, '_> {
    /// The rows with the full text of the member. A deleted line and a note go next to their
    /// line of the new tree.
    fn full(&self, lines: Lines<'a>, mut text: MemberText<'a>) -> Vec<Row> {
        text.0.extend(lines.outside(&text));
        text.0.sort_unstable();
        let texts = text.texts();
        let base = texts
            .iter()
            .filter(|text| !text.trim().is_empty())
            .map(|text| text.indent())
            .min()
            .unwrap_or(0);
        let laid = Block::lay(&texts, self.language);
        let end = text.0.last().map_or(0, |&(line, _)| line);
        let own: Vec<Option<CodeLine<'a>>> = text.0.iter().map(|&(line, _)| lines.new_line(line)).collect();
        let Lines {
            mut before,
            mut after,
            pending,
            ..
        } = lines;
        let source = text.0.iter().zip(laid).zip(own);
        let rows = source.flat_map(|((&(line, source), laid), own)| {
            let mut above = before.remove(&line).unwrap_or_default();
            above.sort_by_key(|line| line.code().map_or((true, 0), |code| (false, code.line)));
            let below = after.remove(&line).unwrap_or_default();
            let [above, below] = [above, below].map(|lines| self.all_removed(&lines, line, base));
            [above, self.kept(line, source, laid, own), below].into_iter().flatten()
        });
        let mut rows: Vec<Row> = rows.collect();
        let left: Vec<Line<'a>> = before.into_values().chain(after.into_values()).flatten().chain(pending).collect();
        rows.extend(self.all_removed(&left, end, base));
        rows
    }

    fn all_removed(&self, lines: &[Line<'a>], place: u32, base: usize) -> Vec<Row> {
        lines.iter().flat_map(|line| self.removed(line, place, base)).collect()
    }

    /// The rows of one line of the new tree. `shown` is the line under a statement.
    fn kept(&self, line: u32, text: &'a str, laid: Vec<Laid>, shown: Option<CodeLine<'a>>) -> Vec<Row> {
        let class = match shown.map(|shown| shown.side) {
            None => Class::Plain,
            Some(RowSide::New) => Class::Added,
            Some(_) => self.kept,
        };
        let text = text.trim();
        let changed = shown.filter(|shown| shown.text.trim() == text).map_or_default(|shown| shown.ranges());
        let links = self.sources.names.links_of_text(self.sources.trees, self.path, line, text);
        let paint = Paint {
            text,
            changed: &changed,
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

    /// The rows of a deleted line or of a note, next to a line of the new tree.
    fn removed(&self, line: &Line<'a>, place: u32, base: usize) -> Vec<Row> {
        let code = match line {
            Line::Note(text) => return vec![Row::note(text.note(), place)],
            Line::Code(code) => code,
        };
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
            changed: &code.ranges(),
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
    fn changed_lines(&self, lines: &Lines<'a>) -> Vec<Row> {
        let blocks = lines.all.chunk_by(|a, b| a.code().is_some() && b.code().is_some());
        blocks.flat_map(|block| self.block(block)).collect()
    }

    fn block(&self, block: &[Line<'a>]) -> Vec<Row> {
        if let [Line::Note(text)] = block {
            return vec![Row::note(text.note(), 0)];
        }
        let code: Vec<CodeLine<'a>> = block.iter().filter_map(Line::code).collect();
        let texts: Vec<&str> = code.iter().map(|code| code.text).collect();
        let laid = Block::lay(&texts, self.language);
        let rows = code.iter().zip(laid).flat_map(|(code, laid)| match code.tree() {
            Side::Old => Self::deleted(code, laid, 0, 0),
            Side::New => self.kept(code.line, code.text, laid, Some(*code)),
        });
        rows.collect()
    }
}

impl<'a> Line<'a> {
    fn code(&self) -> Option<CodeLine<'a>> {
        match self {
            Line::Code(code) => Some(*code),
            Line::Note(_) => None,
        }
    }
}

impl<'a> Sources<'a, '_> {
    /// A card for each member with a line under a statement.
    pub(super) fn cards(self, review: &Review<'a>, places: &Places<'a>) -> Cards {
        let mut records: BTreeMap<usize, Vec<Record<'a>>> = BTreeMap::new();
        let lines = review.statements.iter().flat_map(|statement| self.placed(statement, places));
        for (member, record) in lines {
            records.entry(member).or_default().push(record);
        }
        let cards = records.into_iter().map(|(member, records)| (member, self.card(member, &records)));
        cards.collect()
    }

    /// The lines of a statement with their members. A note goes with the line of code before it,
    /// and a note at the start goes with the first line of code.
    fn placed(self, statement: &Statement<'a>, places: &Places<'a>) -> Vec<(usize, Record<'a>)> {
        let members = statement.lines.iter().map(|line| {
            let code = line.code()?;
            self.project.known_member(places.of_code(&code), code.file)
        });
        let members: Vec<Option<usize>> = members.collect();
        let first = members.iter().flatten().next().copied();
        let lines = statement.lines.iter().zip(members).scan(first, |last, (line, member)| {
            *last = member.or(*last);
            Some(last.map(|member| (member, (statement.step, *line))))
        });
        lines.flatten().collect()
    }

    /// The rows of a member with no change. A member with no text has none.
    pub(super) fn plain_rows(self, member: usize) -> Vec<Row> {
        let path = self.project.path(member);
        let writer = Writer {
            sources: self,
            path,
            language: Language::of(path),
            kept: Class::Plain,
        };
        let text = self.trees.member(self.project, member);
        text.map_or_default(|text| writer.full(Lines::default(), text))
    }

    fn card(self, member: usize, records: &[Record<'a>]) -> Card {
        let path = self.project.path(member);
        let text = self.trees.member(self.project, member);
        let is_new = text.is_some() && self.project.members[member].status == Status::Added;
        let writer = Writer {
            sources: self,
            path,
            language: Language::of(path),
            kept: if is_new { Class::Moved } else { Class::Plain },
        };
        let lines = records.iter().map(|(_, line)| *line).fold(Lines::default(), Lines::add);
        let is_change = |(_, line): &&Record<'a>| line.code().is_some_and(|code| code.side != RowSide::Both);
        let changes: BTreeSet<usize> = records.iter().filter(is_change).map(|(step, _)| *step).collect();
        let all = || records.iter().map(|(step, _)| *step).collect();
        Card {
            changed: lines.changed(),
            moved: [0, 0],
            steps: if changes.is_empty() { all() } else { changes },
            rows: match text {
                Some(text) => writer.full(lines, text),
                None => writer.changed_lines(&lines),
            },
        }
    }
}

impl Card {
    /// The count of the changed lines.
    pub(super) fn size(&self) -> usize {
        self.changed.iter().map(BTreeSet::len).sum()
    }

    /// The added lines, the deleted lines, and the moved lines to the member and from it.
    pub(super) fn counts(&self) -> [usize; 4] {
        let [added, deleted] = [0, 1].map(|side| self.changed[side].len());
        [added, deleted, self.moved[0], self.moved[1]]
    }
}
