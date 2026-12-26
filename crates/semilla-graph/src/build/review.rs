//! The items and the lines of one step of the checked diff, in the form that the page needs.

use anyhow::{Context as _, Result};
use semilla_core::methodflow::{ItemSite, ProjectItem};
use semilla_core::treejudge::Lines;
use semilla_core::treereview::{ReviewRow, RowKind, RowSide};
use semilla_core::view::Status;
use semilla_view::{IntentView, StatementView};

use super::row::Side;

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
}

/// The identity of an item: its file, and its number in the file.
pub(super) type ItemKey<'a> = (&'a str, usize);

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
    pub(super) lines: Vec<Line<'a>>,
    /// The two ends of each move.
    pub(super) moves: Vec<[Block<'a>; 2]>,
}

/// A line under a statement that has a place on the page.
#[derive(Clone, Copy)]
pub(super) enum Line<'a> {
    Code(CodeLine<'a>),
    Note(&'a str),
}

#[derive(Clone, Copy, Debug)]
pub(super) struct CodeLine<'a> {
    pub(super) side: RowSide,
    pub(super) file: &'a str,
    pub(super) line: u32,
    pub(super) text: &'a str,
    pub(super) changed: &'a [(usize, usize)],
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
    pub(super) fn of(view: &'a IntentView, step: usize) -> Result<Self> {
        let items = view.projects.get(&step).map_or(&[][..], |project| &project.items);
        let statements = view.statements.iter().filter(|statement| statement.step == step);
        Ok(Review {
            items: items.iter().filter_map(|item| Item::of(item).transpose()).collect::<Result<_>>()?,
            statements: statements.map(Statement::of).collect::<Result<_>>()?,
        })
    }

    /// Each line of code with its statement.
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
        self.code().filter(|code| code.side != RowSide::Both)
    }
}

impl<'a> Item<'a> {
    /// An item with no site has no place on the page.
    fn of(item: &'a ProjectItem) -> Result<Option<Self>> {
        let sites = [(Side::New, &item.new), (Side::Old, &item.old)];
        let sites = sites.into_iter().filter_map(|(side, site)| Some((side, site.as_ref()?)));
        let sites: Vec<_> = sites.map(|(side, site)| Ok((side, Site::of(site)?))).collect::<Result<_>>()?;
        Ok(sites.first().map(|&(_, site)| Item {
            site,
            status: item.status,
            sites: sites.clone(),
        }))
    }

    pub(super) fn key(&self) -> ItemKey<'a> {
        self.site.key()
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

    fn key(&self) -> ItemKey<'a> {
        (&self.item.file, self.item.id)
    }

    /// The name with no kind word before it.
    pub(super) fn name(&self) -> &'a str {
        self.item.name.split_once(' ').map_or(&self.item.name, |(_, name)| name)
    }
}

impl Kind {
    fn of(kind: &str) -> Kind {
        match kind {
            "struct" | "enum" | "trait" => Kind::Type,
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
    fn of(statement: &'a StatementView) -> Result<Self> {
        Ok(Statement {
            step: statement.intent_step,
            step_text: statement.step_text.as_deref().filter(|text| !text.is_empty()),
            lines: statement
                .lines
                .iter()
                .filter_map(|row| Line::of(row).transpose())
                .collect::<Result<_>>()?,
            moves: statement
                .lines
                .iter()
                .filter_map(|row| Block::ends(row).transpose())
                .collect::<Result<_>>()?,
        })
    }
}

impl<'a> Line<'a> {
    fn of(row: &'a ReviewRow) -> Result<Option<Self>> {
        Ok(match row.kind {
            RowKind::Code => Some(Line::Code(CodeLine {
                side: row.side.unwrap_or(RowSide::Both),
                file: &row.file,
                line: row.line.line()?,
                text: &row.text,
                changed: &row.changed,
            })),
            RowKind::Note => Some(Line::Note(&row.text)),
            _ => None,
        })
    }
}

impl CodeLine<'_> {
    /// The tree of the line. A kept line has its place in the new tree.
    pub(super) fn tree(&self) -> Side {
        match self.side {
            RowSide::Old => Side::Old,
            RowSide::New | RowSide::Both => Side::New,
        }
    }
}

impl<'a> Block<'a> {
    /// The old place and the new place of a moved block: a place line with one range in each
    /// tree, or a note with the two places of one line.
    fn ends(row: &'a ReviewRow) -> Result<Option<[Self; 2]>> {
        match row.kind {
            RowKind::Place => {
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
