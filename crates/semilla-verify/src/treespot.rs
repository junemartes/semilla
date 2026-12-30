//! [R142-3] The spotlights of a step with a tree intent file. Each pair of code of the file is a
//! changed place; the record of the compiler for the tree of each side says why the code at the
//! place needs the attention of the reviewer:
//!
//! - `unsafe code`: an `unsafe` block meets the place, or the place has the name of an `unsafe`
//!   item;
//! - `cfg attribute`: the compiler evaluated a `cfg` or a `cfg_attr` attribute in the place (a
//!   `cfg(test)` only selects test code);
//! - `inactive code`: a unit compiles the file, no definition that the compiler built holds the
//!   place, and an item that holds the place has a false `cfg`.
//!
//! [R142-8] A pair outside the body of a definition that a different crate can use gives the line
//! `public API`.
//!
//! The spotlight names the statements of its pair. No edit of the syntax diff of Semilla is read.

use semilla_core::namerec::NameIndex;
use semilla_core::places::{Lines, PairPlaces};
use semilla_core::treejudge::TreeSpotlight;
use semilla_syntax::Workspace;
use semilla_syntax::rs;

/// One place of a pair of code on one side.
struct PairAt<'p> {
    pair: &'p PairPlaces,
    place: &'p Lines,
    start: usize,
    end: usize,
}

impl PairAt<'_> {
    /// The reasons of the spotlight of the place by the record of its side.
    fn reasons(&self, ws: &Workspace, names: &NameIndex) -> Vec<String> {
        let file = self.place.file.as_str();
        let mut found = Vec::new();
        if names.unsafe_in(file, self.start, self.end) {
            found.push("unsafe code".to_string());
        }
        if names.cfgs_in(file, self.start, self.end).any(|cfg| cfg.text != "test") {
            found.push("cfg attribute".to_string());
        }
        found.extend(self.inactive(ws, names));
        found
    }

    /// [R142-8] The public API line: the innermost definition that is not a module, whose place
    /// holds the place of the pair outside its body, and that a different crate can use (the
    /// effective visibility of the compiler).
    fn api(&self, ws: &Workspace, names: &NameIndex) -> Option<String> {
        let file = self.place.file.as_str();
        let text = ws.rust_files.get(file)?;
        let body_start = |path: &str| {
            let body = ws.items.get(path)?.body.as_ref()?;
            semilla_core::namerec::offset(text, body.start.0, body.start.1)
        };
        let holder = names
            .defs_in(file)
            .filter(|def| def.kind != "module")
            .filter(|def| def.span.is_some_and(|(start, end)| start <= self.start && self.end <= end))
            .min_by_key(|def| def.span.map_or(0, |(start, end)| end - start))
            .filter(|def| def.public && body_start(&def.path).is_none_or(|start| self.end <= start));
        // A pair that adds, removes, or carries a whole item holds the name of its definition.
        let holding_name = || {
            names
                .defs_in(file)
                .filter(|def| def.kind != "module" && def.public)
                .filter(|def| def.ident.is_some_and(|(start, end)| self.start <= start && end <= self.end))
                .max_by_key(|def| def.span.map_or(0, |(start, end)| end - start))
        };
        holder
            .or_else(holding_name)
            .map(|def| format!("`{}` changes, and a different crate can use it", def.path))
    }

    /// The reason "inactive code" with the false `cfg` that removes the place.
    fn inactive(&self, ws: &Workspace, names: &NameIndex) -> Option<String> {
        let file = self.place.file.as_str();
        if names.place_units(file, self.start, self.end).is_none() || names.built(file, self.start, self.end) {
            return None;
        }
        let text = ws.rust_files.get(file)?;
        let lines = rs::Lines::new(text);
        ws.items
            .values()
            .filter(|item| item.file == file)
            .filter_map(|item| ws.item_place(item))
            .filter(|(_, start, end)| *start <= self.start && self.end <= *end)
            .flat_map(|(_, start, _)| names.cfgs_in(file, start, self.start).filter(|cfg| !cfg.value).collect::<Vec<_>>())
            .min_by_key(|cfg| cfg.start)
            .map(|cfg| {
                format!(
                    "inactive code: no checked configuration compiles the code (`#[{}({})]` at {file}:{})",
                    cfg.kind,
                    cfg.text,
                    lines.pos(cfg.start).0
                )
            })
    }
}

/// The spotlights of the pairs of code of a step.
pub(crate) struct TreeSpots<'s> {
    pub(crate) sides: [&'s Workspace; 2],
    pub(crate) pairs: &'s [PairPlaces],
}

impl TreeSpots<'_> {
    /// Each spotlight, one for each reason and each set of statements: the place of the new
    /// side, else of the old side.
    pub(crate) fn spotlights(&self) -> Vec<TreeSpotlight> {
        let mut found: Vec<TreeSpotlight> = self
            .pairs
            .iter()
            .filter(|pair| pair.code)
            .flat_map(|pair| {
                pair.places.iter().zip(&pair.bytes).map(move |(place, (start, end))| PairAt {
                    pair,
                    place,
                    start: *start,
                    end: *end,
                })
            })
            .flat_map(|at| self.of(&at))
            .collect();
        found.sort_by(|a, b| (&a.statements, &a.kind, &a.why, a.place.old).cmp(&(&b.statements, &b.kind, &b.why, b.place.old)));
        found.dedup_by(|a, b| a.statements == b.statements && a.kind == b.kind && a.why == b.why);
        found
    }

    /// The spotlights of one place of a pair.
    fn of(&self, at: &PairAt) -> Vec<TreeSpotlight> {
        let ws = self.sides[usize::from(!at.place.old)];
        let Some(names) = ws.names.get() else {
            return Vec::new();
        };
        let spotlights = at.reasons(ws, &names).into_iter().map(|why| ("spotlight", why));
        spotlights
            .chain(at.api(ws, &names).map(|why| ("public API", why)))
            .map(|(kind, why)| TreeSpotlight {
                statements: at.pair.statements.clone(),
                place: at.place.clone(),
                kind: kind.to_string(),
                why,
            })
            .collect()
    }
}
