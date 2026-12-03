//! Where each byte of a result comes from, and the map of the old tokens to the new tokens
//! that an accepted intent file gives.
//!
//! The composition records a trace: each part of a result text is old text from a byte (kept,
//! or carried by a move or a copy), the text of a statement, or the text that a statement
//! imports from a different file. An accepted result has the tokens of the new file in the
//! same order, so each new token gets the source of the result token at its place.

use std::collections::BTreeMap;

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

/// The new file and token (or comment unit) of an old one.
pub(crate) type Image = Option<(String, usize)>;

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
    /// A token that does not count in the compare: a trailing `,`.
    Free,
}

/// The token map of an accepted intent file.
pub(crate) struct Map {
    pub(crate) old: BTreeMap<String, Source>,
    pub(crate) new: BTreeMap<String, Source>,
    /// For each new Rust file: the source of each token and of each comment unit.
    pub(crate) toks: BTreeMap<String, Sides<Prov>>,
    /// For each old Rust file: the new file and index of each token and of each comment unit.
    pub(crate) images: BTreeMap<String, Sides<Image>>,
    /// For each old Rust file: the statement that removes each token and each comment unit.
    pub(crate) deleters: BTreeMap<String, Sides<Option<usize>>>,
    /// The statement of each `add file` and `remove file`, by path.
    pub(crate) file_stmts: BTreeMap<String, usize>,
    /// For each old Rust file: the old range, the statement, and the holes of each edit.
    pub(crate) edits: BTreeMap<String, Vec<Range>>,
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
        let rust = |files: &Files, parsed: &BTreeMap<String, Source>| -> BTreeMap<String, Source> {
            files
                .texts
                .iter()
                .filter(|(path, _)| FileDiff::is_rust(path))
                .map(|(path, text)| {
                    let source = parsed.get(path).filter(|source| source.tokens.text == *text);
                    (path.clone(), source.map_or_else(|| Source::parse(text), Source::clone))
                })
                .collect()
        };
        let mut map = Map {
            old: rust(self.old, &self.outcome.sources.0),
            new: rust(self.new, &self.outcome.sources.1),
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
        };
        let paths: Vec<String> = map.new.keys().cloned().collect();
        for path in paths {
            let provs = self.provs(&map, &path);
            map.toks.insert(path, provs);
        }
        map.fill_images();
        let olds: Vec<String> = map.old.keys().cloned().collect();
        for path in olds {
            let deleters = self.deleters(&map, &path);
            map.deleters.insert(path, deleters);
        }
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

    /// The source of each token and comment unit of a new file.
    fn provs(&self, map: &Map, path: &str) -> (Vec<Prov>, Vec<Prov>) {
        let new = &map.new[path];
        let made = map.file_stmts.get(path).copied().unwrap_or(0);
        let all_made = || {
            (
                vec![Prov::Made(made); new.tokens.toks.len()],
                vec![Prov::Made(made); new.tokens.comment_units().len()],
            )
        };
        let (Some(text), Some(old)) = (self.outcome.files.texts.get(path), self.old_path(path)) else {
            return all_made();
        };
        let default = Trace {
            segs: vec![Seg::old(0, Carry::None)],
            ..Trace::default()
        };
        let trace = self.outcome.traces.get(&old).unwrap_or(&default);
        let result = Source::parse(text);
        let resolve = |(start, end): (usize, usize)| self.resolve(map, (&old, &trace.segs), (start, end));
        let (kr, kn) = (FileDiff::counted(&result), FileDiff::counted(new));
        let mut toks = vec![Prov::Free; new.tokens.toks.len()];
        kr.iter().zip(&kn).for_each(|(r, n)| {
            let tok = &result.tokens.toks[*r];
            toks[*n] = resolve((tok.start, tok.end));
        });
        let units = result.tokens.comment_units().into_iter().map(resolve).collect();
        (toks, units)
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
        let tok_owner = toks
            .iter()
            .enumerate()
            .map(|(i, image)| {
                let tok = &src.tokens.toks[i];
                (image.is_none() && counted.contains(&i)).then(|| owner((tok.start, tok.end)).unwrap_or(0))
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
        let links: Vec<(String, usize, String, usize, bool)> = toks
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
