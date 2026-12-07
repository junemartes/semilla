//! The lines of the review view by one definition, from the token map alone (see "The lines of
//! the view" in `README.md`).
//!
//! - A UNIT is a token (the characters of one joined operator are one unit), or a comment unit.
//!   Each new unit is kept (from an old unit at its place), carried by a `move` or a `copy`,
//!   made by a statement, or a trailing `,` with no source. Each old unit is kept, carried,
//!   or removed by a statement. Two units that the local diff of a statement pairs (they have
//!   equal text at its place, see [`Context`]) are kept too.
//! - THE SAME LINE: an old line and a new line whose counted units are each kept, in order, from
//!   one to the other in one file (one path, or a moved file), and whose texts are equal (white
//!   space at the start and the end aside).
//!   The pairs form one chain in the order of the two files; a pair out of the chain is no pair.
//!   An empty line between two such pairs is the same line in order with an empty line of the
//!   other side, from each end of the run. In each region between two same lines, the other
//!   lines with equal texts on the two sides in one longest common run are the same line too.
//! - MOVED CODE: a new line whose units are each carried by one statement from one old line, with
//!   an equal text. A copy keeps its old line.
//! - A GROUP: the other lines with a unit; two lines are in one group when a unit of the one is
//!   kept, carried, or paired in a unit of the other, when one unit is on both lines, or when
//!   the lines of their groups on one side of a file interleave. An empty
//!   line that is not the same line joins the group of the line before it on its side, else the
//!   group of the line after it, else it is a group of its own.
//! - THE OWNERS of a group: the statements that remove or make a unit of it, or carry a unit to
//!   or from a line that is not moved code. A group with no owner is layout.
//! - THE MARKS of a group with old and new lines: the units that are not in the longest chain of
//!   kept pairs of equal text inside the group, in the order of the two sides. A group of one
//!   side has none.

use std::collections::{BTreeMap, BTreeSet};

use crate::holes::Context;
use crate::lex::Tokens;
use crate::pairs::Pairs;
use crate::trace::{Carry, Prov};

/// A line of a side: the file and the number from 1.
pub(crate) type FileLine = (String, usize);

/// A line of a side by file number: true for the old side, the file, the line.
type LineKey = (bool, usize, usize);

/// The start and the text of each line of one file of a side.
type Rows<'t> = ((bool, usize), Vec<(usize, &'t str)>);

/// An old line and a new line, each as a file number and a line.
type LinePair = ((usize, usize), (usize, usize));

/// What happens to a unit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fate {
    /// Kept at its place (or paired by a local diff): the unit of the other side.
    Kept(usize),
    /// Carried by statement `1` (a move when `2` is true) to or from unit `0`.
    Carried(usize, usize, bool),
    /// Removed or made by a statement (0 when no statement is known).
    Changed(usize),
    /// A trailing `,` with no source, or an old one with no image: it does not count.
    Free,
}

/// One unit of a side.
#[derive(Clone, Debug)]
struct Unit {
    old: bool,
    file: usize,
    start: usize,
    end: usize,
    first: usize,
    last: usize,
    fate: Fate,
    /// The statements of the parts of the unit that statements change only in part.
    parts: Vec<usize>,
}

/// One group of the view.
#[derive(Clone, Debug, Default)]
pub(crate) struct Group {
    pub(crate) old: Vec<FileLine>,
    pub(crate) new: Vec<FileLine>,
    /// The owners in the order of the statement numbers.
    pub(crate) owners: Vec<usize>,
    /// The marked byte ranges of each line, in the text of the line; true for an old line.
    pub(crate) marks: BTreeMap<(bool, FileLine), Vec<(usize, usize)>>,
}

/// A run of moved or copied code: the statement, true for a move, the old and the new lines.
#[derive(Clone, Debug)]
pub(crate) struct MovedRun {
    pub(crate) stmt: usize,
    pub(crate) is_move: bool,
    pub(crate) old: Vec<FileLine>,
    pub(crate) new: Vec<FileLine>,
}

/// The lines of the view: the groups, the moved runs, and the same lines.
#[derive(Default)]
pub(crate) struct Groups {
    pub(crate) list: Vec<Group>,
    pub(crate) moved: Vec<MovedRun>,
    /// The new line of each old line that is the same line.
    pub(crate) same: BTreeMap<FileLine, FileLine>,
    /// The new lines that are the same line as an old line.
    pub(crate) same_new: BTreeSet<FileLine>,
}

/// The builder of the groups.
struct Build<'a> {
    pairs: &'a Pairs,
    files: Vec<String>,
    units: Vec<Unit>,
    /// The unit of each token and each comment unit, by side, file, and kind (true for a
    /// comment unit).
    index: BTreeMap<(bool, String, bool), Vec<usize>>,
    /// The units on each line of each side and file.
    lines: BTreeMap<(bool, usize, usize), Vec<usize>>,
    /// The other line of each same line, by side.
    same: BTreeMap<(bool, usize, usize), (usize, usize)>,
    /// The moved line of each moved line, by side, with its run key.
    moved: BTreeMap<(bool, usize, usize), (usize, usize, usize)>,
    /// The start and the text of each line of each file of a side.
    rows: BTreeMap<(bool, usize), Vec<(usize, &'a str)>>,
}

impl Groups {
    /// The groups of the token map of `pairs` with the context `context`.
    pub(crate) fn of(pairs: &Pairs, context: &Context) -> Groups {
        let mut build = Build {
            pairs,
            files: pairs
                .map
                .old
                .keys()
                .chain(pairs.map.new.keys())
                .cloned()
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect(),
            units: Vec::new(),
            index: BTreeMap::new(),
            lines: BTreeMap::new(),
            same: BTreeMap::new(),
            moved: BTreeMap::new(),
            rows: BTreeMap::new(),
        };
        build.rows();
        build.units();
        build.links(context);
        build.place_lines();
        build.same_lines();
        build.moved_lines();
        build.blank_pairs();
        build.result()
    }
}

impl Build<'_> {
    fn file_id(&self, file: &str) -> usize {
        self.files.partition_point(|f| f.as_str() < file)
    }

    fn tokens(&self, old: bool, file: usize) -> &Tokens {
        let map = if old { &self.pairs.map.old } else { &self.pairs.map.new };
        &map[&self.files[file]].tokens
    }

    /// The units of each Rust file of the two sides.
    fn units(&mut self) {
        let sides: Vec<(bool, String)> = (self.pairs.map.old.keys().map(|f| (true, f.clone())))
            .chain(self.pairs.map.new.keys().map(|f| (false, f.clone())))
            .collect();
        for (old, file) in sides {
            self.side_units(old, &file);
        }
    }

    /// The units of one file of a side: the tokens with each joined operator as one unit, then
    /// the comment units.
    fn side_units(&mut self, old: bool, file: &str) {
        let id = self.file_id(file);
        let tokens = self.tokens(old, id);
        let fresh = |start: usize, end: usize| Unit {
            old,
            file: id,
            start,
            end,
            first: tokens.line(start),
            last: tokens.line(end.max(start + 1) - 1),
            fate: Fate::Free,
            parts: Vec::new(),
        };
        let base = self.units.len();
        let (mut toks, mut units): (Vec<usize>, Vec<Unit>) = (Vec::new(), Vec::new());
        tokens.toks.iter().enumerate().for_each(|(k, tok)| {
            let joins = k > 0 && tokens.toks[k - 1].joined && tokens.toks[k - 1].end == tok.start;
            match units.last_mut() {
                Some(last) if joins => *last = fresh(last.start, tok.end),
                _ => units.push(fresh(tok.start, tok.end)),
            }
            toks.push(base + units.len() - 1);
        });
        let comments: Vec<usize> = (0..tokens.comment_units().len()).map(|k| base + units.len() + k).collect();
        units.extend(tokens.comment_units().into_iter().map(|(start, end)| fresh(start, end)));
        self.units.extend(units);
        self.index.insert((old, file.to_string(), false), toks);
        self.index.insert((old, file.to_string(), true), comments);
    }

    fn unit_of(&self, (old, file, comment): (bool, &str, bool), k: usize) -> Option<usize> {
        self.index.get(&(old, file.to_string(), comment))?.get(k).copied()
    }

    /// The fate of each unit, from the sources of the new units, the removed old units, the
    /// pairs of the local diffs, and the parts.
    fn links(&mut self, context: &Context) {
        let map = &self.pairs.map;
        let removed = map.deleters.iter().flat_map(|(file, (toks, comments))| {
            let toks = toks.iter().enumerate().map(move |(k, stmt)| ((true, file.as_str(), false), k, *stmt));
            toks.chain(comments.iter().enumerate().map(move |(k, stmt)| ((true, file.as_str(), true), k, *stmt)))
        });
        let removed: Vec<(usize, usize)> = removed.filter_map(|(key, k, stmt)| Some((self.unit_of(key, k)?, stmt?))).collect();
        for (unit, stmt) in removed {
            self.units[unit].fate = Fate::Changed(stmt);
        }
        let new = map.toks.iter().flat_map(|(file, (toks, comments))| {
            let free = map.free.get(file);
            let toks = toks.iter().enumerate().map(move |(k, prov)| {
                let prov = match prov {
                    Prov::Free => free.and_then(|free| free.kept.get(&k)).unwrap_or(prov),
                    _ => prov,
                };
                ((false, file.as_str(), false), k, prov)
            });
            toks.chain(comments.iter().enumerate().map(move |(k, prov)| ((false, file.as_str(), true), k, prov)))
        });
        let new: Vec<(usize, Prov, Option<usize>)> = new
            .filter_map(|(key, k, prov)| {
                let source = match prov {
                    Prov::Old { file, index, .. } => self.unit_of((true, file, key.2), *index),
                    _ => None,
                };
                Some((self.unit_of(key, k)?, prov.clone(), source))
            })
            .collect();
        for (unit, prov, source) in new {
            self.link(unit, &prov, source);
        }
        let paired: Vec<(usize, usize)> = context
            .links
            .iter()
            .filter_map(|((of, oi), (nf, ni))| Some((self.unit_of((true, of, false), *oi)?, self.unit_of((false, nf, false), *ni)?)))
            .filter(|(o, n)| matches!(self.units[*o].fate, Fate::Changed(_)) && matches!(self.units[*n].fate, Fate::Changed(_)))
            .collect();
        for pair in paired {
            self.keep(pair);
        }
        self.parts();
    }

    /// Keeps an old unit and a new unit as a pair.
    fn keep(&mut self, (o, n): (usize, usize)) {
        self.units[o].fate = Fate::Kept(n);
        self.units[n].fate = Fate::Kept(o);
    }

    /// The fate of one new unit and of its source.
    fn link(&mut self, unit: usize, prov: &Prov, source: Option<usize>) {
        let fate = match (prov, source) {
            (Prov::Old { carry: Carry::None, .. }, Some(source)) => Fate::Kept(source),
            (
                Prov::Old {
                    carry: Carry::Move(stmt), ..
                },
                Some(source),
            ) => Fate::Carried(source, *stmt, true),
            (
                Prov::Old {
                    carry: Carry::Copy(stmt), ..
                },
                Some(source),
            ) => Fate::Carried(source, *stmt, false),
            (Prov::Made(stmt), _) => Fate::Changed(*stmt),
            _ => Fate::Free,
        };
        self.units[unit].fate = fate;
        let back = match fate {
            Fate::Kept(source) => Some((source, Fate::Kept(unit))),
            Fate::Carried(source, stmt, true) => Some((source, Fate::Carried(unit, stmt, true))),
            _ => None,
        };
        if let Some((source, fate)) = back {
            self.units[source].fate = fate;
        }
    }

    /// The statements of the parts of each unit that statements change only in part.
    fn parts(&mut self) {
        let parts: Vec<(usize, usize)> = self
            .pairs
            .map
            .parts
            .iter()
            .flat_map(|((old, file), parts)| parts.iter().map(move |part| (*old, file, *part)))
            .filter_map(|(old, file, (start, _, stmt))| Some((self.unit_at(old, file, start)?, stmt)))
            .collect();
        for (unit, stmt) in parts {
            self.units[unit].parts.push(stmt);
        }
    }

    /// The unit that holds byte `at` of a file of a side.
    fn unit_at(&self, old: bool, file: &str, at: usize) -> Option<usize> {
        let id = self.file_id(file);
        let all = self
            .index
            .get(&(old, file.to_string(), false))?
            .iter()
            .chain(self.index.get(&(old, file.to_string(), true))?);
        all.copied()
            .find(|u| self.units[*u].file == id && self.units[*u].start <= at && at < self.units[*u].end)
    }

    /// The units on each line.
    fn place_lines(&mut self) {
        let mut lines: BTreeMap<(bool, usize, usize), Vec<usize>> = BTreeMap::new();
        self.units.iter().enumerate().for_each(|(k, unit)| {
            (unit.first..=unit.last).for_each(|line| lines.entry((unit.old, unit.file, line)).or_default().push(k));
        });
        for units in lines.values_mut() {
            units.sort_by_key(|u| self.units[*u].start);
        }
        self.lines = lines;
    }

    /// The text of a line of a side with no white space at the start and the end.
    fn text(&self, old: bool, file: usize, line: usize) -> &str {
        self.row(old, file, line).map_or("", |(_, text)| text.trim())
    }

    /// The start and the text of a line (from 1) of a file of a side.
    fn row(&self, old: bool, file: usize, line: usize) -> Option<(usize, &str)> {
        self.rows.get(&(old, file))?.get(line.checked_sub(1)?).copied()
    }

    /// The start and the text of each line of each file.
    fn rows(&mut self) {
        let pairs = self.pairs;
        let sides = [(true, &pairs.map.old), (false, &pairs.map.new)];
        let all = sides
            .into_iter()
            .flat_map(|(old, map)| map.iter().map(move |(file, src)| (old, file, src.tokens.text.as_str())));
        let rows: Vec<Rows<'_>> = all
            .map(|(old, file, text)| {
                let starts = text.split_inclusive('\n').scan(0, |at, line| {
                    let start = *at;
                    *at += line.len();
                    Some((start, line.trim_end_matches(['\n', '\r'])))
                });
                ((old, self.file_id(file)), starts.collect())
            })
            .collect();
        self.rows.extend(rows);
    }

    /// The counted units of a line: each unit with a different fate than `Free`.
    fn counted(&self, key: &(bool, usize, usize)) -> Vec<usize> {
        let units = self.lines.get(key).into_iter().flatten();
        units.copied().filter(|u| self.units[*u].fate != Fate::Free).collect()
    }

    /// The new line that is the same line as old line `key`, if one is.
    fn same_candidate(&self, key: &(bool, usize, usize)) -> Option<(usize, usize)> {
        let olds = self.counted(key);
        let first = olds.first()?;
        let Fate::Kept(target) = self.units[*first].fate else {
            return None;
        };
        let unit = &self.units[target];
        let line = unit.first + (key.2 - self.units[*first].first);
        let news = self.counted(&(false, unit.file, line));
        let kept = olds.len() == news.len() && olds.iter().zip(&news).all(|(o, n)| self.units[*o].fate == Fate::Kept(*n));
        (kept
            && self.one_file(key.1, unit.file)
            && self.units[*first].parts.is_empty()
            && self.text(true, key.1, key.2) == self.text(false, unit.file, line))
        .then_some((unit.file, line))
    }

    /// True when an old file and a new file are one file: one path, or a path of the old tree
    /// only and a path of the new tree only (a moved file). A line that keeps its tokens in a
    /// different file is no same line.
    fn one_file(&self, old: usize, new: usize) -> bool {
        let (olds, news) = (&self.pairs.map.old, &self.pairs.map.new);
        old == new || (!news.contains_key(&self.files[old]) && !olds.contains_key(&self.files[new]))
    }

    /// The same lines: the candidates in one chain of the order of the two files.
    fn same_lines(&mut self) {
        let olds: Vec<(bool, usize, usize)> = self.lines.keys().filter(|key| key.0).copied().collect();
        let candidates: Vec<((usize, usize), (usize, usize))> =
            olds.iter().filter_map(|key| Some(((key.1, key.2), self.same_candidate(key)?))).collect();
        let by_files = candidates
            .into_iter()
            .fold(BTreeMap::new(), |mut map: BTreeMap<(usize, usize), Vec<_>>, pair| {
                map.entry((pair.0.0, pair.1.0)).or_default().push(pair);
                map
            });
        let chains: Vec<_> = by_files.values().flat_map(|pairs| Chain::longest(pairs)).collect();
        for pair in chains {
            self.pair_same(pair);
        }
    }

    fn pair_same(&mut self, ((of, ol), (nf, nl)): ((usize, usize), (usize, usize))) {
        self.same.insert((true, of, ol), (nf, nl));
        self.same.insert((false, nf, nl), (of, ol));
    }

    /// The moved lines: a new line whose units are each carried by one statement from one old
    /// line with an equal text.
    fn moved_lines(&mut self) {
        let news: Vec<(bool, usize, usize)> = self.lines.keys().filter(|key| !key.0 && !self.same.contains_key(key)).copied().collect();
        let moved: Vec<(LinePair, usize)> = news.iter().filter_map(|key| self.moved_candidate(key)).collect();
        let move_stmts: BTreeSet<usize> = self
            .units
            .iter()
            .filter_map(|u| match u.fate {
                Fate::Carried(_, stmt, true) => Some(stmt),
                _ => None,
            })
            .collect();
        self.moved
            .extend(moved.iter().map(|(((nf, nl), (of, ol)), stmt)| ((false, *nf, *nl), (*stmt, *of, *ol))));
        // A copy keeps its old line: only a move takes it out of the old side.
        let taken = moved.iter().filter(|(_, stmt)| move_stmts.contains(stmt));
        self.moved
            .extend(taken.map(|(((nf, nl), (of, ol)), stmt)| ((true, *of, *ol), (*stmt, *nf, *nl))));
    }

    fn moved_candidate(&self, key: &(bool, usize, usize)) -> Option<(LinePair, usize)> {
        let news = self.counted(key);
        let Fate::Carried(source, stmt, _) = self.units[*news.first()?].fate else {
            return None;
        };
        let unit = &self.units[source];
        let line = unit.first + (key.2 - self.units[news[0]].first);
        let olds = self.counted(&(true, unit.file, line));
        let carried = |n: &usize, o: &usize| matches!(self.units[*n].fate, Fate::Carried(s, m, _) if s == *o && m == stmt);
        let all = olds.len() == news.len() && news.iter().zip(&olds).all(|(n, o)| carried(n, o));
        (all && self.text(true, unit.file, line) == self.text(false, key.1, key.2)).then_some((((key.1, key.2), (unit.file, line)), stmt))
    }

    /// The empty lines between two same lines that are the same line, in order from each end
    /// of the run.
    fn blank_pairs(&mut self) {
        let anchors: Vec<((usize, usize), (usize, usize))> = self
            .same
            .iter()
            .filter(|(key, _)| key.0)
            .map(|(key, new)| ((key.1, key.2), *new))
            .collect();
        let pairs: Vec<((usize, usize), (usize, usize))> = anchors.windows(2).flat_map(|w| self.blanks_between(w[0], w[1])).collect();
        for pair in pairs {
            self.pair_same(pair);
        }
    }

    /// The pairs of empty lines between two same pairs of one old file and one new file.
    fn blanks_between(
        &self,
        ((of, a), (nf, b)): ((usize, usize), (usize, usize)),
        ((of2, c), (nf2, d)): ((usize, usize), (usize, usize)),
    ) -> Vec<((usize, usize), (usize, usize))> {
        if of != of2 || nf != nf2 || c <= a || d <= b {
            return Vec::new();
        }
        let blank = |old: bool, file: usize, line: usize| !self.lines.contains_key(&(old, file, line)) && self.text(old, file, line).is_empty();
        let head = (1..(c - a).min(d - b))
            .take_while(|k| blank(true, of, a + k) && blank(false, nf, b + k))
            .count();
        let tail = (1..(c - a - head).min(d - b - head))
            .take_while(|k| blank(true, of, c - k) && blank(false, nf, d - k))
            .count();
        let front = (1..=head).map(|k| ((of, a + k), (nf, b + k)));
        front.chain((1..=tail).map(|k| ((of, c - k), (nf, d - k)))).collect()
    }
}

/// The run of ranges of a side and file in the scan of `Sets::interleave` (the side and file,
/// the end, and the first set), and the joins.
type Interleave = (Option<((bool, usize), usize, usize)>, Vec<(usize, usize)>);

/// The parent of each line in the sets of lines of the groups.
struct Sets {
    parent: Vec<usize>,
}

impl Sets {
    fn find(&mut self, k: usize) -> usize {
        let root = std::iter::successors(Some(k), |at| Some(self.parent[*at]).filter(|p| p != at))
            .last()
            .unwrap_or(k);
        self.parent[k] = root;
        root
    }

    fn join(&mut self, a: usize, b: usize) {
        let (a, b) = (self.find(a), self.find(b));
        self.parent[a] = b;
    }

    /// Joins the sets whose lines of one side and file interleave: the range of the first
    /// and the last line of each set on each side and file, in order, joins each range that
    /// starts before the end of the ranges before it.
    fn interleave(&mut self, keys: &[(bool, usize, usize)]) {
        let ranges = (0..keys.len()).fold(BTreeMap::new(), |mut map: BTreeMap<(bool, usize, usize), (usize, usize, usize)>, k| {
            let (old, file, line) = keys[k];
            let root = self.find(k);
            let range = map.entry((old, file, root)).or_insert((line, line, k));
            (range.0, range.1) = (range.0.min(line), range.1.max(line));
            map
        });
        let mut list: Vec<((bool, usize), usize, usize, usize)> =
            ranges.into_iter().map(|((old, file, _), (lo, hi, k))| ((old, file), lo, hi, k)).collect();
        list.sort_unstable();
        let start: Interleave = (None, Vec::new());
        let (_, joins) = list.into_iter().fold(start, |(run, mut joins), (side, lo, hi, k)| match run {
            Some((at, end, first)) if at == side && lo < end => {
                joins.push((first, k));
                (Some((at, end.max(hi), first)), joins)
            }
            _ => (Some((side, hi, k)), joins),
        });
        for (a, b) in joins {
            self.join(a, b);
        }
    }
}

impl Build<'_> {
    /// The count of lines of a file of a side.
    fn line_count(&self, old: bool, file: usize) -> usize {
        self.rows.get(&(old, file)).map_or(0, Vec::len)
    }

    /// The lines of the groups: each line of a side that is not the same line and not moved
    /// code, with a unit or empty.
    fn group_lines(&self) -> Vec<(bool, usize, usize)> {
        let sides = self.files.iter().enumerate().flat_map(|(file, _)| [(true, file), (false, file)]);
        let all = sides.flat_map(|(old, file)| (1..=self.line_count(old, file)).map(move |line| (old, file, line)));
        all.filter(|key| !self.same.contains_key(key) && !self.moved.contains_key(key))
            .filter(|key| self.lines.contains_key(key) || self.text(key.0, key.1, key.2).is_empty())
            .collect()
    }

    /// The groups, the moved runs, and the same lines.
    fn result(&mut self) -> Groups {
        let anchors: BTreeMap<(bool, usize), Vec<usize>> = self.same.iter().filter(|(key, (other, _))| key.1 == *other).fold(
            BTreeMap::new(),
            |mut map: BTreeMap<(bool, usize), Vec<usize>>, (key, _)| {
                map.entry((key.0, key.1)).or_default().push(key.2);
                map
            },
        );
        let regions = self
            .group_lines()
            .into_iter()
            .fold(BTreeMap::new(), |mut map: BTreeMap<(usize, usize), Vec<_>>, key| {
                map.entry((key.1, Build::region(&anchors, &key))).or_default().push(key);
                map
            });
        let equal: Vec<_> = regions.values().flat_map(|members| self.equal_pairs(members)).collect();
        for pair in equal {
            self.pair_same(pair);
        }
        let groups = self.components().iter().map(|members| self.group(members)).collect();
        let named = |(file, line): &(usize, usize)| (self.files[*file].clone(), *line);
        let same: BTreeMap<FileLine, FileLine> = self
            .same
            .iter()
            .filter(|(key, _)| key.0)
            .map(|(key, new)| (named(&(key.1, key.2)), named(new)))
            .collect();
        Groups {
            list: groups,
            moved: self.runs(),
            same_new: same.values().cloned().collect(),
            same,
        }
    }

    /// The region of a line: the count of the same lines `anchors` (in order, by side and file,
    /// with their other line in the same file) before it in its file.
    fn region(anchors: &BTreeMap<(bool, usize), Vec<usize>>, (old, file, line): &(bool, usize, usize)) -> usize {
        anchors.get(&(*old, *file)).map_or(0, |lines| lines.partition_point(|at| at < line))
    }

    /// The lines of a region with equal texts (white space aside) on its two sides, in one
    /// longest common run: they are the same line (a plain diff keeps them).
    fn equal_pairs(&self, members: &[(bool, usize, usize)]) -> Vec<((usize, usize), (usize, usize))> {
        let (old, new): (Vec<_>, Vec<_>) = members.iter().partition(|key| key.0);
        let texts = |lines: &[&(bool, usize, usize)]| lines.iter().map(|(o, f, l)| self.text(*o, *f, *l)).collect::<Vec<&str>>();
        let pairs = crate::stmttokens::Align::pairs(&texts(&old), &texts(&new));
        pairs.into_iter().map(|(o, n)| ((old[o].1, old[o].2), (new[n].1, new[n].2))).collect()
    }

    /// The lines of each group: the lines that units join, an empty line with the line next to
    /// it, and the groups whose lines of one side and file interleave.
    fn components(&self) -> Vec<Vec<(bool, usize, usize)>> {
        let keys = self.group_lines();
        let at: BTreeMap<(bool, usize, usize), usize> = keys.iter().enumerate().map(|(k, key)| (*key, k)).collect();
        let mut sets = Sets {
            parent: (0..keys.len()).collect(),
        };
        let edges = self.units.iter().flat_map(|unit| self.edges(unit, &at));
        let edges: Vec<(usize, usize)> = edges.collect();
        for (a, b) in edges {
            sets.join(a, b);
        }
        let blanks = keys.iter().enumerate().filter(|(_, key)| !self.lines.contains_key(key));
        let joins: Vec<(usize, usize)> = blanks
            .filter_map(|(k, (old, file, line))| {
                let before = line.checked_sub(1).and_then(|l| at.get(&(*old, *file, l)));
                Some((k, *before.or_else(|| at.get(&(*old, *file, line + 1)))?))
            })
            .collect();
        for (a, b) in joins {
            sets.join(a, b);
        }
        sets.interleave(&keys);
        sets.interleave(&keys);
        let parts = (0..keys.len()).fold(BTreeMap::new(), |mut map: BTreeMap<usize, Vec<usize>>, k| {
            map.entry(sets.find(k)).or_default().push(k);
            map
        });
        parts.values().map(|members| members.iter().map(|k| keys[*k]).collect()).collect()
    }

    /// The pairs of group lines that a unit joins: its lines, and the line of the unit that
    /// it is kept in or carried to.
    fn edges(&self, unit: &Unit, at: &BTreeMap<(bool, usize, usize), usize>) -> Vec<(usize, usize)> {
        let line = |old: bool, file: usize, line: usize| at.get(&(old, file, line)).copied();
        let own = (unit.first + 1..=unit.last).filter_map(|l| Some((line(unit.old, unit.file, unit.first)?, line(unit.old, unit.file, l)?)));
        let other = match unit.fate {
            Fate::Kept(o) | Fate::Carried(o, _, _) => Some(o),
            _ => None,
        };
        let cross = other.and_then(|o| {
            Some((
                line(unit.old, unit.file, unit.first)?,
                line(!unit.old, self.units[o].file, self.units[o].first)?,
            ))
        });
        own.chain(cross).collect()
    }

    /// One group of lines.
    fn group(&self, members: &[(bool, usize, usize)]) -> Group {
        let named = |(_, file, line): &(bool, usize, usize)| (self.files[*file].clone(), *line);
        let units: BTreeSet<usize> = members
            .iter()
            .flat_map(|key| self.lines.get(key).into_iter().flatten().copied())
            .collect();
        let owners: BTreeSet<usize> = units.iter().flat_map(|u| self.owners(*u)).filter(|stmt| *stmt != 0).collect();
        let (old, new): (Vec<_>, Vec<_>) = members.iter().partition(|key| key.0);
        let marks = if old.is_empty() || new.is_empty() {
            BTreeMap::new()
        } else {
            self.marks(&units, members)
        };
        Group {
            old: old.iter().map(named).collect(),
            new: new.iter().map(named).collect(),
            owners: owners.into_iter().collect(),
            marks,
        }
    }

    /// The statements that change a unit: the statement that removes or makes it, the
    /// statement that carries it, the statements of its parts, and for a trailing `,` with no
    /// source the statement of the next made unit of its file.
    fn owners(&self, u: usize) -> Vec<usize> {
        let unit = &self.units[u];
        let own = match unit.fate {
            Fate::Changed(stmt) | Fate::Carried(_, stmt, _) => vec![stmt],
            Fate::Free if !unit.old => self.units[u + 1..]
                .iter()
                .take_while(|next| next.file == unit.file && !next.old)
                .find_map(|next| match next.fate {
                    Fate::Changed(stmt) => Some(stmt),
                    _ => None,
                })
                .into_iter()
                .collect(),
            _ => Vec::new(),
        };
        own.into_iter().chain(unit.parts.iter().copied()).collect()
    }

    /// The marks of a group with old and new lines: each unit that is not in the longest chain
    /// of kept or carried pairs inside the group, by line.
    fn marks(&self, units: &BTreeSet<usize>, members: &[(bool, usize, usize)]) -> BTreeMap<(bool, FileLine), Vec<(usize, usize)>> {
        let order = |u: &usize| (self.units[*u].file, self.units[*u].start);
        let mut olds: Vec<usize> = units.iter().copied().filter(|u| self.units[*u].old).collect();
        olds.sort_by_key(order);
        let mut news: Vec<usize> = units.iter().copied().filter(|u| !self.units[*u].old).collect();
        news.sort_by_key(order);
        let place: BTreeMap<usize, usize> = news.iter().enumerate().map(|(k, u)| (*u, k)).collect();
        let linked: Vec<(usize, usize)> = olds
            .iter()
            .filter_map(|o| match self.units[*o].fate {
                Fate::Kept(n) | Fate::Carried(n, _, _) if self.unit_text(*o) == self.unit_text(n) => Some((*o, *place.get(&n)?)),
                _ => None,
            })
            .collect();
        let keys: Vec<usize> = linked.iter().map(|(_, k)| *k).collect();
        let kept: BTreeSet<usize> = Chain::increasing(&keys)
            .into_iter()
            .flat_map(|k| [linked[k].0, news[linked[k].1]])
            .collect();
        let members: BTreeSet<&(bool, usize, usize)> = members.iter().collect();
        let marked = units.iter().filter(|u| !kept.contains(u)).flat_map(|u| self.ranges(*u));
        let marked = marked.filter(|(key, _)| members.contains(key));
        let marks = marked.fold(
            BTreeMap::new(),
            |mut map: BTreeMap<(bool, FileLine), Vec<(usize, usize)>>, ((old, file, line), range)| {
                map.entry((old, (self.files[file].clone(), line))).or_default().push(range);
                map
            },
        );
        marks.into_iter().map(|(key, ranges)| (key.clone(), self.joined(&key, ranges))).collect()
    }

    /// The text of a unit.
    fn unit_text(&self, u: usize) -> &str {
        let unit = &self.units[u];
        &self.tokens(unit.old, unit.file).text[unit.start..unit.end]
    }

    /// The byte range of a unit on each of its lines, in the text of the line.
    fn ranges(&self, u: usize) -> Vec<(LineKey, (usize, usize))> {
        let unit = &self.units[u];
        let rows = (unit.first..=unit.last).filter_map(|line| Some((line, self.row(unit.old, unit.file, line)?)));
        rows.map(|(line, (lo, text))| {
            let hi = lo + text.len();
            ((unit.old, unit.file, line), (unit.start.clamp(lo, hi) - lo, unit.end.clamp(lo, hi) - lo))
        })
        .collect()
    }

    /// The ranges of a line in order, with two ranges that only white space parts joined.
    fn joined(&self, (old, (file, line)): &(bool, FileLine), mut ranges: Vec<(usize, usize)>) -> Vec<(usize, usize)> {
        let text = self.row(*old, self.file_id(file), *line).map_or("", |(_, text)| text);
        ranges.sort_unstable();
        ranges
            .into_iter()
            .filter(|(lo, hi)| lo < hi)
            .fold(Vec::new(), |mut joined: Vec<(usize, usize)>, (lo, hi)| {
                match joined.last_mut() {
                    Some(last) if lo <= last.1 || text.get(last.1..lo).is_some_and(|gap| gap.trim().is_empty()) => last.1 = last.1.max(hi),
                    _ => joined.push((lo, hi)),
                }
                joined
            })
    }

    /// The runs of moved code: the new moved lines of one statement that follow each other in
    /// a file, with the empty lines between them.
    fn runs(&self) -> Vec<MovedRun> {
        let news = self.moved.iter().filter(|(key, _)| !key.0);
        news.fold(Vec::new(), |mut runs: Vec<MovedRun>, ((_, file, line), (stmt, of, ol))| {
            let name = self.files[*file].clone();
            let follows = runs.last().is_some_and(|run| {
                run.stmt == *stmt
                    && run
                        .new
                        .last()
                        .is_some_and(|(f, l)| *f == name && (*l + 1..*line).all(|b| self.text(false, *file, b).is_empty()))
            });
            let (new, old) = ((name, *line), (self.files[*of].clone(), *ol));
            match runs.last_mut() {
                Some(run) if follows => {
                    run.new.push(new);
                    run.old.push(old);
                }
                _ => runs.push(MovedRun {
                    stmt: *stmt,
                    is_move: self.is_move(*stmt),
                    old: vec![old],
                    new: vec![new],
                }),
            }
            runs
        })
    }

    /// True when statement `stmt` moves code (no copy).
    fn is_move(&self, stmt: usize) -> bool {
        self.units.iter().any(|u| matches!(u.fate, Fate::Carried(_, s, true) if s == stmt))
    }
}

/// The longest chain of line pairs in the order of the two files.
struct Chain;

impl Chain {
    /// The longest subsequence of `pairs` (in the order of their old lines) whose new lines
    /// grow, by file and line.
    fn longest(pairs: &[LinePair]) -> Vec<LinePair> {
        let keys: Vec<(usize, usize)> = pairs.iter().map(|(_, new)| *new).collect();
        Chain::increasing(&keys).into_iter().map(|k| pairs[k]).collect()
    }

    /// The indexes of a longest strictly increasing subsequence of `keys`.
    pub(crate) fn increasing<K: Ord + Copy>(keys: &[K]) -> Vec<usize> {
        let mut tails: Vec<usize> = Vec::new();
        let mut before: Vec<Option<usize>> = vec![None; keys.len()];
        keys.iter().enumerate().for_each(|(k, key)| {
            let at = tails.partition_point(|t| keys[*t] < *key);
            before[k] = at.checked_sub(1).map(|p| tails[p]);
            match tails.get_mut(at) {
                Some(slot) => *slot = k,
                None => tails.push(k),
            }
        });
        let mut chain: Vec<usize> = std::iter::successors(tails.last().copied(), |k| before[*k]).collect();
        chain.reverse();
        chain
    }
}
