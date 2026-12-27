//! The pieces of the form of one site (see "One pair for each difference" in `README.md`).
//!
//! - The two sides of a site are lists of UNITS: a token, or a BLOCK. A block is the code that a
//!   different statement changes inside the site: the old range of its edit and the new code
//!   that it makes there.
//! - One longest common run of the units pairs the equal units. A DIFFERENCE is a gap between
//!   two paired units that holds a unit that is not paired.
//! - Each difference gets the smallest pair of an old node and a new node of the same kind that
//!   holds it and no other difference, whose code outside the difference is paired; two whole
//!   nodes of different kinds in a slot of the same kind of parent that is no list are a pair
//!   too. A difference with no such pair whose two sides are runs of whole list elements is a
//!   `remove` of the old run and an `add` of the new run next to a paired neighbor. Else it
//!   joins the next difference.
//! - A block inside a written side is the named hole `$innerK` on the two sides: the different
//!   statement applies in the hole, and the code under the hole is context.

use std::collections::BTreeMap;

use crate::convert::SiteCode;
use crate::pattern::Pattern;
use crate::source::Source;
use crate::stmttokens::{Align, StmtTokens};
use crate::trace::Prov;

/// One statement of the form of a site.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Piece {
    /// `replace { OLD } => { NEW }`, or `remove { OLD }` when NEW is empty.
    Pair(String, String),
    /// `add { NEW } ANCHOR`: the new code and its place (`before { … }` or `after { … }`).
    Add(String, String),
}

/// The pieces of one form of a site and the new token range that they write.
#[derive(Clone, Debug)]
pub(crate) struct Candidate {
    pub(crate) pieces: Vec<Piece>,
    new: (usize, usize),
}

/// One side of a site: its source, its token range, and its byte range.
struct Side<'s> {
    src: &'s Source,
    range: (usize, usize),
    bytes: (usize, usize),
}

/// A token range.
type Span = (usize, usize);

/// A pair of an old token range and a new token range.
type Ranges = (Span, Span);

/// The units of the two sides of a site and their alignment.
struct Units<'s> {
    old: Side<'s>,
    new: Side<'s>,
    /// The old and the new token range of each block.
    blocks: Vec<Ranges>,
    /// The new start of the start of each paired old unit, and the reverse.
    starts: (BTreeMap<usize, usize>, BTreeMap<usize, usize>),
    /// The new end of the end of each paired old unit, and the reverse.
    ends: (BTreeMap<usize, usize>, BTreeMap<usize, usize>),
    /// The differences, in order.
    diffs: Vec<Ranges>,
    /// The token texts of the old file.
    all_old: Vec<&'s str>,
    /// The old file, and the source of each token of the new file.
    file: &'s str,
    provs: &'s [Prov],
}

impl Side<'_> {
    /// The units of the side: a key and a token range for each token and each block.
    /// The key of a token holds the plain comments in the gap before it, so a comment that
    /// changes is a difference.
    fn units(&self, blocks: &[(usize, usize)]) -> Vec<(String, usize, usize)> {
        let token = |i: usize| {
            let comments = self.comments_before(i).map(|comment| Pattern::normal(&comment.text));
            let key = comments.chain(std::iter::once(self.src.tokens.toks[i].text.clone()));
            (key.collect::<Vec<String>>().join("\u{2}"), i, i + 1)
        };
        let unit = |i: usize| {
            let block = blocks.iter().position(|(a, _)| *a == i);
            block.map_or_else(|| token(i), |k| (format!("\u{0}{k}"), i, blocks[k].1))
        };
        let first = (self.range.0 < self.range.1).then(|| unit(self.range.0));
        std::iter::successors(first, |(_, _, end)| (*end < self.range.1).then(|| unit(*end))).collect()
    }

    /// The text of one whole thing or run of whole things that a one-sided statement names: its
    /// first tokens, `…`, and its last tokens, when the run has more than 8 tokens and a start
    /// and an end of at most 4 tokens each with balanced brackets; else its whole text. The
    /// `…` abbreviates the one thing: it is no context.
    fn short(&self, (lo, hi): (usize, usize)) -> String {
        let toks = &self.src.tokens.toks;
        let depth = |mut range: std::ops::Range<usize>| {
            range.try_fold(0_usize, |depth, i| match toks[i].text.as_str() {
                "(" | "[" | "{" => Some(depth + 1),
                ")" | "]" | "}" => depth.checked_sub(1),
                _ => Some(depth),
            })
        };
        let head = (1..=4).rev().find(|n| depth(lo..lo + n) == Some(0));
        let tail = (1..=4).rev().find(|n| depth(hi - n..hi) == Some(0));
        let text = |range: (usize, usize)| {
            let (from, to) = self.src.tokens.bytes(range.0, range.1);
            self.src.tokens.text[from..to].to_string()
        };
        match (head, tail) {
            (Some(head), Some(tail)) if hi - lo > 8 => format!("{} … {}", text((lo, lo + head)), text((hi - tail, hi))),
            _ => self.text((lo, hi), &[]),
        }
    }

    /// The text of the tokens `lo..hi` with each block in it as a marker; a range at an end of
    /// the side takes the bytes of the side up to that end.
    /// A range takes the plain comments in the gap before its first token.
    fn text(&self, (lo, hi): (usize, usize), blocks: &[(usize, usize)]) -> String {
        let (from, to) = self.src.tokens.bytes(lo, hi);
        let from = self.comments_before(lo).next().map_or(from, |comment| comment.start);
        let from = if lo == self.range.0 { self.bytes.0.min(from) } else { from };
        let to = if hi == self.range.1 { self.bytes.1.max(to) } else { to };
        let inside = blocks.iter().enumerate().filter(|(_, (a, b))| lo <= *a && *b <= hi);
        let (mut out, at) = inside.fold((String::new(), from), |(mut out, at), (k, (a, b))| {
            let (start, end) = self.src.tokens.bytes(*a, *b);
            out.push_str(&self.src.tokens.text[at..start]);
            out.push('\u{1}');
            out.push_str(&(k + 1).to_string());
            out.push('\u{1}');
            (out, end)
        });
        out.push_str(&self.src.tokens.text[at..to]);
        out
    }
}

impl Side<'_> {
    /// The plain comments of the side in the gap before token `i`.
    fn comments_before(&self, i: usize) -> impl Iterator<Item = &crate::lex::Comment> {
        let toks = &self.src.tokens.toks;
        let from = if i > self.range.0 { toks[i - 1].end } else { self.bytes.0 };
        let to = toks.get(i).map_or(from, |tok| tok.start);
        (self.src.tokens.comments.iter()).filter(move |comment| from <= comment.start && comment.end <= to)
    }
}

impl Units<'_> {
    /// The old token ranges and the new token ranges of the blocks.
    fn block_sides(&self) -> (Vec<Span>, Vec<Span>) {
        self.blocks.iter().copied().unzip()
    }

    /// The old text of a token range, with a marker for each block.
    fn old_text(&self, range: (usize, usize)) -> String {
        self.old.text(range, &self.block_sides().0)
    }

    /// The new text of a token range, with a marker for each block.
    fn new_text(&self, range: (usize, usize)) -> String {
        self.new.text(range, &self.block_sides().1)
    }

    /// True when the old tokens `a..b` are in the old file one time.
    fn once(&self, (a, b): (usize, usize)) -> bool {
        let own = &self.all_old[a..b];
        self.all_old.windows(b - a).filter(|window| window == &own).count() == 1
    }

    /// The bounds of the differences `i..=j`: the old and the new range that the differences
    /// cover, and the old and the new end before which a pair of them must end.
    fn bounds(&self, (first, last): Span) -> (Ranges, Span) {
        let next = self
            .diffs
            .get(last + 1)
            .map_or((self.old.range.1, self.new.range.1), |((old, _), (new, _))| (*old, *new));
        let ((old_lo, _), (new_lo, _)) = self.diffs[first];
        let ((_, old_hi), (_, new_hi)) = self.diffs[last];
        (((old_lo, old_hi), (new_lo, new_hi)), next)
    }

    /// The pairs of an old node and a new node of the same kind that hold the differences
    /// `i..=j` and no other difference, from the old and the new token `from` on, the smallest
    /// first. The code of each pair outside the differences is paired.
    fn pairs(&self, group: (usize, usize), from: (usize, usize)) -> Vec<Ranges> {
        let (((old_lo, old_hi), (new_lo, new_hi)), (old_end, new_end)) = self.bounds(group);
        let starts = (from.0..=old_lo).filter(|a| *a == old_lo || self.starts.0.contains_key(a));
        let nodes = starts.flat_map(|a| self.old.src.nodes_at(a).iter().map(move |(b, kind)| (a, *b, *kind)));
        let mut found: Vec<Ranges> = nodes
            .filter(|(a, b, _)| a < b && *b >= old_hi && *b <= old_end && (*b == old_hi || self.ends.0.contains_key(b)))
            .filter_map(|(a, b, kind)| {
                let start = if a == old_lo { new_lo } else { self.starts.0[&a] };
                let end = if b == old_hi { new_hi } else { self.ends.0[&b] };
                let same = self.new.src.nodes_at(start).iter().any(|(at, other)| *at == end && *other == kind);
                let slot = same || self.old.src.same_slot((a, b), self.new.src, (start, end));
                let node = from.1 <= start && start < end && end <= new_end && slot;
                (node && self.once((a, b)) && self.holds_lead((a, b), start)).then_some(((a, b), (start, end)))
            })
            .collect();
        found.sort_by_key(|((a, b), _)| b - a);
        found
    }

    /// True when a pair that starts at old token `a` and new token `start` can write the plain
    /// comments before them: they are equal, or the old node is a list element (its comments
    /// above it are a part of it, so the statement replaces them).
    fn holds_lead(&self, (a, b): Span, start: usize) -> bool {
        let lead = |side: &Side, at: usize| {
            side.comments_before(at)
                .map(|comment| Pattern::normal(&comment.text))
                .collect::<Vec<String>>()
        };
        lead(&self.old, a) == lead(&self.new, start) || self.old.src.list_of(a, b).is_some()
    }

    /// The `remove` and the `add` of the differences `i..=j` when each side is empty or a run
    /// of whole list elements and the old run is in the old file one time; the `add` is next to
    /// a paired neighbor of the new run.
    fn loose(&self, group: (usize, usize)) -> Option<Candidate> {
        let (((p, q), (r, s)), _) = self.bounds(group);
        let whole = |src: &Source, (lo, hi): (usize, usize)| lo == hi || src.list_run(lo, hi);
        if !whole(self.old.src, (p, q)) || !whole(self.new.src, (r, s)) || (p == q && r == s) || (p < q && !self.once((p, q))) {
            return None;
        }
        let removed = (p < q).then(|| Piece::Pair(self.old.short((p, q)), String::new()));
        let added = if r < s {
            Some(Piece::Add(self.new_text((r, s)), self.anchor((r, s))?))
        } else {
            None
        };
        Some(Candidate {
            pieces: removed.into_iter().chain(added).collect(),
            new: (r, s),
        })
    }

    /// The place of an added run: `before` its next paired neighbor or `after` its previous
    /// one, the shorter of the two, written as the old code of that neighbor (see
    /// [`Side::short`]) when that code is in the old file one time.
    fn anchor(&self, (r, s): (usize, usize)) -> Option<String> {
        let [before, after] = self.new.src.sibling_nodes(r, s);
        let old_of = |(x, y): (usize, usize)| {
            let range = (self.old_start(x)?, self.old_start(y - 1)? + 1);
            (range.0 < range.1 && self.once(range)).then(|| Pattern::side_block(&self.old.short(range), self.old.src.lang))
        };
        let next = after.and_then(old_of).map(|text| format!("before {text}"));
        let previous = before.and_then(old_of).map(|text| format!("after {text}"));
        next.into_iter().chain(previous).min_by_key(String::len)
    }

    /// The old token of a new token: its paired unit start in the site, else the old token that
    /// it keeps in the old file of the site.
    fn old_start(&self, x: usize) -> Option<usize> {
        let kept = || match self.provs.get(x) {
            Some(Prov::Old { file, index, .. }) if file == self.file => Some(*index),
            _ => None,
        };
        self.starts.1.get(&x).copied().or_else(kept)
    }

    /// The pieces of the differences from `i` on, each group of differences `i..=j` with its
    /// smallest pair or its `remove` and `add`; `None` when the last group has neither.
    fn grouped(&self, (i, j): (usize, usize), from: (usize, usize)) -> Option<Vec<Candidate>> {
        if i == self.diffs.len() {
            return Some(Vec::new());
        }
        let pair = self.pairs((i, j), from).first().map(|(old, new)| {
            let candidate = Candidate {
                pieces: vec![Piece::Pair(self.old_text(*old), self.new_text(*new))],
                new: *new,
            };
            (candidate, (old.1, new.1))
        });
        let found = pair.or_else(|| {
            let (((_, q), (_, s)), _) = self.bounds((i, j));
            self.loose((i, j)).map(|candidate| (candidate, (q, s)))
        });
        match found {
            Some((candidate, next)) => self.grouped((j + 1, j + 1), next).map(|rest| [vec![candidate], rest].concat()),
            None if j + 1 < self.diffs.len() => self.grouped((i, j + 1), from),
            None => None,
        }
    }
}

impl StmtTokens<'_> {
    /// The forms of a site, the one with the smaller text first: the pieces of a pair for each
    /// difference, and each pair of nodes that holds all differences; the whole site is last.
    /// The size of a form is the count of its characters that are no white space. A new site
    /// that starts or ends with a plain comment gives only the forms that start or end with it.
    pub(crate) fn site_sides(&self, site: &SiteCode) -> Vec<Vec<Piece>> {
        let Some(units) = self.units(site) else {
            let new = site
                .new
                .as_ref()
                .and_then(|(file, lo, hi)| Some(self.source(false, file)?.tokens.text[*lo..*hi].to_string()));
            let old = self
                .source(true, &site.file)
                .map_or_else(String::new, |src| src.tokens.text[site.old.0..site.old.1].to_string());
            return vec![vec![Piece::Pair(old, new.unwrap_or_default())]];
        };
        let whole = Piece::Pair(units.old_text(units.old.range), units.new_text(units.new.range));
        let all = units.diffs.len().saturating_sub(1);
        let one = (!units.diffs.is_empty()).then(|| units.pairs((0, all), (units.old.range.0, units.new.range.0)));
        let single = one.unwrap_or_default().into_iter().map(|(old, new)| Candidate {
            pieces: vec![Piece::Pair(units.old_text(old), units.new_text(new))],
            new,
        });
        let grouped = units
            .grouped((0, 0), (units.old.range.0, units.new.range.0))
            .filter(|groups| !groups.is_empty());
        let grouped = grouped.map(|groups| Candidate {
            new: (groups[0].new.0, groups[groups.len() - 1].new.1),
            pieces: groups.into_iter().flat_map(|group| group.pieces).collect(),
        });
        let (na, nb) = units.new.range;
        let toks = &units.new.src.tokens.toks;
        let lead = toks.get(na).is_some_and(|tok| units.new.bytes.0 < tok.start);
        let tail = nb
            .checked_sub(1)
            .and_then(|last| toks.get(last))
            .is_some_and(|tok| tok.end < units.new.bytes.1);
        let mut forms: Vec<Vec<Piece>> = (grouped.into_iter().chain(single))
            .filter(|candidate| (!lead || candidate.new.0 == na) && (!tail || candidate.new.1 == nb))
            .map(|candidate| candidate.pieces)
            .filter(|pieces| pieces != std::slice::from_ref(&whole))
            .collect();
        forms.sort_by_key(|pieces| Piece::size(pieces));
        forms.dedup();
        forms.push(vec![whole]);
        forms
    }

    /// The new file and the first and the last line of the new code of a site.
    pub(crate) fn new_lines(&self, site: &SiteCode) -> Option<(String, usize, usize)> {
        let (file, lo, hi) = site.new.as_ref()?;
        let text = &self.source(false, file)?.tokens.text;
        let line = |at: usize| text[..at].matches('\n').count() + 1;
        Some((file.clone(), line(*lo), line(*hi)))
    }

    /// The units of a site with a new side, with the blocks of the different statements in it.
    fn units<'s>(&'s self, site: &'s SiteCode) -> Option<Units<'s>> {
        let (new_file, new_lo, new_hi) = site.new.as_ref()?;
        let (old_src, new_src) = (self.source(true, &site.file)?, self.source(false, new_file)?);
        let old = Side {
            src: old_src,
            range: old_src.tokens.range_of(site.old.0, site.old.1),
            bytes: site.old,
        };
        let new = Side {
            src: new_src,
            range: new_src.tokens.range_of(*new_lo, *new_hi),
            bytes: (*new_lo, *new_hi),
        };
        let blocks = self.blocks(site, (&old, &new));
        let (old_blocks, new_blocks): (Vec<Span>, Vec<Span>) = blocks.iter().copied().unzip();
        let (old_units, new_units) = (old.units(&old_blocks), new.units(&new_blocks));
        let keys = |units: &[(String, usize, usize)]| units.iter().map(|(key, _, _)| key.clone()).collect::<Vec<String>>();
        let (old_keys, new_keys) = (keys(&old_units), keys(&new_units));
        let (old_refs, new_refs): (Vec<&str>, Vec<&str>) = (
            old_keys.iter().map(String::as_str).collect(),
            new_keys.iter().map(String::as_str).collect(),
        );
        let paired = Align::pairs(&old_refs, &new_refs);
        let edge = |at: (usize, usize)| (at.0, at.0, at.1, at.1);
        let inner = paired
            .iter()
            .map(|(i, j)| (old_units[*i].1, old_units[*i].2, new_units[*j].1, new_units[*j].2));
        let marks: Vec<(usize, usize, usize, usize)> = std::iter::once(edge((old.range.0, new.range.0)))
            .chain(inner.clone())
            .chain(std::iter::once(edge((old.range.1, new.range.1))))
            .collect();
        let diffs = marks
            .windows(2)
            .map(|pair| ((pair[0].1, pair[1].0), (pair[0].3, pair[1].2)))
            .filter(|((p, q), (r, s))| p < q || r < s)
            .collect();
        let all_old = old_src.tokens.toks.iter().map(|tok| tok.text.as_str()).collect();
        Some(Units {
            starts: (
                inner.clone().map(|(a, _, x, _)| (a, x)).collect(),
                inner.clone().map(|(a, _, x, _)| (x, a)).collect(),
            ),
            ends: (
                inner.clone().map(|(_, b, _, y)| (b, y)).collect(),
                inner.map(|(_, b, _, y)| (y, b)).collect(),
            ),
            old,
            new,
            blocks,
            diffs,
            all_old,
            file: &site.file,
            provs: self.pairs.map.toks.get(new_file).map_or(&[][..], |(provs, _)| provs.as_slice()),
        })
    }

    /// The blocks of a site: for each edit of a different statement inside the old side of the
    /// site, its old token range and the new token range from the first to the last token that
    /// the statement makes in the new side or that an old token of the edit becomes. An edit
    /// inside a different block, and an edit with no old token or no new token, is no block.
    fn blocks(&self, site: &SiteCode, (old, new): (&Side, &Side)) -> Vec<Ranges> {
        let map = &self.pairs.map;
        let new_file = site.new.as_ref().map_or("", |(file, _, _)| file.as_str());
        let provs = map.toks.get(new_file).map_or(&[][..], |(provs, _)| provs.as_slice());
        let images = map.images.get(&site.file).map_or(&[][..], |(images, _)| images.as_slice());
        let edits = map.edits.get(&site.file).map_or(&[][..], Vec::as_slice);
        let inside = edits.iter().filter(|edit| edit.2 != site.stmt).filter_map(|edit| {
            let (a, b) = old.src.tokens.range_of(edit.0, edit.1);
            let made = (new.range.0..new.range.1).filter(|i| matches!(provs.get(*i), Some(Prov::Made(id)) if *id == edit.2));
            let kept = (a..b)
                .filter_map(|i| images.get(i).cloned().flatten())
                .filter(|(file, _)| file == new_file)
                .map(|(_, i)| i);
            let all: Vec<usize> = made.chain(kept).collect();
            let (x, y) = (*all.iter().min()?, *all.iter().max()? + 1);
            let fits = old.range.0 <= a && a < b && b <= old.range.1 && (a, b) != old.range && new.range.0 <= x && y <= new.range.1;
            fits.then_some(((a, b), (x, y)))
        });
        let mut blocks: Vec<Ranges> = inside.collect();
        blocks.sort_by_key(|((a, b), _)| (*a, std::cmp::Reverse(*b)));
        blocks.iter().fold(Vec::new(), |mut kept: Vec<Ranges>, block| {
            let free = kept.last().is_none_or(|last| last.0.1 <= block.0.0 && last.1.1 <= block.1.0);
            if free {
                kept.push(*block);
            }
            kept
        })
    }
}

impl Piece {
    /// The count of the characters of the pieces that are no white space.
    fn size(pieces: &[Piece]) -> usize {
        let text = |piece: &Piece| match piece {
            Piece::Pair(old, new) | Piece::Add(new, old) => old.chars().chain(new.chars()).filter(|c| !c.is_whitespace()).count(),
        };
        pieces.iter().map(text).sum()
    }

    /// The statement of the piece, with a named hole `$innerK` for each block marker.
    pub(crate) fn statement(&self, rewrite: bool, lang: semilla_syntax::lang::Lang) -> String {
        let block = |code: &str| Piece::holes(&Pattern::side_block(code, lang));
        match self {
            Piece::Pair(old, new) if rewrite => format!("rewrite {} => {}", block(old), block(new)),
            Piece::Pair(old, new) if new.is_empty() => format!("remove {}", block(old)),
            Piece::Pair(old, new) => format!("replace {} => {}", block(old), block(new)),
            Piece::Add(new, anchor) => format!("add {} {anchor}", block(new)),
        }
    }

    /// The text with each block marker as the named hole `$innerK`.
    fn holes(text: &str) -> String {
        text.split('\u{1}')
            .enumerate()
            .map(|(k, part)| if k % 2 == 1 { format!("$inner{part}") } else { part.to_string() })
            .collect()
    }
}
