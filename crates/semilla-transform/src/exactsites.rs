//! E3 of the exact rule: the sites of the old pattern of a statement that the diff does not
//! touch. A site is outside the diff when each of its tokens stays at its place (it has a new
//! token, no statement carries it, and no statement removes it) and no edit of a statement
//! holds a token of it. The fits are those of the pattern with each hole, in each Rust file of
//! the old tree, with no scope: a fit as a node and a fit as a list element both count.

use std::collections::BTreeMap;

use crate::exact::Census;
use crate::intent::{Block, Moved, Op, Stmt};
use crate::pattern::{Accept, Elem, Holes, Matcher, Pattern};
use crate::source::Source;
use crate::trace::{Carry, Prov};

pub(crate) struct Outside<'c, 'a> {
    pub(crate) census: &'c Census<'a>,
}

/// One old file: its path, and its source when the check does not read it.
struct OldFile<'s> {
    path: &'s str,
    own: Option<Source>,
}

impl Outside<'_, '_> {
    /// The old pattern of a statement that finds its sites.
    fn pattern(op: &Op) -> Option<&Block> {
        match op {
            Op::Replace { old, .. }
            | Op::Rewrite { old, .. }
            | Op::Remove { old, .. }
            | Op::Wrap { old, .. }
            | Op::Move { old, .. }
            | Op::Extract { old, .. }
            | Op::ExtractLet { old, .. }
            | Op::MoveInto {
                old: Moved::Pattern(old), ..
            } => Some(old),
            _ => None,
        }
    }

    /// For each statement with an old pattern: the count of its sites outside the diff in a
    /// file that it changes, and in a different file.
    pub(crate) fn counts(&self, stmts: &[&Stmt]) -> BTreeMap<usize, (usize, usize)> {
        let patterns: Vec<(usize, Pattern)> = stmts
            .iter()
            .filter_map(|stmt| Some((stmt.id, Pattern::parse(&Outside::pattern(&stmt.op)?.text, Holes::Strict).ok()?)))
            .filter(|(_, pattern)| pattern.elems.iter().any(|elem| matches!(elem, Elem::Tok(_))))
            .collect();

        let (old, _) = self.census.trees;
        let files: Vec<OldFile> = old
            .texts
            .iter()
            .filter(|(path, _)| std::path::Path::new(path.as_str()).extension().is_some_and(|ext| ext == "rs"))
            .filter_map(|(path, text)| {
                let read = self.census.source(true, path).is_some();
                let own = (!read && patterns.iter().any(|(_, pattern)| Outside::may_fit(pattern, text))).then(|| Source::parse(text));
                (read || own.is_some()).then_some(OldFile { path, own })
            })
            .collect();
        patterns
            .iter()
            .map(|(id, pattern)| {
                let counts = files.iter().map(|file| (self.touches(*id, file.path), self.fits(pattern, file)));
                let (mine, other) = counts.fold(
                    (0, 0),
                    |(mine, other), (touched, n)| if touched { (mine + n, other) } else { (mine, other + n) },
                );
                (*id, (mine, other))
            })
            .collect()
    }

    /// False when the text does not hold a token of the pattern outside its holes: the
    /// pattern then fits nowhere in it.
    fn may_fit(pattern: &Pattern, text: &str) -> bool {
        pattern.elems.iter().all(|elem| match elem {
            Elem::Tok(tok) => text.contains(tok.as_str()),
            Elem::Hole(..) | Elem::Run(_) => true,
        })
    }

    /// True when the statement has an edit in the old file.
    fn touches(&self, id: usize, path: &str) -> bool {
        let edits = self.census.pairs.map.edits.get(path);
        edits.is_some_and(|edits| edits.iter().any(|edit| edit.2 == id))
    }

    /// The count of the fits of a pattern in an old file that the diff does not touch.
    fn fits(&self, pattern: &Pattern, file: &OldFile) -> usize {
        let Some(src) = file.own.as_ref().or_else(|| self.census.source(true, file.path)) else {
            return 0;
        };
        if !Outside::may_fit(pattern, &src.tokens.text) {
            return 0;
        }
        let limit = src.tokens.toks.len();
        let sites: std::collections::BTreeSet<(usize, usize)> = [Accept::Node, Accept::Elem]
            .into_iter()
            .flat_map(|accept| Matcher::new(src, pattern, (limit, accept)).sites(0))
            .map(|site| (site.lo, site.hi))
            .collect();
        let read = file.own.is_none();
        sites.into_iter().filter(|site| !read || self.untouched(file.path, src, *site)).count()
    }

    /// True when each token of a site of a file that the check reads stays, and no edit holds
    /// a token of it.
    fn untouched(&self, path: &str, src: &Source, (lo, hi): (usize, usize)) -> bool {
        let map = &self.census.pairs.map;
        let (start, end) = src.tokens.bytes(lo, hi);
        let edited = map
            .edits
            .get(path)
            .is_some_and(|edits| edits.iter().any(|edit| edit.0 < end && start < edit.1));
        let stays = |i: usize| match &map.images[path].0[i] {
            Some((file, k)) => matches!(&map.toks[file].0[*k], Prov::Old { carry: Carry::None, .. }),
            None => false,
        };
        !edited && (lo..hi).all(stays)
    }
}
