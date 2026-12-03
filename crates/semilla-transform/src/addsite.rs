//! The choice of the site of an `add` in the new tree.
//!
//! - A site inside an item that the old scope does not have is no site: that item is added
//!   whole, by its own statement.
//! - With an anchor, when the pattern fits more than one site, the site is the one inside the
//!   new twin of the innermost item that holds the anchor in the old tree.

use semilla_syntax::rs::SyntaxNode;

use crate::eval::Eval;
use crate::intent::{Anchor, Block, ScopeName};
use crate::ops::{Found, Side};
use crate::pattern::{Accept, Holes};
use crate::scope::{ItemScope, Place};

impl Eval<'_> {
    /// The sites of an `add` pattern in the new tree, with no site inside a new item.
    pub(crate) fn add_sites(&self, new: &Block, ctx: &[Place]) -> Result<Vec<Found>, String> {
        let search = |accept: Accept| self.search(new, ctx, (Side::New, Holes::RunsOnly, accept)).map(|(_, found)| found);
        let found = search(Accept::Elem).or_else(|error| search(Accept::Node).or_else(|_| search(Accept::Head)).map_err(|_| error))?;
        let kept: Vec<Found> = found.iter().filter(|f| !self.in_new_item(&ctx[f.place], f)).cloned().collect();
        Ok(if kept.is_empty() { found } else { kept })
    }

    /// The one site of an `add` with an anchor.
    pub(crate) fn anchored_site(&self, new: &Block, anchor: &Anchor, ctx: &[Place]) -> Result<Found, String> {
        let found = self.add_sites(new, ctx)?;
        if let [one] = found.as_slice() {
            return Ok(one.clone());
        }
        let near: Vec<Found> = match self.anchor_item(anchor, ctx) {
            Some((k, (lo, hi))) => found
                .iter()
                .filter(|f| f.place == k && lo <= f.site.lo && f.site.hi <= hi)
                .cloned()
                .collect(),
            None => Vec::new(),
        };
        if let [one] = near.as_slice() {
            return Ok(one.clone());
        }
        let lines: Vec<String> = found
            .iter()
            .map(|f| format!("{:?}", self.site_line(&ctx[f.place], Side::New, f.site.lo)))
            .collect();
        Err(format!(
            "the pattern of line {} fits {} sites in the new tree, at {}, and the item that holds the anchor does not choose one; add tokens to it, or put it in an `in`",
            new.line,
            found.len(),
            lines.join(", ")
        ))
    }

    /// The place index and the new token range of the twin of the innermost named item that
    /// holds the anchor in the old tree.
    fn anchor_item(&self, anchor: &Anchor, ctx: &[Place]) -> Option<(usize, (usize, usize))> {
        let (k, point) = self.anchor_point(anchor, ctx).ok()?;
        let old = self.old_src(&ctx[k]);
        let tok = old.tokens.index_at(point);
        let item = ItemScope::all(old)
            .into_iter()
            .filter(|item| {
                let (lo, hi) = item.range(old);
                lo < tok && tok < hi
            })
            .min_by_key(|item| item.range(old).1 - item.range(old).0)?;
        let (new, scope) = self.src(&ctx[k], Side::New)?;
        let (lo, hi) = item.range(old);
        Eval::twin((old, (lo, hi, item.node.kind())), new, &scope).map(|range| (k, range))
    }

    /// True if a site of the new tree lies inside an item of the scope that a statement makes
    /// whole and that the old scope has no item of that kind and name for. An item that only
    /// gets a new name or a new header from a different statement is no new item.
    fn in_new_item(&self, place: &Place, found: &Found) -> bool {
        let Some((new, scope)) = self.src(place, Side::New) else { return false };
        let old = self.old_src(place);
        let inside = |node: &SyntaxNode| {
            let range = new.tok_range(&semilla_syntax::rs::NodeOrToken::Node(node.clone()));
            range.0 <= found.site.lo && found.site.hi <= range.1 && range != (found.site.lo, found.site.hi) && range != (scope.lo, scope.hi)
        };
        ItemScope::all(new)
            .into_iter()
            .filter(|item| inside(&item.node) && scope.holds(item.range(new)))
            .any(|item| {
                let name = ScopeName {
                    kind: item.kind.to_string(),
                    name: item.name.clone(),
                    within: Vec::new(),
                    pick: crate::renames::Pick::Any,
                };
                let made = (name.kind.clone(), ItemScope::normal_name(&name.kind, &name.name));
                self.trees.made_items.contains(&made) && Eval::items(old, &place.old, &name).is_empty()
            })
    }

    /// The byte after the open bracket of the old partner of a new list, when the new list
    /// holds only the added node (`alone`) or the old list is empty: `fn new() {}` takes
    /// `let m = 1;` in its `{ }`, and more added nodes there take their order from the new tree.
    pub(crate) fn open_list(
        &self,
        place: &Place,
        new: &crate::source::Source,
        (list, alone): (&semilla_syntax::rs::SyntaxNode, bool),
    ) -> Option<usize> {
        let old = self.old_src(place);
        let (lo, hi) = self.old_partner(place, new, list)?;
        let open = old
            .tokens
            .toks
            .get(lo)
            .filter(|tok| hi > lo + 1 && matches!(tok.text.as_str(), "{" | "(" | "["))?;
        (alone || hi == lo + 2).then_some(open.end)
    }
}
