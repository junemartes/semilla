//! The tokens that each statement of an accepted file makes and removes, and the tokens of
//! them that the text of the statement writes outside its holes (see "The full map and the
//! mixed holes" in `README.md`).
//!
//! - The token origins give, for each statement, the tokens of the new tree that it makes and
//!   the tokens of the old tree that it removes (`mapcount.rs`).
//! - A made token is WRITTEN when no hole of the statement holds it; a removed token is written
//!   when no hole holds it. Each other token is under a hole (`holes.rs`). The match of a
//!   `replace` or a `rewrite` gives its holes (`SiteHoles`): the token ranges of the holes of
//!   OLD at each site, and of the holes of a NEW that the check reads from the new tree; a later
//!   use of one hole in NEW is under that hole (`Map::repeats`). A `wrap`, an extract, and a
//!   `move … to let` record the holes of their OLD; their NEW is written in full.
//! - A statement of a different kind has no record of its holes: one longest common run of its
//!   tokens and of the tokens of its text outside the holes (once for each site) gives the
//!   tokens that it writes.

use std::collections::{BTreeMap, BTreeSet};

use crate::intent::{Block, Op};
use crate::pairs::Pairs;
use crate::pattern::{Elem, Holes, Pattern};
use crate::source::Source;
use crate::textdiff::TextDiff;
use crate::trace::SiteHoles;

pub(crate) use crate::trace::At;

/// The map of an accepted file, its two trees, and its intent text.
pub(crate) struct StmtTokens<'a> {
    pub(crate) pairs: &'a Pairs,
    pub(crate) trees: (&'a crate::Files, &'a crate::Files),
    pub(crate) text: &'a str,
}

/// The text of a statement on its two sides, outside the holes.
struct Written {
    old: Vec<String>,
    new: Vec<String>,
    /// True when each token that the statement makes or removes is written: the names of a
    /// `rename`, the texts of a text edit.
    all: bool,
}

impl StmtTokens<'_> {
    /// The language of the code of the intent file outside its `file` entries.
    pub(crate) fn lang(&self) -> semilla_syntax::lang::Lang {
        self.trees.0.main_lang(self.trees.1)
    }

    /// The count of the edits of each statement in the old tree.
    pub(crate) fn edit_counts(&self) -> BTreeMap<usize, usize> {
        let all = self.pairs.map.edits.values().flatten();
        all.fold(BTreeMap::new(), |mut map, edit| {
            *map.entry(edit.2).or_insert(0) += 1;
            map
        })
    }

    pub(crate) fn source(&self, old: bool, file: &str) -> Option<&Source> {
        if old {
            self.pairs.map.old.get(file)
        } else {
            self.pairs.map.new.get(file)
        }
    }

    pub(crate) fn text_of(&self, old: bool, (file, i): &At) -> &str {
        self.source(old, file).map_or("", |src| src.tokens.toks[*i].text.as_str())
    }

    pub(crate) fn line_of(&self, old: bool, (file, i): &At) -> (String, usize) {
        let line = self.source(old, file).map_or(0, |src| src.tokens.line(src.tokens.toks[*i].start));
        (file.clone(), line)
    }

    /// The indexes of the made tokens and of the removed tokens that the two sides of a
    /// statement write outside their holes (once for each site).
    fn written((new_texts, old_texts): (&[&str], &[&str]), written: &Written, sites: usize) -> (BTreeSet<usize>, BTreeSet<usize>) {
        let side = |texts: &[&str], tokens: &[String]| {
            if written.all {
                (0..texts.len()).collect()
            } else {
                Align::paired(texts, &Written::repeat(tokens, sites))
            }
        };
        (side(new_texts, &written.new), side(old_texts, &written.old))
    }

    /// The code that a statement writes outside its holes: for its made tokens and for its
    /// removed tokens, true when the text writes the token. `None` for a statement that writes
    /// each token (a `rename`, a text edit) or names a whole thing.
    pub(crate) fn writes(&self, (id, op): (usize, &Op), (made, removed): (&[At], &[At]), sites: usize) -> Option<(Vec<bool>, Vec<bool>)> {
        let written = Written::of(op);
        if written.all || Written::whole(op) {
            return None;
        }
        let map = &self.pairs.map;
        let holes: Vec<&SiteHoles> = map.holes.iter().filter(|holes| holes.stmt == id).collect();
        if !holes.is_empty() {
            let new = made
                .iter()
                .map(|at| !map.repeats.contains(at) && !holes.iter().any(|holes| holes.holds(false, at)));
            let old = removed.iter().map(|at| !holes.iter().any(|holes| holes.holds(true, at)));
            return Some((new.collect(), old.collect()));
        }
        let new_texts: Vec<&str> = made.iter().map(|at| self.text_of(false, at)).collect();
        let old_texts: Vec<&str> = removed.iter().map(|at| self.text_of(true, at)).collect();
        let (new, old) = StmtTokens::written((&new_texts, &old_texts), &written, sites);
        Some((self.bracketed(made, &new, false), self.bracketed(removed, &old, true)))
    }

    /// For each token of a side, true when the text writes it. A close bracket follows its open
    /// bracket: the text writes it when it writes the open bracket, so a run `…` in brackets
    /// holds whole token trees.
    fn bracketed(&self, all: &[At], written: &BTreeSet<usize>, old: bool) -> Vec<bool> {
        let index: BTreeMap<&At, usize> = all.iter().enumerate().map(|(k, at)| (at, k)).collect();
        let closes: BTreeSet<usize> = written
            .iter()
            .filter_map(|k| {
                let (file, i) = &all[*k];
                let tokens = &self.source(old, file)?.tokens;
                let end = *tokens.tree_end.get(*i)?;
                (end > i + 1 && tokens.is_close(end - 1))
                    .then(|| index.get(&(file.clone(), end - 1)).copied())
                    .flatten()
            })
            .collect();
        let close = |(file, i): &At| self.source(old, file).is_some_and(|src| src.tokens.is_close(*i));
        (0..all.len())
            .map(|k| if close(&all[k]) { closes.contains(&k) } else { written.contains(&k) })
            .collect()
    }
}

impl SiteHoles {
    /// The holes of one site of a statement: the ranges of the holes of OLD at the site, and
    /// with a NEW that the check reads from the new tree, its file, the ranges of its holes, and
    /// the ranges of its runs `…`.
    pub(crate) fn of(stmt: usize, file: &str, site: &crate::pattern::Site, new: Option<NewSide>) -> SiteHoles {
        let lead_new = new.as_ref().map(|side| (side.start, side.site));
        let (new, new_runs) = new.map_or((None, Vec::new()), |side| (Some((side.file, side.ranges)), side.runs));
        SiteHoles {
            stmt,
            site: (site.lo, site.hi),
            lead: None,
            lead_new,
            old: (file.to_string(), site.binds.iter().map(|bind| (bind.lo, bind.hi)).collect()),
            new,
            old_runs: SiteHoles::runs(site),
            old_named: (site.binds.iter())
                .filter(|bind| !bind.name.starts_with("..") && !bind.again)
                .map(|bind| (bind.lo, bind.hi))
                .collect(),
            new_runs,
        }
    }

    /// The token ranges of the runs `…` of a site, in their order.
    pub(crate) fn runs(site: &crate::pattern::Site) -> Vec<(usize, usize)> {
        let mut runs: Vec<(usize, usize)> = (site.binds.iter())
            .filter(|bind| bind.name.starts_with("..") && !bind.again)
            .map(|bind| (bind.lo, bind.hi))
            .collect();
        runs.sort_unstable();
        runs
    }

    /// True when a hole of the site holds a token of one side.
    fn holds(&self, old: bool, (file, i): &At) -> bool {
        let side = if old { Some(&self.old) } else { self.new.as_ref() };
        side.is_some_and(|(path, ranges)| path == file && ranges.iter().any(|(lo, hi)| lo <= i && i < hi))
    }
}

/// The new side of a site whose NEW the check reads from the new tree.
pub(crate) struct NewSide {
    pub(crate) file: String,
    /// The token ranges of the holes of NEW.
    pub(crate) ranges: Vec<(usize, usize)>,
    /// The token ranges of the runs `…` of NEW, in their order.
    pub(crate) runs: Vec<(usize, usize)>,
    /// The token range of the new site.
    pub(crate) site: (usize, usize),
    /// The first byte of the new code: the docs, the attributes, and the comments above the
    /// new site are a part of it.
    pub(crate) start: usize,
}

/// The longest common run of two lists of token texts.
pub(crate) struct Align;

impl Align {
    fn ids<'t>(texts: &[&'t str], ids: &mut BTreeMap<&'t str, usize>) -> Vec<usize> {
        texts
            .iter()
            .map(|text| {
                let next = ids.len();
                *ids.entry(text).or_insert(next)
            })
            .collect()
    }

    /// The pairs of indexes of one longest common run of two lists.
    pub(crate) fn pairs(a: &[&str], b: &[&str]) -> Vec<(usize, usize)> {
        let mut ids = BTreeMap::new();
        let (a, b) = (Align::ids(a, &mut ids), Align::ids(b, &mut ids));
        TextDiff::matched_by(&a, &b, |_, _| true)
    }

    /// The indexes of the tokens of `all` that one longest common run with `text` pairs.
    fn paired(all: &[&str], text: &[String]) -> BTreeSet<usize> {
        let text: Vec<&str> = text.iter().map(String::as_str).collect();
        Align::pairs(all, &text).into_iter().map(|(k, _)| k).collect()
    }
}

impl Written {
    /// The tokens of a block outside its holes.
    fn tokens(block: &Block) -> Vec<String> {
        let pattern = Pattern::parse(&block.text, block.lang, Holes::Text);
        let elems = pattern.map_or_else(|_| Vec::new(), |pattern| pattern.elems);
        elems
            .into_iter()
            .filter_map(|elem| match elem {
                Elem::Tok(text) => Some(text),
                Elem::Hole(..) | Elem::Run(_) => None,
            })
            .collect()
    }

    /// The tokens of a side, once for each site.
    fn repeat(tokens: &[String], sites: usize) -> Vec<String> {
        std::iter::repeat_n(tokens, sites).flatten().cloned().collect()
    }

    fn words(text: &str, lang: semilla_syntax::lang::Lang) -> Vec<String> {
        Source::part(text, lang).tokens.toks.into_iter().map(|tok| tok.text).collect()
    }

    fn of(op: &Op) -> Written {
        let sides = |old: Option<&Block>, new: Option<&Block>| Written {
            old: old.map_or_else(Vec::new, Written::tokens),
            new: new.map_or_else(Vec::new, Written::tokens),
            all: false,
        };
        match op {
            Op::Replace { old, new, .. } | Op::Rewrite { old, new, .. } | Op::Wrap { old, new, .. } => sides(Some(old), Some(new)),
            Op::Extract { old, call, .. } => sides(Some(old), Some(call)),
            Op::ExtractLet { old, call, name, .. } => {
                let mut written = sides(Some(old), Some(call));
                written.new.extend(Written::words(&format!("let mut {name} = ;"), call.lang));
                written
            }
            Op::Remove { old, .. } | Op::Move { old, .. } => sides(Some(old), None),
            Op::Inline { site, .. } => sides(Some(site), None),
            Op::Add { new, .. } => sides(None, Some(new)),
            Op::AddItem(name, _) | Op::ReplaceItem(name) | Op::RemoveItem(name) => Written {
                old: Written::words(&name.name, name.lang),
                new: Written::words(&name.name, name.lang),
                all: false,
            },
            Op::Rename { .. } | Op::Text { .. } | Op::Comment { .. } | Op::MoveComment { .. } => Written {
                old: Vec::new(),
                new: Vec::new(),
                all: true,
            },
            _ => sides(None, None),
        }
    }

    /// True for a statement that names a whole new or removed item or file.
    fn whole(op: &Op) -> bool {
        matches!(op, Op::AddItem(..) | Op::RemoveItem(_) | Op::AddFile { .. } | Op::RemoveFile(_))
    }
}
