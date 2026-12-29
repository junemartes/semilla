//! The items and the lines of one step of the checked diff, in the form that the page needs.

use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap};

use anyhow::{Context as _, Result};
use semilla_core::methodflow::{ItemSite, ProjectFlow, ProjectItem};
use semilla_core::treejudge::Lines;
use semilla_core::treereview::{ReviewRow, RowKind, RowSide, Substep};
use semilla_core::view::Status;
use semilla_view::{IntentView, StatementView};

use super::marks::Marks;
use super::row::Side;
use super::text::SourceText;
use super::trees::Trees;

pub(super) struct Review<'a> {
    pub(super) items: Vec<Item<'a>>,
    pub(super) statements: Vec<Statement<'a>>,
}

/// An item of one of the two trees.
pub(super) struct Item<'a> {
    /// The site in the new tree. A removed item has its site in the old tree.
    pub(super) site: Site<'a>,
    /// Each site with its tree: the new tree is first.
    pub(super) sites: Vec<(Side, Site<'a>)>,
    pub(super) status: Status,
    /// The step of the first statement that changes the item.
    pub(super) step: Option<usize>,
}

/// The identity of a site: its tree, its file, and its number in the file. The two trees number
/// their items apart.
pub(super) type ItemKey<'a> = (Side, &'a str, usize);

#[derive(Clone, Copy)]
pub(super) struct Site<'a> {
    pub(super) item: &'a ItemSite,
    pub(super) kind: Kind,
    /// The first line, with the comments and the attributes of a function.
    pub(super) first: u32,
    /// The line of the name.
    pub(super) line: u32,
    pub(super) last: u32,
}

/// The use of an item on the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    /// A type with a node of its own.
    Type,
    /// An `impl` block. Its items go to the node of its type.
    Impl,
    Module,
    /// A field or a variant: the card of its type shows it.
    Inner,
    /// An import has no card.
    Import,
    Function,
    /// An item that has a card with all its text.
    Text,
    /// An item that has a card only for its changed lines.
    Other,
}

pub(super) struct Statement<'a> {
    /// The step of the intent file.
    pub(super) step: usize,
    pub(super) step_text: Option<&'a str>,
    /// The substeps around the statement, from the outer one to the inner one.
    pub(super) substeps: &'a [Substep],
    pub(super) lines: Vec<Line<'a>>,
    /// The old place and the new place of the lines that a statement moves or changes.
    pub(super) pairs: Vec<[Block<'a>; 2]>,
    /// Each place of the statement.
    pub(super) sites: Vec<(Side, Block<'a>)>,
    pub(super) files: Vec<&'a str>,
}

/// A step of the intent file, or a substep in it. The order is the order of the intent file.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Part {
    pub(super) step: usize,
    /// The number of each substep, from the outer one to the inner one. A step has none.
    pub(super) substeps: Vec<usize>,
}

/// A line under a statement that has a place on the page.
#[derive(Clone)]
pub(super) enum Line<'a> {
    Code(CodeLine<'a>),
    Note(Cow<'a, str>),
}

/// What the diff does with a line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Change {
    Removed,
    Added,
    /// The line of the old tree goes to a different place.
    Left,
    /// The line of the new tree comes from a different place.
    Arrived,
    Kept,
}

#[derive(Clone, Debug)]
pub(super) struct CodeLine<'a> {
    pub(super) change: Change,
    pub(super) file: &'a str,
    pub(super) line: u32,
    pub(super) text: &'a str,
    pub(super) marks: Marks,
}

/// Some lines of one file, one below the other.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Block<'a> {
    pub(super) file: &'a str,
    pub(super) first: u32,
    pub(super) last: u32,
}

/// A line number of the checked diff.
trait LineNumber {
    fn line(self) -> Result<u32>;
}

impl LineNumber for usize {
    fn line(self) -> Result<u32> {
        u32::try_from(self).with_context(|| format!("the line number {self} is too large"))
    }
}

impl<'a> Review<'a> {
    pub(super) fn of(view: &'a IntentView, step: usize, trees: &Trees<'a>) -> Result<Self> {
        let statements: Vec<&StatementView> = view.statements.iter().filter(|statement| statement.step == step).collect();
        let project = view.projects.get(&step);
        let steps: HashMap<usize, usize> = statements.iter().map(|statement| (statement.number, statement.intent_step)).collect();
        let items = project.map_or(&[][..], |project| &project.items);
        let read = statements.iter().map(|statement| Statement::of(statement, project, trees));
        let mut read: Vec<Statement<'a>> = read.collect::<Result<_>>()?;
        read.extend(project.map_or_default(|project| Statement::of_moved_files(project, &steps)));
        Ok(Review {
            items: items
                .iter()
                .filter_map(|item| Item::of(item, &steps).transpose())
                .collect::<Result<_>>()?,
            statements: read,
        })
    }

    /// Each line of code.
    pub(super) fn code(&self) -> impl Iterator<Item = &CodeLine<'a>> {
        self.statements
            .iter()
            .flat_map(|statement| &statement.lines)
            .filter_map(|line| match line {
                Line::Code(code) => Some(code),
                Line::Note(_) => None,
            })
    }

    /// Each changed line.
    pub(super) fn changed(&self) -> impl Iterator<Item = &CodeLine<'a>> {
        self.code().filter(|code| code.change != Change::Kept)
    }
}

impl<'a> Item<'a> {
    /// An item with no site has no place on the page.
    fn of(item: &'a ProjectItem, steps: &HashMap<usize, usize>) -> Result<Option<Self>> {
        let sites = [(Side::New, &item.new), (Side::Old, &item.old)];
        let sites = sites.into_iter().filter_map(|(side, site)| Some((side, site.as_ref()?)));
        let sites: Vec<_> = sites.map(|(side, site)| Ok((side, Site::of(site)?))).collect::<Result<_>>()?;
        Ok(sites.first().map(|&(_, site)| Item {
            site,
            status: item.status,
            step: item.statements.iter().find_map(|number| steps.get(number).copied()),
            sites: sites.clone(),
        }))
    }

    /// The key of the site in the new tree, or of the only site.
    pub(super) fn key(&self) -> ItemKey<'a> {
        self.keys().next().unwrap_or((Side::New, "", 0))
    }

    /// The key of each site.
    pub(super) fn keys(&self) -> impl Iterator<Item = ItemKey<'a>> {
        self.sites.iter().map(|(side, site)| (*side, site.item.file.as_str(), site.item.id))
    }

    pub(super) fn file(&self) -> &'a str {
        &self.site.item.file
    }

    /// The key of the item around this item.
    pub(super) fn parent(&self) -> Option<ItemKey<'a>> {
        let (side, file, _) = self.key();
        Some((side, file, self.site.item.parent?))
    }
}

impl<'a> Site<'a> {
    fn of(item: &'a ItemSite) -> Result<Self> {
        Ok(Site {
            item,
            kind: Kind::of(&item.kind),
            first: item.function.as_ref().map_or(item.line, |function| function.first).line()?,
            line: item.line.line()?,
            last: item.end.line()?,
        })
    }

    /// The name with no kind word before it.
    pub(super) fn name(&self) -> &'a str {
        self.item.name.split_once(' ').map_or(&self.item.name, |(_, name)| name)
    }
}

impl Kind {
    fn of(kind: &str) -> Kind {
        match kind {
            "struct" | "enum" | "trait" | "union" | "class" | "interface" => Kind::Type,
            "impl" => Kind::Impl,
            "mod" => Kind::Module,
            "field" | "variant" => Kind::Inner,
            "use" | "extern_crate" => Kind::Import,
            "fn" => Kind::Function,
            "const" | "static" | "type" | "macro_rules" | "macro_call" => Kind::Text,
            _ => Kind::Other,
        }
    }

    /// True for a type, a trait, or an `impl`: the items in it have one node.
    pub(super) fn has_node(self) -> bool {
        matches!(self, Kind::Type | Kind::Impl)
    }
}

impl<'a> Statement<'a> {
    fn of(statement: &'a StatementView, project: Option<&'a ProjectFlow>, trees: &Trees<'a>) -> Result<Self> {
        let rows = || statement.lines.iter();
        let files = project.and_then(|project| project.statement_files.get(&statement.number));
        let sites = rows().filter(|row| row.kind == RowKind::Place).flat_map(|row| &row.sites);
        let lines: Vec<Line<'a>> = rows().filter_map(|row| Line::of(row).transpose()).collect::<Result<_>>()?;
        Ok(Statement {
            step_text: statement.step_text.as_deref().filter(|text| !text.is_empty()),
            substeps: &statement.substeps,
            lines: lines
                .into_iter()
                .filter(|line| line.code().is_none_or(|code| code.is_on_page(trees)))
                .collect(),
            pairs: rows().filter_map(|row| Block::pair(row).transpose()).collect::<Result<_>>()?,
            sites: sites.map(|lines| Ok((Side::of(lines), Block::of(lines)?))).collect::<Result<_>>()?,
            files: files.into_iter().flatten().map(String::as_str).collect(),
            ..Statement::found(statement.intent_step, Vec::new())
        })
    }

    /// Lines of a step that no statement of the check shows.
    pub(super) fn found(step: usize, lines: Vec<Line<'a>>) -> Self {
        Statement {
            step,
            step_text: None,
            substeps: &[],
            lines,
            pairs: Vec::new(),
            sites: Vec::new(),
            files: Vec::new(),
        }
    }

    /// The part of the intent file that the statement is in.
    pub(super) fn part(&self) -> Part {
        Part {
            step: self.step,
            substeps: self.substeps.iter().map(|substep| substep.number).collect(),
        }
    }

    /// A note at each file with a new path. The check shows no line for it.
    fn of_moved_files(project: &'a ProjectFlow, steps: &HashMap<usize, usize>) -> Vec<Self> {
        let moved = project.moved_files.iter().filter_map(|(old, new)| {
            let has_both = |files: &BTreeSet<String>| files.contains(old) && files.contains(new);
            let mut owners = project.statement_files.iter().filter(|(_, files)| has_both(files));
            let step = owners.find_map(|(number, _)| steps.get(number))?;
            let note = Line::Note(format!("the old path of this file: {old}").into());
            Some(Statement {
                files: vec![new],
                ..Statement::found(*step, vec![note])
            })
        });
        moved.collect()
    }

    /// The place of a note with no line of code before it or after it: the last place of the
    /// statement, or else its file.
    pub(super) fn place(&self) -> Option<(Side, &'a str, u32)> {
        let site = self.sites.last().map(|(side, block)| (*side, block.file, block.first));
        site.or_else(|| Some((Side::New, *self.files.last()?, 0)))
    }
}

impl<'a> Line<'a> {
    fn of(row: &'a ReviewRow) -> Result<Option<Self>> {
        Ok(match row.kind {
            RowKind::Code => Some(Line::Code(CodeLine {
                change: match row.side {
                    Some(RowSide::Old) => Change::Removed,
                    Some(RowSide::New) => Change::Added,
                    Some(RowSide::Both) | None => Change::Kept,
                },
                file: &row.file,
                line: row.line.line()?,
                text: &row.text,
                marks: CodeLine::marks(&row.text, &row.changed),
            })),
            RowKind::Note => Some(Line::Note(row.text.as_str().into())),
            _ => None,
        })
    }

    pub(super) fn code(&self) -> Option<&CodeLine<'a>> {
        match self {
            Line::Code(code) => Some(code),
            Line::Note(_) => None,
        }
    }
}

impl Change {
    /// The tree of the line. A kept line has its place in the new tree.
    pub(super) fn side(self) -> Side {
        match self {
            Change::Removed | Change::Left => Side::Old,
            Change::Added | Change::Arrived | Change::Kept => Side::New,
        }
    }
}

impl<'a> CodeLine<'a> {
    /// A line that the check does not show.
    pub(super) fn full(change: Change, file: &'a str, line: u32, text: &'a str) -> Self {
        CodeLine {
            change,
            file,
            line,
            text,
            marks: Marks::Full,
        }
    }
}

impl CodeLine<'_> {
    /// The marks of the check count the bytes of the line.
    fn marks(text: &str, changed: &[(usize, usize)]) -> Marks {
        let cut = text.indent();
        let place = |byte| text.position(byte).saturating_sub(cut);
        Marks::of(changed.iter().map(|&(first, last)| [place(first), place(last)]).collect())
    }

    pub(super) fn side(&self) -> Side {
        self.change.side()
    }

    /// False for a kept line with a number of the old tree. The check shows such lines around a
    /// removed line. The comparison of the two texts gives them their place.
    fn is_on_page(&self, trees: &Trees<'_>) -> bool {
        self.change != Change::Kept
            || trees
                .line(Side::New, self.file, self.line)
                .is_some_and(|text| text.trim() == self.text.trim())
    }
}

impl Side {
    fn of(lines: &Lines) -> Side {
        if lines.old { Side::Old } else { Side::New }
    }
}

impl<'a> Block<'a> {
    /// The old place and the new place of some lines: a place line with one range in each tree,
    /// or a note with the two places of one line. The old lines of a copy stay in their place.
    fn pair(row: &'a ReviewRow) -> Result<Option<[Self; 2]>> {
        match row.kind {
            RowKind::Place if !row.text.starts_with("copied ") => {
                let (old, new): (Vec<&Lines>, Vec<&Lines>) = row.sites.iter().partition(|lines| lines.old);
                let ([old], [new]) = (&old[..], &new[..]) else {
                    return Ok(None);
                };
                Ok(Some([Block::of(old)?, Block::of(new)?]))
            }
            RowKind::Note => Ok(Self::in_note(&row.text)),
            _ => Ok(None),
        }
    }

    fn of(lines: &'a Lines) -> Result<Self> {
        Ok(Block {
            file: &lines.file,
            first: lines.first.line()?,
            last: lines.last.line()?,
        })
    }

    /// `moved from a.rs:3 to b.rs:5`.
    fn in_note(text: &'a str) -> Option<[Self; 2]> {
        let (old, new) = text.strip_prefix("moved from ")?.split_once(" to ")?;
        Some([Self::at(old)?, Self::at(new)?])
    }

    /// `a.rs:3`.
    fn at(place: &'a str) -> Option<Self> {
        let (file, line) = place.rsplit_once(':')?;
        let line = line.parse().ok()?;
        (!file.contains(char::is_whitespace)).then_some(Block {
            file,
            first: line,
            last: line,
        })
    }

    pub(super) fn size(&self) -> usize {
        self.lines().count()
    }

    pub(super) fn lines(&self) -> std::ops::RangeInclusive<u32> {
        self.first..=self.last
    }

    /// True when the other block is around this block.
    pub(super) fn is_in(&self, outer: &Self) -> bool {
        self.file == outer.file && outer.first <= self.first && self.last <= outer.last
    }

    pub(super) fn overlaps(&self, other: &Self) -> bool {
        self.file == other.file && self.first <= other.last && other.first <= self.last
    }

    /// The block with a next block, if the next block starts at the line after this block.
    pub(super) fn joined(&self, next: &Self) -> Option<Self> {
        (self.file == next.file && self.last.checked_add(1) == Some(next.first)).then_some(Block { last: next.last, ..*self })
    }
}

#[cfg(test)]
mod tests {
    use super::Block;

    #[test]
    fn a_note_of_a_moved_line_has_its_two_places() {
        let place = |file, line| Block {
            file,
            first: line,
            last: line,
        };
        assert_eq!(
            Block::in_note("moved from src/a.rs:3 to src/b.rs:5"),
            Some([place("src/a.rs", 3), place("src/b.rs", 5)])
        );
        assert_eq!(Block::in_note("moved from src/a.rs:3 to the end"), None);
    }
}
