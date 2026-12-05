//! The items of a symbol link (design 44): the flags of a symbol that the driver records, and
//! the item of a place.
//!
//! The item of a symbol is the smallest item of its side whose range contains the place of the
//! definition (`Places`). The member of an `impl` or a trait has its container (`enclosing`).

use std::cell::RefCell;
use std::collections::BTreeMap;

use semilla_syntax::rs;
use semilla_syntax::tree::Pos;
use semilla_syntax::{ItemKind, Workspace};

use crate::Sym;

/// A symbol of the value of a constant or a static: rustc evaluates it at compile time.
pub const EVALUATED: u8 = 1;
/// A symbol of the body of a `const fn`: it counts only when a constant evaluates the function.
pub const BODY: u8 = 2;
/// The self type of an `impl`.
pub const SELF_TYPE: u8 = 4;
/// A target of a `use` item.
pub const USE_TARGET: u8 = 8;
/// The name that a `use` item imports (a symbol with no place).
pub const USE_NAME: u8 = 16;

/// The most steps of a chain of definitions (Decided by Claude, design 44).
pub const MAX_DEPTH: usize = 4;

/// The places of the items of each side: the start, the end, and the path.
type ItemPlaces = [BTreeMap<String, Vec<(Pos, Pos, String)>>; 2];

/// The items of the two sides of a step by their places in the source: the item of a symbol is
/// the smallest item of its side whose range contains the place of the definition.
pub(crate) struct Places<'a> {
    sides: [&'a Workspace; 2],
    /// The items of each side by file: the start, the end, and the path.
    items: ItemPlaces,
    lines: RefCell<[BTreeMap<String, Option<rs::Lines>>; 2]>,
}

/// The smallest item of one of the kinds whose range holds `item` in its file: the `impl` or the
/// trait of a member.
pub(crate) fn enclosing<'w>(ws: &'w Workspace, item: &semilla_syntax::Item, kinds: &[ItemKind]) -> Option<&'w semilla_syntax::Item> {
    ws.items
        .values()
        .filter(|other| {
            kinds.contains(&other.kind)
                && other.file == item.file
                && other.path != item.path
                && (other.line_start, other.col_start) <= (item.line_start, item.col_start)
                && (item.line_end, item.col_end) <= (other.line_end, other.col_end)
        })
        .min_by_key(|other| other.line_end - other.line_start)
}

impl<'a> Places<'a> {
    /// The items of the two sides by file, the smallest item first.
    pub(crate) fn new(sides: [&'a Workspace; 2]) -> Places<'a> {
        let items: ItemPlaces = sides.map(|ws| {
            let mut by_file: BTreeMap<String, Vec<(Pos, Pos, String)>> = BTreeMap::new();
            for item in ws.items.values() {
                by_file.entry(item.file.clone()).or_default().push((
                    (item.line_start, item.col_start),
                    (item.line_end, item.col_end),
                    item.path.clone(),
                ));
            }
            // The smallest item first: the fewest lines, then the fewest columns.
            for list in by_file.values_mut() {
                list.sort_by_key(|(start, end, path)| (end.0 - start.0, end.1.abs_diff(start.1), path.clone()));
            }
            by_file
        });
        Places {
            sides,
            items,
            lines: RefCell::new([BTreeMap::new(), BTreeMap::new()]),
        }
    }

    /// The positions of a byte range of a file on one side.
    fn positions(&self, side: usize, place: &crate::MirPlace) -> Option<(Pos, Pos)> {
        let mut lines = self.lines.borrow_mut();
        let found = lines[side]
            .entry(place.0.clone())
            .or_insert_with(|| self.sides[side].rust_files.get(&place.0).map(|text| rs::Lines::new(text)));
        let found = found.as_ref()?;
        (place.2 <= found.text().len() && place.1 <= place.2).then(|| (found.pos(place.1), found.pos(place.2)))
    }

    /// The path of the smallest item of a side that contains the place of a symbol.
    pub(crate) fn item_of(&self, side: usize, symbol: &Sym) -> Option<String> {
        let place = symbol.place.as_ref()?;
        let (start, end) = self.positions(side, place)?;
        let list = self.items[side].get(&place.0)?;
        list.iter()
            .find(|(from, to, _)| *from <= start && end <= *to)
            .or_else(|| list.iter().find(|(from, to, _)| *from <= start && start < *to))
            .map(|(_, _, path)| path.clone())
    }

    /// The `impl` blocks and the traits of a side that contain the place of a symbol: the
    /// container of a method gives its self type and its generics.
    pub(crate) fn containers(&self, side: usize, symbol: &Sym) -> Vec<String> {
        let Some((place, (start, end))) = symbol.place.as_ref().and_then(|place| Some((place, self.positions(side, place)?))) else {
            return Vec::new();
        };
        let container = |path: &String| {
            self.sides[side]
                .items
                .get(path)
                .is_some_and(|item| matches!(item.kind, ItemKind::Impl | ItemKind::Trait))
        };
        self.items[side]
            .get(&place.0)
            .into_iter()
            .flatten()
            .filter(|(from, to, path)| *from <= start && end <= *to && container(path))
            .map(|(_, _, path)| path.clone())
            .collect()
    }
}
