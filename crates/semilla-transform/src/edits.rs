//! The edits of one file and their composition.
//!
//! An edit replaces a byte range of the old text with parts: new text, or a byte range of the
//! old text (a hole) that is rendered with the edits inside it. The rules:
//! - An edit inside a hole of a different statement applies to the text of that hole.
//! - An edit inside the range of a different statement, but outside its holes, goes away with
//!   that range: the outer statement gives the text there.
//! - Each other overlap is a conflict, and so are two insertions at one point unless both
//!   take their order from the new tree. A statement in a conflict is false.
//! - A statement whose edit gives a result that does not parse at that edit is false, when the
//!   intent file has no error (an error leaves out a statement, so the result is not complete).
//!
//! A false statement gives no edit, and the rules depend only on the byte ranges of the old
//! text, so the order of the statements does not change the result.

use std::collections::{BTreeMap, BTreeSet};

use semilla_syntax::lang::{Docs, ELEMENT, TEMPLATE, marks};
use semilla_syntax::rs::SyntaxKind;

use crate::neighbors::{Claim, Image, Origin, Seen};
use crate::source::Source;
use crate::trace::{Carry, Seg, Src, Trace};

/// A part of the text of an edit.
#[derive(Clone, Debug)]
pub(crate) enum Part {
    Text(String),
    /// A byte range of the old text, with the edits inside it.
    Old(usize, usize),
    /// A byte range of the old text, with the edits inside it, that goes to a different file:
    /// it renders as nothing here (a move between two files).
    Export(usize, usize),
    /// The text that statement `.0` exports from a different file.
    Import(usize),
    /// Render this source-side copy into the export table without inserting it in the source.
    CopyOut,
    /// A byte range of the old text that a copy repeats: it holds only the edits of the inner
    /// statements of its own statement, so the edits of the other statements stay at the
    /// old text.
    Copy(usize, usize),
}

/// One edit of the old text of a file.
#[derive(Clone, Debug)]
pub(crate) struct Edit {
    pub(crate) file: String,
    pub(crate) start: usize,
    pub(crate) end: usize,
    pub(crate) stmt: usize,
    pub(crate) parts: Vec<Part>,
    /// For an insertion: its place in the new tree, which orders insertions at one point
    /// (see `Edit::node_order` and `Edit::comment_order`).
    pub(crate) order: Option<usize>,
    /// For a node that comes from the new tree: its range there and its neighbors.
    pub(crate) origin: Option<Origin>,
    /// For a node at a place that the statement names: what the result must show.
    pub(crate) claim: Option<Claim>,
}

impl Edit {
    /// The index of the first part with the old range of part `k`: a hole that NEW uses again
    /// renders the edits whose home is its first use, so each use gets the changed text.
    fn first_part(&self, k: usize) -> usize {
        let range = |part: &Part| match part {
            Part::Old(start, end) | Part::Copy(start, end) => Some((*start, *end)),
            Part::Text(_) | Part::Export(..) | Part::Import(_) | Part::CopyOut => None,
        };
        self.parts.iter().position(|part| range(part) == range(&self.parts[k])).unwrap_or(k)
    }

    /// The order of a node whose first token has index `tok` in the new tree.
    pub(crate) fn node_order(tok: usize) -> usize {
        tok * 2 + 1
    }

    /// The order of a comment of the new tree before the token of index `tok`: before a node
    /// that starts at that token, after each node before it.
    pub(crate) fn comment_order(tok: usize) -> usize {
        tok * 2
    }
}

/// Where an edit applies: at the top of the file, in a hole of a different edit, or nowhere
/// because it lies in the range of a different edit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Home {
    Top,
    Export,
    Hole(usize, usize),
    Gone(usize),
}

/// The result of the edits of one file.
#[derive(Debug, Default)]
pub(crate) struct Composed {
    pub(crate) text: String,
    /// The statements that are false, with the reason.
    pub(crate) fails: BTreeMap<usize, String>,
    /// The statements with a site that goes away with a different statement.
    pub(crate) gone: BTreeMap<usize, Gone>,
    /// For each statement: the count of its edits, and the count of them that go away.
    pub(crate) effect: BTreeMap<usize, (usize, usize)>,
    /// The text that each statement exports to a different file.
    pub(crate) exports: BTreeMap<usize, String>,
    /// The added nodes in the text that each statement exports (see `Placed`).
    pub(crate) placed: BTreeMap<usize, Vec<Placed>>,
    /// The edits in the text that each statement exports (see `Blame`).
    pub(crate) blames: BTreeMap<usize, Vec<Blame>>,
    /// Where each byte of the result comes from.
    pub(crate) trace: Trace,
}

/// The edits of a statement that go away: the outer statement and the old line of each,
/// and the old lines of the edits of the statement that apply.
pub(crate) type Gone = (BTreeSet<(usize, usize)>, BTreeSet<usize>);

/// The result range of one edit: start, end, statement, and the index of the edit.
type Span = (usize, usize, usize, usize);

/// An added node inside a text that a statement exports: its byte range in that text, its
/// statement, and its origin in the new tree. The file that imports the text checks its place.
pub(crate) type Placed = (usize, usize, usize, Origin);

/// An edit inside a text that a statement exports: its byte range in that text and its
/// statement. A parse error in the import of that text blames the statement of the smallest
/// such edit that holds it.
pub(crate) type Blame = (usize, usize, usize);

/// The text that a statement exports, its trace, its added nodes, and its edits.
type Exported = (String, Vec<Seg>, Vec<Placed>, Vec<Blame>);

/// A rendered text and the result range of each edit in it.
type Rendered = (String, Vec<Span>, Vec<Seg>);

/// The composition of the edits of one file.
pub(crate) struct Compose<'a> {
    pub(crate) old: &'a Source,
    /// True if the new file parses, so a parse error of the result counts.
    pub(crate) new_parses: bool,
    /// The text of each statement that moves a node from a different file.
    pub(crate) imports: &'a BTreeMap<usize, String>,
    /// The added nodes in the text of each import.
    pub(crate) placed: &'a BTreeMap<usize, Vec<Placed>>,
    /// The edits in the text of each import.
    pub(crate) blames: &'a BTreeMap<usize, Vec<Blame>>,
    /// The outer statement of each inner statement: an edit of a false statement, or of an
    /// inner statement of a false statement, does not apply.
    pub(crate) parents: &'a BTreeMap<usize, usize>,
    /// True when the texts that move between files are settled, so the place of an added
    /// node can be shown: an added node in a file that a move fills has its neighbors only then.
    pub(crate) places: bool,
}

impl Compose<'_> {
    /// The result text of the edits, with each statement that is false.
    pub(crate) fn run(&self, edits: &[Edit], fails: &BTreeMap<usize, String>) -> Composed {
        let mut composed = Composed {
            fails: fails.clone(),
            ..Composed::default()
        };
        while let Some(more) = self.round(edits, &mut composed) {
            composed.fails.extend(more);
        }
        composed
    }

    /// One round: the edits of the statements that are not false yet. `None` when no new
    /// statement is false; else the new false statements.
    fn round(&self, all: &[Edit], composed: &mut Composed) -> Option<BTreeMap<usize, String>> {
        let live: Vec<&Edit> = all.iter().filter(|edit| !self.dead(edit.stmt, &composed.fails)).collect();
        let followed: Vec<Edit> = live.iter().map(|edit| Compose::follow(edit, &live)).collect();
        let edits: Vec<&Edit> = followed.iter().collect();
        let (homes, conflicts) = self.homes(&edits);
        if !conflicts.is_empty() {
            return Some(conflicts);
        }
        let taken = Compose::taken(&edits);
        if !taken.is_empty() {
            return Some(taken);
        }
        let still = self.still(&edits, &homes);
        if !still.is_empty() {
            return Some(still);
        }
        let (text, spans, segs) = self.render(&edits, &homes, (0, self.old.tokens.text.len()), Home::Top);
        // A round before the text of a live import is known does not judge the parse: the
        // next round has the import (a move into code that the same file adds).
        let waiting = edits
            .iter()
            .flat_map(|edit| &edit.parts)
            .any(|part| matches!(part, Part::Import(stmt) if !self.imports.contains_key(stmt) && !self.dead(*stmt, &composed.fails)));
        let mut broken = if waiting {
            BTreeMap::new()
        } else {
            self.broken((&text, &spans, &segs), &composed.fails)
        };
        if broken.is_empty() && self.places {
            broken = self.misplaced(&edits, (&text, &spans, &segs), &composed.fails);
        }
        composed.text = text;
        composed.gone = self.gone(&edits, &homes);
        composed.effect = homes.iter().zip(&edits).fold(BTreeMap::new(), |mut effect, (home, edit)| {
            let entry: &mut (usize, usize) = effect.entry(edit.stmt).or_default();
            entry.0 += 1;
            entry.1 += usize::from(matches!(home, Home::Gone(_)));
            effect
        });
        let exports = self.exports(&edits, &homes);
        composed.exports = exports.iter().map(|(stmt, (text, _, _, _))| (*stmt, text.clone())).collect();
        composed.placed = exports.iter().map(|(stmt, (_, _, placed, _))| (*stmt, placed.clone())).collect();
        composed.blames = exports.iter().map(|(stmt, (_, _, _, blames))| (*stmt, blames.clone())).collect();
        composed.trace = Trace {
            segs,
            exports: exports.into_iter().map(|(stmt, (_, segs, _, _))| (stmt, segs)).collect(),
            edits: Compose::ranges(&edits, &homes),
        };
        (!broken.is_empty()).then_some(broken)
    }

    /// An insertion next to an anchor that a different statement moves goes with the anchor:
    /// its point goes to the edge of the moved hole on the side of the anchor, and the hole
    /// holds it (see `hole`). An added node that the new tree has in the old file of the
    /// anchor does not go to a different file with it. Each other edit stays as it is.
    fn follow(edit: &Edit, edits: &[&Edit]) -> Edit {
        let mut moved = edit.clone();
        let Some(claim) = edit.claim.as_ref().filter(|_| edit.start == edit.end) else {
            return moved;
        };
        let (Some((lo, hi)), crate::neighbors::Want::Next(after, _)) = (claim.anchor, &claim.want) else {
            return moved;
        };
        // A node that the new tree has in this file does not go with an anchor that moves
        // to a different file.
        let stays = Compose::stays(edit);
        let holes = edits
            .iter()
            .filter(|other| other.stmt != edit.stmt && Compose::moves(other))
            .flat_map(|other| other.parts.iter())
            .filter_map(|part| match part {
                Part::Old(a, b) if *a <= lo && hi <= *b && !(*a < edit.start && edit.start < *b) => Some((*a, *b)),
                Part::Export(a, b) if *a <= lo && hi <= *b && !(*a < edit.start && edit.start < *b) && !stays => Some((*a, *b)),
                _ => None,
            });
        if let Some((a, b)) = holes.min_by_key(|(a, b)| b - a) {
            let point = if *after { b } else { a };
            moved.start = point;
            moved.end = point;
        }
        moved
    }

    /// True if an edit moves a node: the delete of a move to a different file, or the insert
    /// of a move in one file.
    fn moves(edit: &Edit) -> bool {
        matches!(edit.parts.as_slice(), [Part::Export(..)]) || (edit.start == edit.end && edit.parts.iter().any(|part| matches!(part, Part::Old(..))))
    }

    /// True if an edit takes old text away and writes no text in its place: the cut of a move.
    /// An edit that writes text at the old place (the use of a new local) is no cut.
    fn cut(edit: &Edit) -> bool {
        edit.start < edit.end && !edit.parts.iter().any(|part| matches!(part, Part::Text(text) if !text.trim().is_empty()))
    }

    /// True if the new tree has the node of an insertion in its own old file.
    fn stays(edit: &Edit) -> bool {
        edit.origin.as_ref().is_some_and(|origin| origin.file == edit.file)
    }

    /// True if the anchor of an insertion lies in the old byte range `start..end`.
    fn anchored_in(edit: &Edit, (start, end): (usize, usize)) -> bool {
        edit.claim
            .as_ref()
            .and_then(|claim| claim.anchor)
            .is_some_and(|(lo, hi)| start <= lo && hi <= end)
    }

    /// True if the anchor of an insertion holds the whole hole `start..end`: the anchor names
    /// the old code that a different statement wraps, so the place is before or after the new
    /// code around it (an anchor names a place of the old tree).
    fn anchored_on(edit: &Edit, (start, end): (usize, usize)) -> bool {
        edit.claim
            .as_ref()
            .and_then(|claim| claim.anchor)
            .is_some_and(|(lo, hi)| lo <= start && end <= hi)
    }

    /// The moves in one file whose node stays where it is: the insert and the delete are in
    /// the same text with only spaces between them. Such a move has no effect.
    fn still(&self, edits: &[&Edit], homes: &[Home]) -> BTreeMap<usize, String> {
        let text = &self.old.tokens.text;
        let blank = |a: usize, b: usize| text.get(a.min(b)..a.max(b)).is_some_and(|gap| gap.trim().is_empty());
        let inserts = (0..edits.len()).filter(|i| homes[*i] == Home::Top && edits[*i].start == edits[*i].end && Compose::moves(edits[*i]));
        inserts
            .filter_map(|i| {
                let insert = edits[i];
                let delete =
                    (0..edits.len()).find(|j| *j != i && homes[*j] == Home::Top && edits[*j].stmt == insert.stmt && Compose::cut(edits[*j]))?;
                let (start, end) = (edits[delete].start, edits[delete].end);
                (blank(insert.start, start) || blank(end, insert.start)).then(|| {
                    let shown = insert
                        .claim
                        .as_ref()
                        .map_or_else(|| "at this place".to_string(), |claim| claim.shown.clone());
                    (
                        insert.stmt,
                        format!("no effect: the moved code is {shown} in the old tree already, and it stays there"),
                    )
                })
            })
            .collect()
    }

    /// The result range of each edit of a different statement that writes over a part of
    /// the anchor of a claim: its text is a part of what the anchor becomes.
    fn changed(edits: &[&Edit], spans: &[Span], stmt: usize, claim: &Claim) -> Vec<(usize, usize)> {
        let Some((lo, hi)) = claim.anchor else { return Vec::new() };
        spans
            .iter()
            .filter(|(_, _, other, j)| *other != stmt && edits[*j].start < edits[*j].end && edits[*j].start < hi && lo < edits[*j].end)
            .map(|(start, end, _, _)| (*start, *end))
            .collect()
    }

    /// True if a different statement moves the anchor of a claim to a different file.
    fn away(edits: &[&Edit], stmt: usize, claim: &Claim) -> bool {
        let Some((lo, hi)) = claim.anchor else { return false };
        edits
            .iter()
            .filter(|edit| edit.stmt != stmt)
            .any(|edit| edit.parts.iter().any(|part| matches!(part, Part::Export(a, b) if *a <= lo && hi <= *b)))
    }

    /// True if a statement or one of its outer statements is false.
    fn dead(&self, stmt: usize, fails: &BTreeMap<usize, String>) -> bool {
        fails.contains_key(&stmt) || self.parents.get(&stmt).is_some_and(|outer| self.dead(*outer, fails))
    }

    /// The old range, the statement, and the holes of each edit that applies. The range that
    /// a copy repeats is no hole: its old text stays in place.
    fn ranges(edits: &[&Edit], homes: &[Home]) -> Vec<crate::trace::Range> {
        let parts_of = |edit: &Edit| {
            edit.parts
                .iter()
                .filter_map(|part| match part {
                    Part::Old(start, end) | Part::Export(start, end) => Some((*start, *end)),
                    Part::Text(_) | Part::Import(_) | Part::Copy(..) | Part::CopyOut => None,
                })
                .collect()
        };
        edits
            .iter()
            .zip(homes)
            .filter(|(_, home)| !matches!(home, Home::Gone(_)))
            .map(|(edit, _)| (edit.start, edit.end, edit.stmt, parts_of(edit)))
            .collect()
    }

    /// The carry of the old text in a home: the nearest hole of a move or a copy around it.
    fn carry(edits: &[&Edit], homes: &[Home], home: Home) -> Carry {
        let Home::Hole(i, k) = home else {
            return Carry::None;
        };
        let edit = edits[i];
        match &edit.parts[k] {
            Part::Copy(..) => Carry::Copy(edit.stmt),
            Part::Export(..) => Carry::Move(edit.stmt),
            Part::Old(a, b) if *b <= edit.start || *a >= edit.end => Carry::Move(edit.stmt),
            _ => Compose::carry(edits, homes, homes[i]),
        }
    }

    /// The rendered text, the trace, the added nodes, and the edits of each export part.
    fn exports(&self, edits: &[&Edit], homes: &[Home]) -> BTreeMap<usize, Exported> {
        let parts = edits
            .iter()
            .enumerate()
            .flat_map(|(i, edit)| edit.parts.iter().enumerate().map(move |(k, part)| (i, k, part)));
        parts
            .filter_map(|(i, k, part)| {
                let (text, spans, segs) = match part {
                    Part::Export(start, end) => self.render(edits, homes, (*start, *end), Home::Hole(i, k)),
                    Part::CopyOut => {
                        let mut out = Rendered::default();
                        self.render_edit(edits, homes, i, &mut out);
                        out
                    }
                    _ => return None,
                };
                let placed = spans
                    .iter()
                    .filter(|(_, _, _, j)| edits[*j].start == edits[*j].end)
                    .filter_map(|(a, b, stmt, j)| edits[*j].origin.clone().map(|origin| (*a, *b, *stmt, origin)))
                    .collect();
                let blames = spans.iter().map(|(a, b, stmt, _)| (*a, *b, *stmt)).collect();
                Some((edits[i].stmt, (text, segs, placed, blames)))
            })
            .collect()
    }

    /// For each statement with an edit that goes away: the outer statement and the old line
    /// of each such edit, and the old lines of its edits that apply.
    fn gone(&self, edits: &[&Edit], homes: &[Home]) -> BTreeMap<usize, Gone> {
        let mut gone: BTreeMap<usize, Gone> = BTreeMap::new();
        // The old ranges that a move in one file takes to a different place of the file.
        let carried: BTreeSet<(usize, usize, usize)> = edits
            .iter()
            .flat_map(|edit| {
                edit.parts.iter().filter_map(|part| match part {
                    Part::Old(a, b) if *b <= edit.start || *a >= edit.end => Some((edit.stmt, *a, *b)),
                    _ => None,
                })
            })
            .collect();
        homes.iter().zip(edits).for_each(|(home, edit)| {
            let line = self.old.tokens.line(edit.start);
            let entry = gone.entry(edit.stmt).or_default();
            // A move takes its code out first: an export inside code that a different
            // statement removes still has its effect at its target, also the cut of a move in
            // one file.
            let export = edit.parts.iter().any(|part| matches!(part, Part::Export(..)))
                || carried
                    .range((edit.stmt, edit.start, 0)..=(edit.stmt, edit.end, usize::MAX))
                    .any(|(_, _, b)| *b <= edit.end);
            match home {
                Home::Gone(outer) if !export => entry.0.insert((edits[*outer].stmt, line)),
                _ => entry.1.insert(line),
            };
        });
        gone.retain(|_, (lost, _)| !lost.is_empty());
        gone
    }

    /// The home of each edit and the statements in a conflict.
    fn homes(&self, edits: &[&Edit]) -> (Vec<Home>, BTreeMap<usize, String>) {
        let mut conflicts: BTreeMap<usize, BTreeSet<usize>> = BTreeMap::new();
        let copies: Vec<_> = edits.iter().map(|edit| self.copy_of(edit, edits)).collect();
        let homes: Vec<Home> = (0..edits.len()).map(|i| self.home(edits, &copies, i, &mut conflicts)).collect();
        Compose::points(edits, &homes, &mut conflicts);
        Compose::cycles(edits, &homes, &mut conflicts);
        let mut text: BTreeMap<usize, String> = self.twins(edits);
        text.extend(Self::outside_copy(edits, &homes, &copies));
        let more = conflicts
            .into_iter()
            .map(|(stmt, others)| {
                let names: Vec<String> = others.iter().map(|other| format!("statement {other}")).collect();
                (
                    stmt,
                    format!(
                        "it changes the same tokens as {}; make one site smaller, or put one statement inside the other",
                        names.join(", ")
                    ),
                )
            })
            .collect::<Vec<_>>();
        text.extend(more);
        (homes, text)
    }

    /// Edits whose homes lead back to themselves render nowhere, so their code would be lost:
    /// the statements of such a ring conflict.
    fn cycles(edits: &[&Edit], homes: &[Home], conflicts: &mut BTreeMap<usize, BTreeSet<usize>>) {
        let next = |i: usize| match homes[i] {
            Home::Top | Home::Export => None,
            Home::Hole(j, _) | Home::Gone(j) => Some(j),
        };
        for i in 0..edits.len() {
            let ring: Vec<usize> = std::iter::successors(next(i), |j| next(*j)).take(edits.len() + 1).collect();
            if ring.contains(&i) {
                let stmts: BTreeSet<usize> = ring.iter().map(|j| edits[*j].stmt).filter(|stmt| *stmt != edits[i].stmt).collect();
                conflicts.entry(edits[i].stmt).or_default().extend(stmts);
            }
        }
    }

    /// The statements that insert the same node of the new tree, when neither is an inner
    /// statement of the other: each is false.
    fn twins(&self, edits: &[&Edit]) -> BTreeMap<usize, String> {
        let origins: Vec<(usize, &Origin)> = edits
            .iter()
            .filter_map(|edit| edit.origin.as_ref().map(|origin| (edit.stmt, origin)))
            .collect();
        let pairs = origins.iter().enumerate().flat_map(|(k, a)| origins[k + 1..].iter().map(move |b| (a, b)));
        pairs
            .filter(|((a, x), (b, y))| a != b && x.overlaps(y) && !self.inside(*a, *b) && !self.inside(*b, *a))
            .flat_map(|((a, x), (b, y))| [(*a, x.twin_text(y, *b)), (*b, y.twin_text(x, *a))])
            .collect()
    }

    /// The statements whose inserted node is not between its neighbors of the new tree: a
    /// node that this file composes, and a node in the text of an import.
    fn misplaced(&self, edits: &[&Edit], (text, spans, segs): (&str, &[Span], &[Seg]), fails: &BTreeMap<usize, String>) -> BTreeMap<usize, String> {
        let result = Source::parse(text, self.old.lang);
        let imported: BTreeMap<usize, String> = segs
            .iter()
            .filter_map(|seg| match seg.src {
                Src::Import(stmt) => Some((seg.at, self.placed.get(&stmt)?)),
                Src::Old(..) | Src::Text(_) => None,
            })
            .flat_map(|(at, placed)| placed.iter().map(move |(a, b, stmt, origin)| (at + a, at + b, *stmt, origin)))
            .filter(|(_, _, stmt, _)| !self.dead(*stmt, fails))
            .filter_map(|(start, end, stmt, origin)| origin.misplaced(&result, (start, end)).map(|reason| (stmt, reason)))
            .collect();
        let inserted: Vec<(usize, usize)> = spans
            .iter()
            .filter(|(_, _, _, i)| edits[*i].start == edits[*i].end)
            .map(|(start, end, _, _)| (*start, *end))
            .collect();
        spans
            .iter()
            .filter_map(|(start, end, stmt, i)| {
                let origin = edits[*i].origin.as_ref().and_then(|origin| origin.misplaced(&result, (*start, *end)));
                let claim = || {
                    let claim = edits[*i].claim.as_ref()?;
                    let seen = Seen {
                        result: &result,
                        inserted: &inserted,
                        image: Image::of(
                            (text, segs),
                            claim.anchor,
                            (Compose::changed(edits, spans, *stmt, claim), Compose::away(edits, *stmt, claim)),
                        ),
                    };
                    claim.unmet(&seen, (*start, *end))
                };
                origin.or_else(claim).map(|reason| (*stmt, reason))
            })
            .chain(imported)
            .collect()
    }

    /// The smallest hole or range of a different statement that holds edit `i`. The other
    /// edits of a statement whose hole holds the edit do not conflict with it (the delete
    /// of a move holds its own hole), and the edits of the inner statements of the statement
    /// of edit `i` do not conflict with it. A range of an edit that is as large as a hole
    /// lies in that hole (the edit of the range has the hole as its home), so it is the
    /// inner of the two: edit `i` goes with the code of that edit, not into the hole.
    fn home(&self, edits: &[&Edit], copies: &[Option<usize>], i: usize, conflicts: &mut BTreeMap<usize, BTreeSet<usize>>) -> Home {
        let edit = edits[i];
        if matches!(edit.parts.last(), Some(Part::CopyOut)) {
            return Home::Export;
        }
        let others = || edits.iter().enumerate().filter(|(_, other)| other.stmt != edit.stmt);
        let holes: Vec<(usize, u8, Home)> = others()
            .filter_map(|(j, other)| self.hole(edit, (j, other), copies[j] == copies[i]))
            .chain(Compose::own_hole(edits, i))
            .collect();
        let owners: BTreeSet<usize> = holes
            .iter()
            .filter_map(|(_, _, home)| match home {
                Home::Hole(j, _) => Some(edits[*j].stmt),
                _ => None,
            })
            .collect();
        let ranges: Vec<(usize, u8, Home)> = others()
            .filter(|(j, other)| !owners.contains(&other.stmt) && !self.inside(other.stmt, edit.stmt) && copies[*j] == copies[i])
            .filter_map(|(j, other)| Compose::container(edit, (j, other), conflicts))
            .collect();
        holes.into_iter().chain(ranges).min().map_or(Home::Top, |(_, _, home)| home)
    }

    /// The smallest hole of old text or range of a different edit of the same statement that
    /// holds edit `i`: a site of a pattern in the code of a hole of a different site of the
    /// pattern. In a hole, the edit changes the text of the hole. In the range of an edit with
    /// a hole but in no hole (a hole that NEW drops, or a later place of a hole that occurs
    /// again), the code of the edit is not in the result: the edit goes away with the outer
    /// edit. An edit with no hole is no site with a hole, so it is no such edit (the removal of
    /// an item that an `inline` takes). The insertion of a move holds the old range of its
    /// delete at a different place, so it is no such edit either.
    fn own_hole(edits: &[&Edit], i: usize) -> Option<(usize, u8, Home)> {
        let edit = edits[i];
        let with_hole = |other: &Edit| other.parts.iter().any(|part| matches!(part, Part::Old(..)));
        let outer = |other: &Edit| {
            other.start < other.end
                && Compose::in_hole(edit, (other.start, other.end))
                && (other.start, other.end) != (edit.start, edit.end)
                && with_hole(other)
        };
        let holes = edits
            .iter()
            .enumerate()
            .filter(|(j, other)| *j != i && other.stmt == edit.stmt && edit.start < edit.end && outer(other));
        holes
            .map(|(j, other)| {
                let parts = other.parts.iter().enumerate().filter_map(|(k, part)| match part {
                    Part::Old(start, end) if Compose::in_hole(edit, (*start, *end)) => Some((end - start, 1, Home::Hole(j, k))),
                    _ => None,
                });
                parts.min().unwrap_or((other.end - other.start, 0, Home::Gone(j)))
            })
            .min()
    }

    /// The hole of edit `j` that holds `edit`. An insertion at the edge of a moved node, or
    /// of the old code that new code wraps (a hole with the whole range of its edit), stays
    /// outside, unless it is an inner statement of the move or the wrap or its anchor is in
    /// the node: the node is a whole element, and the list keeps the place before and after it. A hole of old text
    /// holds the edit only when both edits are in the same copy (`same`): an inner statement
    /// of a copy changes the copy, and a statement outside it changes the old item.
    fn hole(&self, edit: &Edit, (j, other): (usize, &Edit), same: bool) -> Option<(usize, u8, Home)> {
        let moved = Compose::moves(other);
        let export = matches!(other.parts.as_slice(), [Part::Export(..)]);
        let edge = |(start, end): (usize, usize)| {
            (moved || (start, end) == (other.start, other.end))
                && edit.start == edit.end
                && (edit.start == start || edit.start == end)
                && !self.inside(edit.stmt, other.stmt)
                && !(Compose::anchored_in(edit, (start, end))
                    && !(export && Compose::stays(edit))
                    && (moved || !Compose::anchored_on(edit, (start, end))))
        };
        // An edit never goes into a hole of its own inner statement that has its whole range
        // (a `wrap` of the whole moved code): the inner edit goes into the outer hole.
        let outer = |(start, end): (usize, usize)| (start, end) == (edit.start, edit.end) && self.inside(other.stmt, edit.stmt);
        other.parts.iter().enumerate().find_map(|(k, part)| match part {
            Part::Old(start, end) | Part::Export(start, end)
                if same && Compose::in_hole(edit, (*start, *end)) && !edge((*start, *end)) && !outer((*start, *end)) =>
            {
                Some((end - start, 1, Home::Hole(j, k)))
            }
            Part::Copy(start, end) if Compose::in_hole(edit, (*start, *end)) && self.inside(edit.stmt, other.stmt) => {
                Some((end - start, 1, Home::Hole(j, k)))
            }
            _ => None,
        })
    }

    /// The inner statements of a copy whose edit is not in the text that the copy repeats:
    /// such an edit would change the old item. The copy writes the name token, so an inner
    /// edit over the name has no home in the copy.
    fn outside_copy(edits: &[&Edit], homes: &[Home], copies: &[Option<usize>]) -> BTreeMap<usize, String> {
        (0..edits.len())
            .filter_map(|i| {
                let copy = copies[i]?;
                (!Compose::homed_in(edits, homes, i, copy)).then(|| {
                    (
                        edits[i].stmt,
                        format!(
                            "it is an inner statement of the copy (statement {copy}), but its site is not inside the copied text; the copy writes the name, so leave the name out of the site"
                        ),
                    )
                })
            })
            .collect()
    }

    /// True if edit `i` renders inside an edit of statement `stmt`, or goes away with code there.
    fn homed_in(edits: &[&Edit], homes: &[Home], i: usize, stmt: usize) -> bool {
        match homes[i] {
            Home::Top | Home::Export => false,
            Home::Hole(j, _) | Home::Gone(j) => edits[j].stmt == stmt || Compose::homed_in(edits, homes, j, stmt),
        }
    }

    /// The nearest outer statement of `stmt` that is a copy: the edits of its inner statements
    /// go to the text of the copy, so they never meet the edits of the old text.
    fn copy_of(&self, edit: &Edit, edits: &[&Edit]) -> Option<usize> {
        let export = matches!(edit.parts.as_slice(), [Part::Export(..)]);
        std::iter::successors(self.parents.get(&edit.stmt), |stmt| self.parents.get(stmt))
            .copied()
            .find(|stmt| {
                edits.iter().filter(|other| other.stmt == *stmt).any(|other| {
                    let mut copied = other.parts.iter().filter_map(|part| match part {
                        Part::Copy(lo, hi) => Some((*lo, *hi)),
                        _ => None,
                    });
                    // A move into a copy can take its source from another function. Its export
                    // belongs to the source there. The receiving edit still belongs to the copy.
                    copied.any(|(lo, hi)| !export || (lo <= edit.start && edit.end <= hi))
                })
            })
    }

    /// True if statement `inner` is an inner statement of `outer`, at any depth.
    fn inside(&self, inner: usize, outer: usize) -> bool {
        self.parents
            .get(&inner)
            .is_some_and(|parent| *parent == outer || self.inside(*parent, outer))
    }

    /// The range of edit `j` when it holds `edit`. A partial overlap is a conflict.
    fn container(edit: &Edit, (j, other): (usize, &Edit), conflicts: &mut BTreeMap<usize, BTreeSet<usize>>) -> Option<(usize, u8, Home)> {
        let point = edit.start == edit.end;
        let inside = if point {
            other.start < edit.start && edit.start < other.end
        } else {
            other.start <= edit.start && edit.end <= other.end && (other.start, other.end) != (edit.start, edit.end)
        };
        if inside {
            return Some((other.end - other.start, 0, Home::Gone(j)));
        }
        let overlap = !point && other.start < edit.end && edit.start < other.end;
        let outer = other.start >= edit.start && other.end <= edit.end && (other.start, other.end) != (edit.start, edit.end);
        if overlap && !outer {
            conflicts.entry(edit.stmt).or_default().insert(other.stmt);
            conflicts.entry(other.stmt).or_default().insert(edit.stmt);
        }
        None
    }

    /// The added items that take the name of an old item that keeps it: no edit of a
    /// different statement writes new text over the old name token or removes it (a `remove`
    /// of the old item, in the same scope or in a different one, frees the name).
    fn taken(edits: &[&Edit]) -> BTreeMap<usize, String> {
        let holds = |edit: &&Edit, (start, end): (usize, usize)| {
            (edit.parts.iter()).any(|part| matches!(part, Part::Old(a, b) | Part::Copy(a, b) | Part::Export(a, b) if *a <= start && end <= *b))
        };
        // An edit with no parts takes the old name away; the name stays when an edit carries it.
        let gone = |range: (usize, usize)| !edits.iter().any(|edit| holds(edit, range));
        let renamed = |stmt: usize, (start, end): (usize, usize)| {
            edits.iter().any(|edit| {
                let over = edit.stmt != stmt && edit.start <= start && end <= edit.end;
                over && if edit.parts.is_empty() {
                    gone((start, end))
                } else {
                    !holds(edit, (start, end))
                }
            })
        };
        edits
            .iter()
            .filter_map(|edit| {
                let (frees, message) = edit.origin.as_ref()?.taken.as_ref()?;
                (!frees.iter().all(|range| renamed(edit.stmt, *range))).then(|| (edit.stmt, message.clone()))
            })
            .collect()
    }

    fn in_hole(edit: &Edit, (start, end): (usize, usize)) -> bool {
        start <= edit.start && edit.end <= end
    }

    /// Two insertions at one point with one home conflict, unless both have an order and the
    /// orders differ: the nodes come out in the order of the new tree, and two statements with
    /// one order write the same text (two nodes from the new tree get a message of their own).
    fn points(edits: &[&Edit], homes: &[Home], conflicts: &mut BTreeMap<usize, BTreeSet<usize>>) {
        let points: Vec<(usize, &Edit)> = (0..edits.len())
            .filter(|i| homes[*i] != Home::Export && edits[*i].start == edits[*i].end)
            .map(|i| (i, edits[i]))
            .collect();
        let pairs = points.iter().enumerate().flat_map(|(k, a)| points[k + 1..].iter().map(move |b| (a, b)));
        pairs
            .filter(|((i, a), (j, b))| {
                a.stmt != b.stmt
                    && a.start == b.start
                    && homes[*i] == homes[*j]
                    && (a.order.is_none() || b.order.is_none() || (a.order == b.order && Compose::text_only(a) && Compose::text_only(b)))
            })
            .for_each(|((_, a), (_, b))| {
                conflicts.entry(a.stmt).or_default().insert(b.stmt);
                conflicts.entry(b.stmt).or_default().insert(a.stmt);
            });
    }

    /// True for an edit of text only that comes from no node of the new tree: a new comment.
    fn text_only(edit: &Edit) -> bool {
        edit.origin.is_none() && edit.parts.iter().all(|part| matches!(part, Part::Text(_)))
    }

    /// The old text of a byte range with the edits whose home is `home`.
    fn render(&self, edits: &[&Edit], homes: &[Home], (start, end): (usize, usize), home: Home) -> Rendered {
        let text = &self.old.tokens.text;
        let mut children: Vec<usize> = (0..edits.len()).filter(|i| homes[*i] == home).collect();
        children.sort_by_key(|i| (edits[*i].start, edits[*i].end, edits[*i].order, edits[*i].stmt));
        let carry = Compose::carry(edits, homes, home);
        let mut out = (String::new(), Vec::new(), Vec::new());
        let at = children.into_iter().fold(start, |at, i| {
            Compose::push_old(&text[at..edits[i].start.max(at)], Seg::old(at, carry), &mut out);
            self.render_edit(edits, homes, i, &mut out);
            edits[i].end.max(at)
        });
        Compose::push_old(&text[at..end], Seg::old(at, carry), &mut out);
        out
    }

    fn render_edit(&self, edits: &[&Edit], homes: &[Home], i: usize, out: &mut Rendered) {
        let edit = edits[i];
        let begin = out.0.len();
        let rendered: Vec<Rendered> = edit
            .parts
            .iter()
            .enumerate()
            .map(|(k, part)| match part {
                Part::Text(text) => (text.clone(), Vec::new(), vec![Seg::at(0, Src::Text(edit.stmt))]),
                Part::Old(start, end) | Part::Copy(start, end) if edit.first_part(k) == k => {
                    self.render(edits, homes, (*start, *end), Home::Hole(i, k))
                }
                Part::Old(start, end) | Part::Copy(start, end) => {
                    let first = Home::Hole(i, edit.first_part(k));
                    self.render(edits, &Compose::changes_only(edits, homes, first), (*start, *end), first)
                }
                Part::Export(..) | Part::CopyOut => (String::new(), Vec::new(), Vec::new()),
                Part::Import(stmt) => (
                    self.imports.get(stmt).cloned().unwrap_or_default(),
                    Vec::new(),
                    vec![Seg::at(0, Src::Import(*stmt))],
                ),
            })
            .collect();
        let in_comment = self.in_comment(edit) || self.in_element(edit);
        let is_blank = rendered.iter().all(|(text, _, _)| text.trim().is_empty());
        if is_blank && self.old.takes_sep((edit.start, edit.end)) {
            Compose::drop_sep(&mut out.0);
        }
        let has_text = rendered.iter().any(|(text, _, _)| !text.trim().is_empty()) && !in_comment;
        if has_text {
            let own_line = out.0.trim_end_matches(' ').ends_with('\n');
            let line = self.ends_in_comment(&out.0) || (self.starts_doc(&rendered) && !own_line);
            out.0.push_str(match line {
                _ if self.after_parted_doc(edit) => "\n\n",
                true => "\n",
                false => " ",
            });
        }
        for part in rendered {
            self.push(part, out, !in_comment);
        }
        if has_text {
            out.0.push(' ');
        }
        out.1.push((begin, out.0.len(), edit.stmt, i));
    }

    /// Writes a space in place of a `,` at the end of a text, so each byte after it keeps its place.
    fn drop_sep(text: &mut String) {
        let end = text.trim_end().len();
        if text[..end].ends_with(',') {
            text.replace_range(end - 1..end, " ");
        }
    }

    /// True if an insertion goes directly after a doc that an empty line parts from the next node: with
    /// no empty line after it, that doc would belong to the new text.
    fn after_parted_doc(&self, edit: &Edit) -> bool {
        let tokens = &self.old.tokens;
        let ends_here = |tok: &crate::lex::Tok| tok.class == crate::lex::Class::Doc && tok.end == edit.start;
        let gap = tokens.toks.iter().position(ends_here).filter(|_| edit.start == edit.end).map(|doc| {
            let next = tokens.toks.get(doc + 1).map_or(tokens.text.len(), |next| next.start);
            &tokens.text[edit.start..next]
        });
        gap.is_some_and(|gap| gap.matches('\n').count() > 1)
    }

    /// True if a new text starts with a comment that is a doc only on a line of its own.
    fn starts_doc(&self, rendered: &[Rendered]) -> bool {
        let first = rendered.iter().map(|(text, _, _)| text.trim_start()).find(|text| !text.is_empty());
        let lang = self.old.lang;
        lang.comments().docs == Docs::Plain && first.is_some_and(|text| lang.is_comment(text))
    }

    /// True if an edit lies inside one comment or doc comment, or strictly inside one string
    /// literal: its text goes in with no space around it.
    fn in_comment(&self, edit: &Edit) -> bool {
        let tokens = &self.old.tokens;
        let docs = tokens
            .toks
            .iter()
            .filter(|tok| tok.class == crate::lex::Class::Doc)
            .map(|tok| (tok.start, tok.end));
        let plain = tokens.comments.iter().map(|comment| (comment.start, comment.end));
        // An edit over a run of comment lines starts in one comment and ends in an other one.
        let spans: Vec<(usize, usize)> = docs.chain(plain).collect();
        let first = spans.iter().any(|(start, end)| *start <= edit.start && edit.start < *end);
        let last = spans.iter().any(|(start, end)| *start < edit.end && edit.end <= *end);
        // A `text` edit in a string literal lies strictly inside its token.
        let quoted = |tok: &crate::lex::Tok| tok.text.contains('"') || self.old.lang.is_lowered();
        let string =
            (tokens.toks.iter()).any(|tok| tok.class == crate::lex::Class::Word && tok.start < edit.start && edit.end < tok.end && quoted(tok));
        edit.start < edit.end && ((first && last) || string || self.in_template(edit))
    }

    /// True if an edit lies in the text of a string with values, between two of its values: the
    /// text is a token with no quote of its own, so the edit can start or end with it.
    fn in_template(&self, edit: &Edit) -> bool {
        let toks = &self.old.tokens.toks;
        let at = toks.partition_point(|tok| tok.end <= edit.start);
        let holds = toks.get(at).is_some_and(|tok| tok.start <= edit.start && edit.end <= tok.end);
        let covering = holds.then(|| self.old.covering(at, at + 1));
        covering
            .and_then(semilla_syntax::rs::NodeOrToken::into_token)
            .is_some_and(|text| text.kind() == SyntaxKind::STRING && text.parent().is_some_and(|node| node.kind() == TEMPLATE))
    }

    /// True if an edit is between the children of a JSX element, or changes the text of one: a
    /// space there is text that the page shows, so the edit writes none of its own.
    fn in_element(&self, edit: &Edit) -> bool {
        if !self.old.lang.is_lowered() {
            return false;
        }
        let size = |at: usize| semilla_syntax::rs::TextSize::new(Source::size(at));
        let end = self.old.tokens.text.len();
        let around = semilla_syntax::rs::TextRange::new(size(edit.start.saturating_sub(1)), size((edit.end + 1).min(end)));
        let covering = self.old.root.covering_element(around);
        let own = semilla_syntax::rs::TextRange::new(size(edit.start), size(edit.end));
        let children = |node: &semilla_syntax::rs::SyntaxNode| node.children().filter(|child| child.kind() == SyntaxKind::ARRAY_EXPR);
        covering
            .ancestors()
            .take_while(|node| [SyntaxKind::ARRAY_EXPR, ELEMENT].contains(&node.kind()))
            .filter(|node| node.kind() == ELEMENT)
            .any(|element| children(&element).any(|list| list.text_range().contains_range(own)))
    }

    /// The homes for a later use of a hole that NEW uses again: the use gets the changed text of
    /// the hole, so each edit that changes code of the hole renders there again. An insertion at
    /// an edge of the hole changes no code of it: it is a place next to the hole, so it renders
    /// only at the first use.
    fn changes_only(edits: &[&Edit], homes: &[Home], first: Home) -> Vec<Home> {
        let Home::Hole(j, k) = first else {
            return homes.to_vec();
        };
        let range = match edits[j].parts[k] {
            Part::Old(start, end) | Part::Copy(start, end) => (start, end),
            Part::Text(_) | Part::Export(..) | Part::Import(_) | Part::CopyOut => (0, 0),
        };
        let edge = |edit: &Edit| edit.start == edit.end && (edit.start == range.0 || edit.start == range.1);
        homes
            .iter()
            .zip(edits)
            .map(|(home, edit)| if *home == first && edge(edit) { Home::Top } else { *home })
            .collect()
    }

    /// Appends a piece of old text and its trace.
    fn push_old(text: &str, seg: Seg, (out, _, segs): &mut Rendered) {
        segs.push(seg.shift(out.len()));
        out.push_str(text);
    }

    /// Appends a rendered part, and an empty line after a part that ends in a line comment
    /// (`close`): the comment at the end of the last line of a node never joins a comment
    /// below it into one unit. An edit inside a comment keeps the line end of that comment,
    /// so it adds none.
    fn push(&self, (text, inner, segs): Rendered, (out, spans, all): &mut Rendered, close: bool) {
        let base = out.len();
        out.push_str(&text);
        spans.extend(inner.into_iter().map(|(start, end, stmt, i)| (start + base, end + base, stmt, i)));
        all.extend(segs.into_iter().map(|seg| seg.shift(base)));
        if close && self.ends_in_comment(&text) {
            out.push_str("\n\n");
        }
    }

    /// True if the last line of a text holds the start of a line comment (`//`, `#`), so a token
    /// after it on that line would be in a comment.
    fn ends_in_comment(&self, text: &str) -> bool {
        text.rsplit('\n').next().is_some_and(|line| line.contains(self.old.lang.comments().line))
    }

    /// The statements whose edit holds a parse error of the result, when the new file parses.
    /// The smallest edit that holds the error is false (else the smallest that starts there);
    /// the message names each other statement whose edit meets at that place (it holds the
    /// error, or starts there up to spaces). An error in the text of an import blames the
    /// smallest edit of that text that holds it, when there is one: the statement whose text
    /// makes the error, not the statement that takes the text in. When that statement is false
    /// already, the import is from a round before, and the next round judges the new text.
    fn broken(&self, (text, spans, segs): (&str, &[Span], &[Seg]), fails: &BTreeMap<usize, String>) -> BTreeMap<usize, String> {
        if !self.new_parses {
            return BTreeMap::new();
        }
        let result = Source::parse(text, self.old.lang);
        let errors = result.errors.iter().zip(&result.offsets);
        errors
            .filter_map(|((line, message), offset)| {
                let reach = |end: usize| end + text[end..].len() - text[end..].trim_start().len();
                let shown = text
                    .lines()
                    .nth(line.saturating_sub(1))
                    .map_or_else(String::new, |at| crate::lex::Tokens::cut(marks::strip(at).trim()));
                let what = format!("its result does not parse at result line {line}: {message}; the result line is `{shown}`");
                if let Some(stmt) = self.imported(segs, *offset) {
                    return (!self.dead(stmt, fails)).then_some((stmt, what));
                }
                let next = reach(*offset);
                let holds = |(start, end, _, _): &&Span| *start <= *offset && *offset <= reach(*end);
                let meets: Vec<&Span> = spans.iter().filter(|span| holds(span) || reach(span.0) == next).collect();
                let size = |(start, end, _, _): &&&Span| end - start;
                let span = *meets
                    .iter()
                    .filter(|span| holds(span))
                    .min_by_key(size)
                    .or_else(|| meets.iter().min_by_key(size))?;
                let others: BTreeSet<String> = meets
                    .iter()
                    .filter(|other| other.2 != span.2)
                    .map(|other| format!("statement {}", other.2))
                    .collect();
                let with = if others.is_empty() {
                    String::new()
                } else {
                    format!("; the edits of {} meet there too", others.into_iter().collect::<Vec<_>>().join(", "))
                };
                Some((span.2, format!("{what}{with}")))
            })
            .collect()
    }

    /// The statement of the smallest edit inside an imported text that holds the result byte
    /// `offset`, up to the spaces after it.
    fn imported(&self, segs: &[Seg], offset: usize) -> Option<usize> {
        let at = segs.partition_point(|seg| seg.at <= offset).checked_sub(1)?;
        let Src::Import(stmt) = segs[at].src else { return None };
        let inside = offset - segs[at].at;
        let text = self.imports.get(&stmt)?;
        let reach = |end: usize| end + text.get(end..).map_or(0, |rest| rest.len() - rest.trim_start().len());
        self.blames
            .get(&stmt)?
            .iter()
            .filter(|(start, end, _)| *start <= inside && inside <= reach(*end))
            .min_by_key(|(start, end, _)| end - start)
            .map(|(_, _, owner)| *owner)
    }
}
