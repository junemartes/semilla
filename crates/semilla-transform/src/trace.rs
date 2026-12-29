//! Where each byte of a result comes from, and the map of the old tokens to the new tokens
//! that an accepted intent file gives.
//!
//! The composition records a trace: each part of a result text is old text from a byte (kept,
//! or carried by a move or a copy), the text of a statement, or the text that a statement
//! imports from a different file. An accepted result has the tokens of the new file in the
//! same order, so each new token gets the source of the result token at its place.

use std::collections::BTreeMap;

#[path = "trace_comments.rs"]
mod comments;

use crate::check::FileDiff;
use crate::files::{Files, Outcome};
use crate::intent::{Entry, Op};
use crate::source::Source;

/// The statement that carries old text to a new place: a move or a copy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Carry {
    None,
    Move(usize),
    Copy(usize),
}

/// The source of a part of a result.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Src {
    /// Old text from this byte of the old file.
    Old(usize, Carry),
    /// The text of a statement.
    Text(usize),
    /// The text that a statement exports from a different file.
    Import(usize),
}

/// A part of a result text: from byte `at` to the next part.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Seg {
    pub(crate) at: usize,
    pub(crate) src: Src,
}

impl Seg {
    pub(crate) fn old(byte: usize, carry: Carry) -> Seg {
        Seg {
            at: 0,
            src: Src::Old(byte, carry),
        }
    }

    pub(crate) fn at(at: usize, src: Src) -> Seg {
        Seg { at, src }
    }

    pub(crate) fn shift(self, base: usize) -> Seg {
        Seg { at: self.at + base, ..self }
    }
}

/// The old byte range, the statement, and the holes of an edit.
pub(crate) type Range = (usize, usize, usize, Vec<(usize, usize)>);

/// A value for each token and for each comment unit of a file.
pub(crate) type Sides<T> = (Vec<T>, Vec<T>);

/// A token of one side: its file and its token index.
pub(crate) type At = (String, usize);

/// The new file and token (or comment unit) of an old one.
pub(crate) type Image = Option<(String, usize)>;

/// The holes of one site of a statement, from its match: the old file and the token ranges
/// of the holes of OLD there; with a NEW that the check reads from the new tree, the new file
/// and the token ranges of the holes of NEW there.
#[derive(Clone, Debug)]
pub(crate) struct SiteHoles {
    pub(crate) stmt: usize,
    /// The token range of the old site.
    pub(crate) site: (usize, usize),
    /// With a NEW that the check reads from the new tree: the old byte range above the site that
    /// the edit takes away (the docs, the attributes, and the comments up to the first comment
    /// that OLD writes).
    pub(crate) lead: Option<(usize, usize)>,
    /// With a NEW that the check reads from the new tree: the first byte of its new code and
    /// the token range of the new site.
    pub(crate) lead_new: Option<(usize, (usize, usize))>,
    pub(crate) old: (String, Vec<(usize, usize)>),
    pub(crate) new: Option<(String, Vec<(usize, usize)>)>,
    /// The token ranges of the runs `…` of OLD, in their order.
    pub(crate) old_runs: Vec<(usize, usize)>,
    /// The token ranges of the first binding of each named hole of OLD (a later place of a
    /// name that occurs again is a test of equal code, no hole of its own).
    pub(crate) old_named: Vec<(usize, usize)>,
    /// The token ranges of the runs `…` of a NEW that the check reads from the new tree, in
    /// their order.
    pub(crate) new_runs: Vec<(usize, usize)>,
}

/// The trace of the result of one old file.
#[derive(Clone, Debug, Default)]
pub(crate) struct Trace {
    pub(crate) segs: Vec<Seg>,
    /// The trace of the text that each statement exports to a different file.
    pub(crate) exports: BTreeMap<usize, Vec<Seg>>,
    /// The old range, the statement, and the holes of each edit that applies.
    pub(crate) edits: Vec<Range>,
}

/// The source of one new token or comment unit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Prov {
    /// An old token or comment unit of a file, kept or carried.
    Old { file: String, index: usize, carry: Carry },
    /// The text of a statement (0 when no statement is known).
    Made(usize),
    /// A token that does not count in the compare: a separator at the end of a list.
    Free,
}

/// The token map of an accepted intent file.
pub(crate) struct Map {
    pub(crate) old: BTreeMap<String, Source>,
    pub(crate) new: BTreeMap<String, Source>,
    /// For each new source file: the source of each token and of each comment unit.
    pub(crate) toks: BTreeMap<String, Sides<Prov>>,
    /// For each old source file: the new file and index of each token and of each comment unit.
    pub(crate) images: BTreeMap<String, Sides<Image>>,
    /// For each old source file: the statement that removes each token and each comment unit.
    pub(crate) deleters: BTreeMap<String, Sides<Option<usize>>>,
    /// The statement of each `add file` and `remove file`, by path.
    pub(crate) file_stmts: BTreeMap<String, usize>,
    /// For each old source file: the old range, the statement, and the holes of each edit.
    pub(crate) edits: BTreeMap<String, Vec<Range>>,
    /// The holes of each site of a `replace` or a `rewrite`, from its match.
    pub(crate) holes: Vec<SiteHoles>,
    /// For each side (true for old) and source file: the parts of the tokens and comment units
    /// that statements change only in part (see `tokparts.rs`).
    pub(crate) parts: BTreeMap<(bool, String), Vec<crate::tokparts::Part>>,
    /// The new tokens that a statement writes as a later use of one hole (see
    /// `repeats_are_made`): they are under a hole of its NEW.
    pub(crate) repeats: std::collections::BTreeSet<At>,
    /// For each new source file: the trailing commas of its result and the old text that a
    /// written unit takes (see [`Free`]).
    pub(crate) free: BTreeMap<String, Free>,
}

/// The values of a result that only the origins of the tokens read: the trailing commas (no
/// tokens of the compare), and the old text inside a unit that a statement writes.
#[derive(Clone, Debug, Default)]
pub(crate) struct Free {
    /// The old byte range (in the old file of the result), and the statement, of each old text
    /// inside a unit of the result that has text of a statement: a hole next to written text
    /// (`${f}_impl`), or a `//` comment that joins a written comment.
    pub(crate) joined: Vec<(usize, usize, usize)>,
    /// The source of each trailing `,` of the new file that the result also has before the
    /// same counted token, by the index of the new token.
    pub(crate) kept: BTreeMap<usize, Prov>,
}

/// The inputs of the map.
pub(crate) struct Build<'a> {
    pub(crate) old: &'a Files,
    pub(crate) new: &'a Files,
    pub(crate) outcome: &'a Outcome,
    pub(crate) entries: &'a [Entry],
}

impl Build<'_> {
    pub(crate) fn map(&self) -> Map {
        // A source that the apply parsed from the same text is taken as it is.
        let code = |files: &Files, parsed: &BTreeMap<String, Source>| -> BTreeMap<String, Source> {
            files
                .texts
                .iter()
                .filter_map(|(path, text)| {
                    let lang = files.lang_of(path)?;
                    let source = parsed.get(path).filter(|source| source.tokens.text == **text);
                    Some((path.clone(), source.map_or_else(|| Source::parse(text, lang), Source::clone)))
                })
                .collect()
        };
        let mut map = Map {
            old: code(self.old, &self.outcome.sources.0),
            new: code(self.new, &self.outcome.sources.1),
            toks: BTreeMap::new(),
            images: BTreeMap::new(),
            deleters: BTreeMap::new(),
            file_stmts: self.file_stmts(),
            edits: self
                .outcome
                .traces
                .iter()
                .map(|(path, trace)| (path.clone(), trace.edits.clone()))
                .collect(),
            free: BTreeMap::new(),
            holes: self.outcome.holes.clone(),
            parts: BTreeMap::new(),
            repeats: std::collections::BTreeSet::new(),
        };
        let paths: Vec<String> = map.new.keys().cloned().collect();
        for path in paths {
            let (provs, free, parts) = self.provs(&map, &path);
            map.parts.insert((false, path.clone()), parts);
            map.toks.insert(path.clone(), provs);
            map.free.insert(path, free);
        }
        map.repeats_are_made();
        map.fill_images();
        let olds: Vec<String> = map.old.keys().cloned().collect();
        for path in olds {
            let deleters = self.deleters(&map, &path);
            map.parts.insert((true, path.clone()), map.old_parts(&path));
            map.deleters.insert(path, deleters);
        }
        self.comment_joins(&mut map);
        map
    }

    fn file_stmts(&self) -> BTreeMap<String, usize> {
        let mut all = Vec::new();
        Entry::stmts(self.entries, &mut all);
        all.iter()
            .filter_map(|stmt| match &stmt.op {
                Op::AddFile { path, .. } | Op::RemoveFile(path) => Some((path.clone(), stmt.id)),
                _ => None,
            })
            .collect()
    }

    /// The old path of a result file. A new file that moves fill has an empty old text and
    /// a trace under its own path.
    fn old_path(&self, path: &str) -> Option<String> {
        let renamed = self.outcome.renames.iter().find(|(_, to)| *to == path).map(|(from, _)| from.clone());
        let kept = self.old.texts.contains_key(path) || self.outcome.traces.contains_key(path);
        renamed.or_else(|| kept.then(|| path.to_string()))
    }

    /// The source of each token and comment unit of a new file, and the source of each
    /// trailing `,` that the result also has.
    fn provs(&self, map: &Map, path: &str) -> (Sides<Prov>, Free, Vec<crate::tokparts::Part>) {
        let new = &map.new[path];
        let made = map.file_stmts.get(path).copied().unwrap_or(0);
        let all_made = || {
            let sides = (
                vec![Prov::Made(made); new.tokens.toks.len()],
                vec![Prov::Made(made); new.tokens.comment_units().len()],
            );
            (sides, Free::default(), Vec::new())
        };
        let (Some(text), Some(old)) = (self.outcome.files.texts.get(path), self.old_path(path)) else {
            return all_made();
        };
        let default = Trace {
            segs: vec![Seg::old(0, Carry::None)],
            ..Trace::default()
        };
        let trace = self.outcome.traces.get(&old).unwrap_or(&default);
        let result = Source::parse(text, new.lang);
        let resolve = |(start, end): (usize, usize)| self.resolve(map, (&old, &trace.segs), (start, end));
        let (kr, kn) = (FileDiff::counted(&result), FileDiff::counted(new));
        let mut toks = vec![Prov::Free; new.tokens.toks.len()];
        kr.iter().zip(&kn).for_each(|(r, n)| {
            let tok = &result.tokens.toks[*r];
            toks[*n] = resolve((tok.start, tok.end));
        });
        let units = result
            .tokens
            .comment_units()
            .into_iter()
            .map(|range| Build::kept_head(map, (&old, &trace.segs), range).unwrap_or_else(|| resolve(range)))
            .collect();
        let resolve_tok = |r: usize| resolve((result.tokens.toks[r].start, result.tokens.toks[r].end));
        let kept: BTreeMap<usize, usize> = kr
            .iter()
            .zip(&kn)
            .filter_map(|(r, n)| Some((r.checked_sub(1)?, n.checked_sub(1)?)))
            .filter(|(r, n)| FileDiff::trailing_comma(&result, *r) && FileDiff::trailing_comma(new, *n))
            .collect();
        let ranges = result.tokens.toks.iter().map(|tok| (tok.start, tok.end));
        let joined = ranges
            .chain(result.tokens.comment_units())
            .flat_map(|range| Build::joined(&trace.segs, range))
            .collect();
        let free = Free {
            joined,
            kept: kept.into_iter().map(|(r, n)| (n, resolve_tok(r))).collect(),
        };
        let range = |tok: &crate::lex::Tok| (tok.start, tok.end);
        let pairs = kr
            .iter()
            .zip(&kn)
            .map(|(r, n)| (range(&result.tokens.toks[*r]), range(&new.tokens.toks[*n])));
        let parts = Build::new_parts(
            &trace.segs,
            pairs.chain(result.tokens.comment_units().into_iter().zip(new.tokens.comment_units())),
        );
        ((toks, units), free, parts)
    }

    /// The old byte ranges inside a byte range of a result that spans parts of its trace with
    /// the text of a statement, with that statement.
    fn joined(segs: &[Seg], (start, end): (usize, usize)) -> Vec<(usize, usize, usize)> {
        let k = segs.partition_point(|seg| seg.at <= start).saturating_sub(1);
        let inside: Vec<(usize, &Seg)> = (k..segs.len()).map(|j| (j, &segs[j])).take_while(|(_, seg)| seg.at < end).collect();
        let stmt = inside.iter().find_map(|(_, seg)| match seg.src {
            Src::Text(stmt) | Src::Import(stmt) => Some(stmt),
            Src::Old(..) => None,
        });
        let Some(stmt) = stmt.filter(|_| inside.len() > 1) else {
            return Vec::new();
        };
        inside
            .iter()
            .filter_map(|(j, seg)| {
                let Src::Old(byte, _) = seg.src else { return None };
                let next = segs[j + 1..].iter().find(|other| other.at > seg.at).map_or(usize::MAX, |other| other.at);
                let (lo, hi) = (start.max(seg.at), end.min(next));
                (lo < hi).then(|| (byte + lo - seg.at, byte + hi - seg.at, stmt))
            })
            .collect()
    }

    /// The old comment unit at the start of a comment unit of a result that spans parts of its
    /// trace, when the first part carries that old unit whole: the old lines stay, and the
    /// statement after them adds lines to them (see `keptcomment`). So the new unit is the old
    /// unit, kept or carried, as a doc line under a kept doc run is (part 28).
    fn kept_head(map: &Map, (file, segs): (&str, &[Seg]), (start, end): (usize, usize)) -> Option<Prov> {
        let k = segs.partition_point(|seg| seg.at <= start).saturating_sub(1);
        let next = segs[k + 1..].iter().find(|seg| seg.at > segs[k].at).map_or(usize::MAX, |seg| seg.at);
        let Src::Old(byte, carry) = segs[k].src else { return None };
        let from = byte + start - segs[k].at;
        let units = map.old.get(file)?.tokens.comment_units();
        let (lo, hi) = units.iter().find(|(lo, _)| *lo == from).copied()?;
        (end > next && start + (hi - lo) <= next).then(|| map.old_index(file, from, carry))
    }

    /// The source of a byte range of a result whose old file is `file` and trace is `segs`.
    fn resolve(&self, map: &Map, (file, segs): (&str, &[Seg]), (start, end): (usize, usize)) -> Prov {
        let k = segs.partition_point(|seg| seg.at <= start).saturating_sub(1);
        let next = segs[k + 1..].iter().find(|seg| seg.at > segs[k].at).map_or(usize::MAX, |seg| seg.at);
        if end > next {
            let text = segs[k..].iter().take_while(|seg| seg.at < end).find_map(|seg| match seg.src {
                Src::Text(stmt) | Src::Import(stmt) => Some(stmt),
                Src::Old(..) => None,
            });
            return Prov::Made(text.unwrap_or(0));
        }
        let offset = start - segs[k].at;
        match segs[k].src {
            Src::Old(byte, carry) => map.old_index(file, byte + offset, carry),
            Src::Text(stmt) => Prov::Made(stmt),
            Src::Import(stmt) => self.import(map, stmt, (offset, offset + end - start)),
        }
    }

    /// The source of a range of the text that statement `stmt` imports.
    fn import(&self, map: &Map, stmt: usize, range: (usize, usize)) -> Prov {
        let found = self
            .outcome
            .traces
            .iter()
            .find_map(|(file, trace)| trace.exports.get(&stmt).map(|segs| (file, segs)));
        let Some((file, segs)) = found.filter(|(_, segs)| !segs.is_empty()) else {
            return Prov::Made(stmt);
        };
        match self.resolve(map, (file, segs), range) {
            Prov::Old {
                file,
                index,
                carry: Carry::None,
            } => Prov::Old {
                file,
                index,
                carry: Carry::Move(stmt),
            },
            other => other,
        }
    }

    /// The statement that removes each old token and comment unit with no image: the
    /// smallest edit that overlaps it outside its holes (a text edit inside a doc comment
    /// removes that doc comment).
    ///
    /// A SEPARATOR goes and comes with its list element. An old separator with no image and no edit of
    /// its own belongs to the statement that changes a list element next to it: the statement
    /// that removes the token before it, else the token after it; else the smallest edit that
    /// holds the token before it, else the token after it (`0 => a,` to `0 => { a; }`).
    fn deleters(&self, map: &Map, path: &str) -> (Vec<Option<usize>>, Vec<Option<usize>>) {
        let src = &map.old[path];
        let (toks, units) = &map.images[path];
        let whole = map.file_stmts.get(path).copied();
        let edits = self.outcome.traces.get(path).map_or(&[][..], |trace| trace.edits.as_slice());
        let counted: std::collections::BTreeSet<usize> = FileDiff::counted(src).into_iter().collect();
        let owner = |(start, end): (usize, usize)| {
            let holds = |edit: &&Range| edit.0 < end && start < edit.1 && !edit.3.iter().any(|(lo, hi)| *lo <= start && end <= *hi);
            edits.iter().filter(holds).min_by_key(|edit| edit.1 - edit.0).map(|edit| edit.2).or(whole)
        };
        let own: Vec<Option<usize>> = toks
            .iter()
            .enumerate()
            .map(|(i, image)| {
                let tok = &src.tokens.toks[i];
                (image.is_none() && counted.contains(&i)).then(|| owner((tok.start, tok.end)).unwrap_or(0))
            })
            .collect();
        let held = |k: usize| {
            let tok = src.tokens.toks.get(k)?;
            let holds = |edit: &&Range| edit.0 < tok.end && tok.start < edit.1;
            edits.iter().filter(holds).min_by_key(|edit| edit.1 - edit.0).map(|edit| edit.2)
        };
        let removed = |k: usize| own.get(k).copied().flatten().filter(|stmt| *stmt != 0);
        let separator = |i: usize| {
            let before = i.checked_sub(1);
            (before.and_then(removed).or_else(|| removed(i + 1)))
                .or_else(|| before.and_then(held))
                .or_else(|| held(i + 1))
                .unwrap_or(0)
        };
        let tok_owner = (own.iter().enumerate())
            .map(|(i, own)| match own {
                Some(0) if src.is_separator(i) => Some(separator(i)),
                own => *own,
            })
            .collect();
        let unit_owner = src
            .tokens
            .comment_units()
            .into_iter()
            .zip(units)
            .map(|(range, image)| image.is_none().then(|| owner(range).unwrap_or(0)))
            .collect();
        (tok_owner, unit_owner)
    }
}

impl Map {
    /// The index of the old token (or of the comment unit) that starts at a byte.
    fn old_index(&self, file: &str, byte: usize, carry: Carry) -> Prov {
        let Some(src) = self.old.get(file) else {
            return Prov::Made(0);
        };
        let tok = src.tokens.index_at(byte);
        if src.tokens.toks.get(tok).is_some_and(|t| t.start == byte) {
            return Prov::Old {
                file: file.to_string(),
                index: tok,
                carry,
            };
        }
        let unit = src.tokens.comment_units().iter().position(|(start, end)| *start <= byte && byte < *end);
        unit.map_or(Prov::Made(0), |index| Prov::Old {
            file: file.to_string(),
            index,
            carry,
        })
    }

    /// A statement that uses one hole two times writes the old text of the hole two times: the
    /// first new unit (in the order of the files and of the units) is the old unit, and each
    /// later one is text of the statement whose edit holds the old unit in a hole. So each old
    /// unit has at most one new unit that is no copy.
    fn repeats_are_made(&mut self) {
        let mut seen: std::collections::BTreeSet<(String, usize, bool)> = std::collections::BTreeSet::new();
        let repeats: Vec<(String, bool, usize, usize)> = (self.toks.iter())
            .flat_map(|(path, (toks, units))| {
                let toks = toks.iter().enumerate().map(move |(i, prov)| (path, false, i, prov));
                toks.chain(units.iter().enumerate().map(move |(i, prov)| (path, true, i, prov)))
            })
            .filter_map(|(path, comment, i, prov)| match prov {
                Prov::Old { file, index, carry } if !matches!(carry, Carry::Copy(_)) && !seen.insert((file.clone(), *index, comment)) => {
                    Some((path.clone(), comment, i, self.hole_owner(file, *index, comment)))
                }
                _ => None,
            })
            .collect();
        let tokens = repeats.iter().filter(|(_, comment, ..)| !comment);
        self.repeats = tokens.map(|(path, _, i, _)| (path.clone(), *i)).collect();
        for repeat in repeats {
            self.set_made(repeat);
        }
        self.separators_follow(&mut seen);
    }

    /// A separator at the end of a list that a later use of a hole writes is text of the statement,
    /// as the other tokens of that use are.
    fn separators_follow(&mut self, seen: &mut std::collections::BTreeSet<(String, usize, bool)>) {
        let kept = (self.free.iter()).flat_map(|(path, free)| free.kept.iter().map(move |(n, prov)| (path, *n, prov)));
        let repeats: Vec<(String, usize, usize)> = kept
            .filter_map(|(path, n, prov)| match prov {
                Prov::Old { file, index, carry } if !matches!(carry, Carry::Copy(_)) && !seen.insert((file.clone(), *index, false)) => {
                    Some((path.clone(), n, self.hole_owner(file, *index, false)))
                }
                _ => None,
            })
            .collect();
        for (path, n, stmt) in repeats {
            let free = self.free.entry(path).or_default();
            free.kept.insert(n, Prov::Made(stmt));
        }
    }

    fn set_made(&mut self, (path, comment, i, stmt): (String, bool, usize, usize)) {
        let Some((toks, units)) = self.toks.get_mut(&path) else {
            return;
        };
        *(if comment { &mut units[i] } else { &mut toks[i] }) = Prov::Made(stmt);
    }

    /// The statement of the smallest edit that holds an old unit in a hole (0 when none does).
    pub(crate) fn hole_owner(&self, file: &str, index: usize, comment: bool) -> usize {
        let Some(src) = self.old.get(file) else { return 0 };
        let (start, end) = if comment {
            src.tokens.comment_units().get(index).copied().unwrap_or_default()
        } else {
            src.tokens.toks.get(index).map_or((0, 0), |tok| (tok.start, tok.end))
        };
        let holds = |edit: &&Range| edit.3.iter().any(|(lo, hi)| *lo <= start && end <= *hi);
        let edits = self.edits.get(file).map_or(&[][..], Vec::as_slice);
        edits.iter().filter(holds).min_by_key(|edit| edit.1 - edit.0).map_or(0, |edit| edit.2)
    }

    /// The image of each old token and comment unit, from the sources of the new ones. A
    /// token that a copy repeats is no image: the old token stays where it is, or a
    /// statement removes it.
    fn fill_images(&mut self) {
        self.images = self
            .old
            .iter()
            .map(|(path, src)| {
                (
                    path.clone(),
                    (vec![None; src.tokens.toks.len()], vec![None; src.tokens.comment_units().len()]),
                )
            })
            .collect();
        let toks = self
            .toks
            .iter()
            .flat_map(|(path, (toks, _))| toks.iter().enumerate().map(move |(i, prov)| (path, i, prov, true)));
        let units = self
            .toks
            .iter()
            .flat_map(|(path, (_, units))| units.iter().enumerate().map(move |(i, prov)| (path, i, prov, false)));
        // A trailing `,` of the new tree that the result keeps from an old `,` is the image of
        // that old `,`: the separator stays with its list element.
        let free = (self.free.iter()).flat_map(|(path, free)| free.kept.iter().map(move |(n, prov)| (path, *n, prov, true)));
        let links: Vec<(String, usize, String, usize, bool)> = free
            .chain(toks)
            .chain(units)
            .filter_map(|(path, i, prov, tok)| match prov {
                Prov::Old { carry: Carry::Copy(_), .. } => None,
                Prov::Old { file, index, .. } => Some((file.clone(), *index, path.clone(), i, tok)),
                _ => None,
            })
            .collect();
        for link in links {
            self.set_image(link);
        }
    }

    fn set_image(&mut self, (file, index, path, i, tok): (String, usize, String, usize, bool)) {
        let Some((toks, units)) = self.images.get_mut(&file) else {
            return;
        };
        let slot = if tok { toks.get_mut(index) } else { units.get_mut(index) };
        if let Some(slot) = slot {
            *slot = Some((path, i));
        }
    }
}
