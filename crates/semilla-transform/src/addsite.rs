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
use crate::scope::{ItemScope, Place, Scope};
use crate::source::Source;
use crate::visowner::Owner;

impl Eval<'_> {
    /// The sites of an `add` pattern in the new tree, with no site inside a new item.
    pub(crate) fn add_sites(&self, new: &Block, ctx: &[Place], holes: Holes) -> Result<Vec<Found>, String> {
        let search = |accept: Accept| self.search(new, ctx, (Side::New, holes, accept)).map(|(_, found)| found);
        let found = search(Accept::Elem).or_else(|error| search(Accept::Node).or_else(|_| search(Accept::Head)).map_err(|_| error))?;
        let kept: Vec<Found> = found
            .iter()
            .filter(|f| !self.in_new_item(&ctx[f.place], f) && !self.old_visibility(&ctx[f.place], f))
            .cloned()
            .collect();
        let found = if kept.is_empty() { found } else { kept };
        let added: Vec<Found> = found.iter().filter(|f| !self.old_copy(&ctx[f.place], f)).cloned().collect();
        Ok(if added.is_empty() || added.len() == found.len() { found } else { added })
    }

    /// An error when each site of an `add` with no anchor lies inside an item that a statement
    /// adds whole: that statement states the code already.
    pub(crate) fn stated_by_parent(&self, new: &Block, found: &[Found], ctx: &[Place]) -> Result<(), String> {
        let items: Vec<String> = found.iter().map_while(|f| self.new_item_of(&ctx[f.place], f)).collect();
        // The item that this `add` writes is its own: a site in it is no site of a parent.
        let own = crate::eval::Trees::item_head(&new.text).map(|name| format!("{} {}", name.kind, name.name));
        match items.first() {
            Some(item) if items.len() == found.len() && Some(item) != own.as_ref() => Err(format!(
                "the code of this `add` is inside `{item}`, which a statement adds whole (`add {item}`): that statement states it already; leave this `add` out, or state the parent by its parts"
            )),
            _ => Ok(()),
        }
    }

    /// An error when an `add` with no anchor has more sites in one list of the new tree than
    /// that list has new elements of their tokens. The sites of one group have equal tokens;
    /// the new elements are the nodes of those tokens in the new scope of the owner item, less
    /// the nodes of those tokens in its old scope. So of `(a, _, _)` from `(a, _)`, each `_` is a
    /// site, and only one is new: the statement names its place with an anchor.
    pub(crate) fn one_place_each(&self, new: &Block, found: &[Found], ctx: &[Place]) -> Result<(), String> {
        let mut groups: std::collections::BTreeMap<(usize, usize, Vec<String>), Vec<&Found>> = std::collections::BTreeMap::new();
        for f in found {
            if let Some((list, texts)) = self.site_list(&ctx[f.place], f) {
                groups.entry((f.place, list, texts)).or_default().push(f);
            }
        }
        groups
            .into_iter()
            .filter(|(_, sites)| sites.len() > 1)
            .try_for_each(|((k, _, texts), sites)| self.new_in_group(new, (&ctx[k], &texts), &sites))
    }

    /// The first token of the new list that holds a site as a whole element, and the token
    /// texts of the site.
    fn site_list(&self, place: &Place, found: &Found) -> Option<(usize, Vec<String>)> {
        let (new, _) = self.src(place, Side::New)?;
        let lo = new.snap_start(found.site.lo, found.site.hi);
        let hi = new.snap_end(lo, found.site.hi);
        let list = new.list_of(lo, hi)?;
        let start = new.tok_range(&semilla_syntax::rs::NodeOrToken::Node(list)).0;
        Some((start, new.tokens.toks[lo..hi].iter().map(|tok| tok.text.clone()).collect()))
    }

    /// The check of `one_place_each` for one group of sites of equal tokens in one list.
    fn new_in_group(&self, new: &Block, (place, texts): (&Place, &[String]), sites: &[&Found]) -> Result<(), String> {
        let Some((src, scope)) = self.src(place, Side::New) else { return Ok(()) };
        let lo = src.snap_start(sites[0].site.lo, sites[0].site.hi);
        let hi = src.snap_end(lo, sites[0].site.hi);
        let Some(list) = src.list_of(lo, hi) else { return Ok(()) };
        let Some(kind) = list
            .children()
            .find(|child| src.tok_range(&semilla_syntax::rs::NodeOrToken::Node(child.clone())) == (lo, hi))
            .map(|child| child.kind())
        else {
            return Ok(());
        };
        let new_scope = list
            .ancestors()
            .find_map(|node| ItemScope::of(src, node).map(|item| item.range(src)))
            .unwrap_or((scope.lo, scope.hi));
        let old = self.old_src(place);
        let old_scope = self.owner_scope(place, src, &list);
        let count = |from: &Source, (a, b): (usize, usize)| {
            from.nodes_in(a, b.min(from.tokens.toks.len()))
                .filter(|(x, y, k)| {
                    *k == kind
                        && from.tokens.toks[*x..*y]
                            .iter()
                            .map(|tok| tok.text.as_str())
                            .eq(texts.iter().map(String::as_str))
                })
                .count()
        };
        let added = count(src, new_scope).saturating_sub(count(old, (old_scope.lo, old_scope.hi)));
        if sites.len() <= added {
            return Ok(());
        }
        Err(format!(
            "the pattern of line {} fits {} elements of one list at new line {}, and only {added} of them is new: the other ones equal an old element that stays. With no anchor, an `add` needs one place where its node is new; name the place with `after {{ OLD }}` or `before {{ OLD }}`",
            new.line,
            sites.len(),
            src.tokens.line(src.tokens.toks[lo].start)
        ))
    }

    /// True if the site is a visibility that the old twin of its item has too.
    fn old_visibility(&self, place: &Place, found: &Found) -> bool {
        self.src(place, Side::New).is_some_and(|(new, _)| {
            new.is_visibility(found.site.lo, found.site.hi) && self.kept_visibility(place, new, (found.site.lo, found.site.hi))
        })
    }

    /// The one site of an `add` with an anchor.
    pub(crate) fn anchored_site(&self, new: &Block, anchor: &Anchor, ctx: &[Place], holes: Holes) -> Result<Found, String> {
        let found = self.add_sites(new, ctx, holes)?;
        if let [one] = found.as_slice() {
            return Ok(one.clone());
        }
        let heads: Vec<Found> = found.iter().filter(|f| self.head_of_anchor(anchor, ctx, f)).cloned().collect();
        if let [one] = heads.as_slice() {
            return Ok(one.clone());
        }
        let next: Vec<Found> = found.iter().filter(|f| self.next_to_anchor(anchor, ctx, f)).cloned().collect();
        if let [one] = next.as_slice() {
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

    /// True if the site is a list element of the new tree whose old scope has an element
    /// with equal tokens and with equal neighbor keys: that element is kept, and an `add` of
    /// a second equal node (a second `let src = …;`) names only the new one.
    fn old_copy(&self, place: &Place, found: &Found) -> bool {
        let Some((new, _)) = self.src(place, Side::New) else { return false };
        let (lo, hi) = (found.site.lo, found.site.hi);
        let Some((prev, next, _)) = new.neighbors_in_list(lo, hi) else {
            return false;
        };
        let old = self.old_src(place);
        let want = &new.tokens.toks[lo..hi];
        let width = hi - lo;
        let top = place.old.hi.min(old.tokens.toks.len());
        (place.old.lo..(top + 1).saturating_sub(width)).any(|a| {
            old.tokens.toks[a..a + width].iter().zip(want).all(|(x, y)| x.text == y.text)
                && old.elem_key(a, a + width).is_some()
                && old.neighbors_in_list(a, a + width).is_some_and(|(p, n, _)| p == prev && n == next)
        })
    }

    /// True if the new list element before the site (for `after`) or after it (for
    /// `before`) has the key of the anchor: of two new nodes that the pattern fits (a second
    /// `let src = …;`), the anchor names the one next to it.
    fn next_to_anchor(&self, anchor: &Anchor, ctx: &[Place], found: &Found) -> bool {
        let Some(crate::neighbors::Claim {
            want: crate::neighbors::Want::Next(after, key),
            ..
        }) = self.anchor_claim(anchor, ctx)
        else {
            return false;
        };
        let Some((new, _)) = self.src(&ctx[found.place], Side::New) else {
            return false;
        };
        // A site that ends before the `;` of its statement (`let y = …`) is that statement.
        let lo = new.snap_start(found.site.lo, found.site.hi);
        new.neighbors_in_list(lo, new.snap_end(lo, found.site.hi))
            .is_some_and(|(prev, next, _)| if after { prev == Some(key) } else { next == Some(key) })
    }

    /// True if the site is the visibility of the new twin of the item or the field that starts
    /// at the anchor: a visibility is a part of the head of its owner, so `add { pub } before {
    /// fn f … }` names the visibility of `fn f`, not each `pub` in the scope.
    fn head_of_anchor(&self, anchor: &Anchor, ctx: &[Place], found: &Found) -> bool {
        let Ok((k, point)) = self.anchor_point(anchor, ctx) else { return false };
        let Some((new, scope)) = self.src(&ctx[k], Side::New).filter(|_| k == found.place) else {
            return false;
        };
        let visibility = new.is_visibility(found.site.lo, found.site.hi);
        let old = self.old_src(&ctx[k]);
        let tok = old.past_attrs(old.tokens.index_at(point));
        visibility
            && Owner::at_head(old, tok)
                .and_then(|owner| owner.twin(old, new, &scope))
                .is_some_and(|(a, _)| new.past_attrs(a) == found.site.lo)
    }

    /// The place index and the new token range of the twin of the innermost named item that
    /// holds the anchor in the old tree.
    fn anchor_item(&self, anchor: &Anchor, ctx: &[Place]) -> Option<(usize, (usize, usize))> {
        let (k, point) = self.anchor_point(anchor, ctx).ok()?;
        let old = self.old_src(&ctx[k]);
        let tok = old.tokens.index_at(point);
        let item = ItemScope::all(old)
            .iter()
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
        self.new_item_of(place, found).is_some()
    }

    /// The label of the item of [`Eval::in_new_item`] (`impl { T }`, `fn x`).
    fn new_item_of(&self, place: &Place, found: &Found) -> Option<String> {
        let (new, scope) = self.src(place, Side::New)?;
        let old = self.old_src(place);
        let inside = |node: &SyntaxNode| {
            let range = new.tok_range(&semilla_syntax::rs::NodeOrToken::Node(node.clone()));
            range.0 <= found.site.lo && found.site.hi <= range.1 && range != (found.site.lo, found.site.hi) && range != (scope.lo, scope.hi)
        };
        ItemScope::all(new)
            .iter()
            .filter(|item| inside(&item.node) && scope.holds(item.range(new)))
            .find(|item| {
                let name = ScopeName {
                    kind: item.kind.to_string(),
                    name: item.name.clone(),
                    within: Vec::new(),
                    pick: crate::renames::Pick::Any,
                };
                let made = (name.kind.clone(), ItemScope::normal_name(&name.kind, &name.name));
                self.trees.made_items.contains(&made) && Eval::items(old, &place.old, &name).is_empty()
            })
            .map(|item| match item.kind {
                "impl" => format!("impl {{ {} }}", item.name.trim()),
                kind => format!("{kind} {}", item.name.trim()),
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

impl Eval<'_> {
    /// Of the new items of a name, the ones whose tokens equal no old item of the name in the
    /// scope, when the new side has more items of the name than the old side: `add impl { T }`
    /// names the one new `impl T` block beside other `impl T` blocks.
    pub(crate) fn only_new(&self, name: &ScopeName, ctx: &[Place], found: Vec<(usize, Scope)>) -> Vec<(usize, Scope)> {
        let texts = |src: &Source, item: &Scope| src.tokens.toks[item.lo..item.hi].iter().map(|tok| tok.text.clone()).collect::<Vec<_>>();
        let olds: Vec<Vec<String>> = ctx
            .iter()
            .flat_map(|place| {
                let src = self.old_src(place);
                Eval::items(src, &place.old, name).iter().map(|item| texts(src, item)).collect::<Vec<_>>()
            })
            .collect();
        let fresh: Vec<(usize, Scope)> = found
            .iter()
            .filter(|(k, item)| self.new_src(&ctx[*k]).is_some_and(|src| !olds.contains(&texts(src, item))))
            .copied()
            .collect();
        if found.len() > olds.len() && !fresh.is_empty() { fresh } else { found }
    }
}
