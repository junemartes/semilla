//! A replacement can receive old code at a named hole in its new text.
//! The move and the replacement share the same import. Other named holes keep their
//! old tokens, including edits that run inside those tokens.

use std::collections::BTreeMap;

use crate::edits::Part;
use crate::eval::Eval;
use crate::intent::{Block, Entry, HOLE_KIND, Op};
use crate::ops::{NewHoles, Side};
use crate::pattern::{Holes, Pattern, Site};
use crate::scope::Place;
use crate::trace::SiteHoles;

#[derive(Default)]
pub(crate) struct PairImports<'a>(BTreeMap<&'a str, usize>);

pub(crate) struct ImportedParts {
    pub(crate) destinations: Vec<(String, String, usize, usize)>,
    pub(crate) parts: Vec<Part>,
    pub(crate) holes: NewHoles,
}

impl<'a> PairImports<'a> {
    /// File and item scopes keep the same receiving statement. A nested statement owns
    /// the holes in its own new text.
    pub(crate) fn from_inner(entries: &'a [Entry]) -> Result<Self, String> {
        let mut imports = Self::default();
        imports.collect(entries)?;
        Ok(imports)
    }

    fn collect(&mut self, entries: &'a [Entry]) -> Result<(), String> {
        entries.iter().try_for_each(|entry| match entry {
            Entry::Bind { body, .. } | Entry::Files { body, .. } | Entry::In { body, .. } | Entry::Step { body, .. } => self.collect(body),
            Entry::Stmt(stmt) => {
                if let Op::MoveInto { into, .. } = &stmt.op
                    && let [hole] = into.as_slice()
                    && hole.kind == HOLE_KIND
                    && self.0.insert(&hole.name, stmt.id).is_some()
                {
                    return Err(format!("two moves fill the same replacement hole `${}`", hole.name));
                }
                Ok(())
            }
            Entry::Error { .. } => Ok(()),
        })
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(crate) fn contains(&self, stmt: usize) -> bool {
        self.0.values().any(|id| *id == stmt)
    }

    /// The new tree fixes the destination of each import. Replaying the old export then
    /// checks its contents, also when the move edits the code that it carries.
    pub(crate) fn bind(&self, eval: &Eval<'_>, place: &Place, old: &Site, block: &Block) -> Result<ImportedParts, String> {
        let probe = Place {
            new: place
                .new
                .or_else(|| eval.file_place(eval.trees.old_path(&place.new_file)).and_then(|file| file.new)),
            ..place.clone()
        };
        let (_, found) = eval.one_elem(block, std::slice::from_ref(&probe), (Side::New, Holes::Text))?;
        let site = found.site;
        let new = eval.new_src(&probe).expect("a new site belongs to a new source");
        let mut destinations: Vec<(String, String, usize, usize)> = Vec::new();
        let mut parts = Vec::new();
        let mut at = 0;
        for (lo, hi, name) in Pattern::spans(&block.text, block.lang)? {
            parts.push(Part::Text(block.text[at..lo].to_string()));
            at = hi;
            if name == "$" {
                parts.push(Part::Text("$".into()));
                continue;
            }
            let bind = site
                .binds
                .iter()
                .find(|bind| bind.name == name)
                .ok_or("the replacement hole has no new site")?;
            let old_bind = old.binds.iter().find(|from| from.name == name && !from.name.starts_with(".."));
            let part = match (self.0.get(name.as_str()), old_bind) {
                (Some(stmt), None) if !destinations.iter().any(|(hole, ..)| hole == &name) => {
                    destinations.push((name, place.new_file.clone(), bind.lo, bind.hi));
                    Part::Import(*stmt)
                }
                (Some(_), _) => return Err(format!("the move needs one new occurrence of `${name}` and no old binding of it")),
                (None, Some(from)) => {
                    let (lo, hi) = Eval::hole_bytes(eval.old_src(place), old, from);
                    Part::Old(lo, hi)
                }
                (None, None) if name.starts_with("..") => {
                    let (lo, hi) = Eval::hole_bytes(new, &site, bind);
                    Part::Text(new.tokens.text[lo..hi].to_string())
                }
                _ => return Err(format!("no old binding or move supplies the replacement hole `${name}`")),
            };
            parts.push(part);
        }
        if let Some(name) = self.0.keys().find(|name| !destinations.iter().any(|(hole, ..)| hole == *name)) {
            return Err(format!("no hole `${name}` in the NEW of the replacement"));
        }
        parts.push(Part::Text(block.text[at..].to_string()));
        let holes = (
            site.binds.iter().map(|bind| (bind.lo, bind.hi)).collect(),
            SiteHoles::runs(&site),
            (site.lo, site.hi),
            new.tokens.toks[site.lo].start,
        );
        Ok(ImportedParts { destinations, parts, holes })
    }
}
