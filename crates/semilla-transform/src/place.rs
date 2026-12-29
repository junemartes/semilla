//! The added and the moved nodes: their text and their place in the old tree.
//!
//! An added node is found in the new tree; its text is the text of the new tree. Its place is
//! where the new tree has it: after the old partner of the nearest element before it that has
//! one, or else before the old partner of the nearest element after it, or else at the start
//! of the scope when its list is the whole scope. A partner is the item of the same kind and name,
//! or else the one node of the same kind with equal tokens in the scope.

use std::collections::BTreeSet;

use semilla_syntax::rs::{NodeOrToken, SyntaxKind};

use crate::edits::{Edit, Part};
use crate::eval::{Done, Eval};
use crate::intent::{Anchor, Block, Entry, ScopeName};
use crate::keptcomment::Head;
use crate::neighbors::{Claim, Origin, Want};
use crate::ops::{Found, Side};
use crate::pattern::{Holes, Pattern};
use crate::scope::{ItemScope, Place, Scope};
use crate::source::Source;
use crate::visowner::Owner;

/// The old name tokens that an added item takes, and the message when they keep the name.
type Taken = Option<(Vec<(usize, usize)>, String)>;

/// The old partner of a neighbor that gives the place of an added node: its old byte range,
/// true when the node goes after it, and the key of the neighbor in the new tree.
pub(crate) type Partner = ((usize, usize), bool, crate::neighbors::Key);

/// A node of the new tree that a statement adds: its place index and its token range.
pub(crate) struct Added {
    pub(crate) place: usize,
    pub(crate) lo: usize,
    pub(crate) hi: usize,
}

impl Eval<'_> {
    pub(crate) fn add(&mut self, id: usize, new: &Block, (at, inner): (Option<&Anchor>, &[Entry]), ctx: &[Place]) -> Result<Done, String> {
        let comments_only = Pattern::parse(&new.text, new.lang, Holes::RunsOnly).is_ok_and(|pattern| pattern.elems.is_empty());
        if let (Some(anchor), true) = (at, comments_only) {
            let (k, point) = self.anchor_point(anchor, ctx)?;
            let order = self.comment_order(anchor, &new.text, ctx);
            let edit = Eval::insert(&ctx[k], point, (vec![Part::Text(new.text.clone())], order, None), id);
            return Ok((vec![edit], vec![(ctx[k].file.clone(), self.old_src(&ctx[k]).tokens.line(point))]));
        }
        // With inner statements, a `$x` of NEW is a hole that an inner move fills.
        let holes = if inner.is_empty() { Holes::RunsOnly } else { Holes::Text };
        let found = if let Some(anchor) = at {
            vec![self.anchored_site(new, anchor, ctx, holes)?]
        } else {
            let found = self.add_sites(new, ctx, holes)?;
            self.stated_by_parent(new, &found, ctx)?;
            self.one_place_each(new, &found, ctx)?;
            found
        };
        let done = found
            .iter()
            .map(|found| {
                let added = Added {
                    place: found.place,
                    lo: found.site.lo,
                    hi: found.site.hi,
                };
                self.add_found(id, &added, at, ctx)
            })
            .collect::<Result<Vec<Done>, String>>()?;
        self.fill_holes(inner, &found, ctx)?;
        Ok(done.into_iter().fold((Vec::new(), Vec::new()), |(mut edits, mut sites), (more, lines)| {
            edits.extend(more);
            sites.extend(lines);
            (edits, sites)
        }))
    }

    /// The order of a new comment in the new tree, so that it takes its place among the other
    /// nodes that statements put into one gap. The comment is the unit of equal text next to
    /// the new twin of the anchor, on the side of the anchor; with no twin, the one unit of
    /// equal text in the new scope. `None` when no one unit is found.
    fn comment_order(&self, anchor: &Anchor, text: &str, ctx: &[Place]) -> Option<usize> {
        let (Anchor::After(block) | Anchor::Before(block)) = anchor else {
            return None;
        };
        let found = self.anchor_site(block, ctx).ok()?;
        let place = &ctx[found.place];
        let (new, scope) = self.src(place, Side::New)?;
        let old = self.old_src(place);
        let norm = |text: &str| text.lines().map(str::trim).collect::<Vec<_>>().join("\n");
        let (lo, hi) = (scope.lo.min(new.tokens.toks.len()), scope.hi.min(new.tokens.toks.len()));
        let (first, last) = new.tokens.bytes(lo, hi);
        let units: Vec<(usize, usize)> = new
            .tokens
            .comment_units()
            .into_iter()
            .filter(|(start, end)| first <= *start && *end <= last && norm(&new.tokens.text[*start..*end]) == norm(text))
            .collect();
        let lo = old.snap_start(found.site.lo, found.site.hi);
        let hi = old.snap_end(lo, found.site.hi);
        let kind = old.nodes_at(lo).iter().rfind(|(end, _)| *end == hi).map(|(_, kind)| *kind)?;
        let twin = Eval::twin((old, (lo, hi, kind)), new, &scope).map(|(a, b)| new.tokens.bytes(new.past_attrs(a), b));
        let unit = match (twin, matches!(anchor, Anchor::After(_))) {
            (Some((_, end)), true) => units.iter().find(|(start, _)| *start >= end).copied(),
            (Some((start, _)), false) => units.iter().rfind(|(_, stop)| *stop <= start).copied(),
            (None, _) => (units.len() == 1).then(|| units[0]),
        }?;
        Some(Edit::comment_order(new.tokens.index_at(unit.1)))
    }

    /// The edits of `add KIND NAME`: an `add` applies at each site, and the site of a named item
    /// is the one item of the name in a file. So a scope of several files (`file "A", "B"`) adds
    /// the one new item of the name in each file that has one; a file with two such items needs
    /// a narrower scope. With an anchor, the anchor names the one place.
    pub(crate) fn add_item(&mut self, id: usize, (name, at): (&ScopeName, Option<&Anchor>), ctx: &[Place]) -> Result<Done, String> {
        // A scope after the name (`add fn x in impl { B }`) names old code, as `in` does.
        let narrowed = self.narrow(&name.within, ctx)?;
        let ctx = if name.within.is_empty() { ctx } else { &narrowed[..] };
        let files: std::collections::BTreeSet<&String> = ctx.iter().map(|place| &place.new_file).collect();
        // An anchor names one place, also in a different file.
        if files.len() < 2 || at.is_some() {
            return self.add_item_in(id, (name, at), ctx);
        }
        let parts: Vec<Vec<Place>> = files
            .into_iter()
            .map(|file| ctx.iter().filter(|place| place.new_file == *file).cloned().collect())
            .filter(|part: &Vec<Place>| !self.new_items_in(name, part).is_empty())
            .collect();
        if parts.is_empty() {
            return self.add_item_in(id, (name, at), ctx);
        }
        parts.iter().try_fold((Vec::new(), Vec::new()), |(mut edits, mut lines), part| {
            let (more, sites) = self.add_item_in(id, (name, at), part)?;
            edits.extend(more);
            lines.extend(sites);
            Ok((edits, lines))
        })
    }

    fn add_item_in(&mut self, id: usize, (name, at): (&ScopeName, Option<&Anchor>), ctx: &[Place]) -> Result<Done, String> {
        let (k, item) = self.new_item(name, ctx)?;
        let added = Added {
            place: k,
            lo: item.lo,
            hi: item.hi,
        };
        self.add_found(id, &added, at, ctx)
    }

    /// The one item of a name in the new side of a scope, when the old side has none.
    pub(crate) fn new_item(&self, name: &ScopeName, ctx: &[Place]) -> Result<(usize, Scope), String> {
        let found = self.new_items_in(name, ctx);
        let found = if found.len() > 1 { self.only_new(name, ctx, found) } else { found };
        let found = ItemScope::only_defined(found, |(k, item)| Some((self.new_src(&ctx[*k])?, *item)));
        let [(k, item)] = found.as_slice() else {
            return Err(format!(
                "the new tree has {} items `{} {}` in the scope; one is needed",
                found.len(),
                name.kind,
                name.name.trim()
            ));
        };
        Ok((*k, *item))
    }

    /// The items of a name in the new side of a scope, each one time.
    fn new_items_in(&self, name: &ScopeName, ctx: &[Place]) -> Vec<(usize, Scope)> {
        let mut found: Vec<(usize, Scope)> = ctx
            .iter()
            .enumerate()
            .flat_map(|(k, place)| match self.src(place, Side::New) {
                Some((src, scope)) => Eval::named_nodes(src, &scope, name).into_iter().map(|item| (k, item)).collect(),
                None => Vec::new(),
            })
            .collect();
        if name.within.last().is_some_and(|scope| scope.kind == "file") && found.len() > 1 {
            found.retain(|(k, item)| self.new_src(&ctx[*k]).is_some_and(|src| Eval::top_level(src, item)));
        }
        // An item of the new tree counts once: the first place that holds it wins.
        let mut seen = std::collections::BTreeSet::new();
        found.retain(|(k, item)| seen.insert((ctx[*k].new_file.clone(), item.lo, item.hi)));
        found
    }

    /// An error when the old scope has an item of a name: a copy cannot take an old name.
    pub(crate) fn not_in_old(&self, place: &Place, name: &ScopeName) -> Result<(), String> {
        if self.moved(name) {
            return Ok(());
        }
        let Some(old) = Eval::items(self.old_src(place), &place.old, name).first().copied() else {
            return Ok(());
        };
        Err(format!(
            "the old tree has {} `{}` at line {} already; write `replace {} …` for a changed item",
            name.kind,
            name.name.trim(),
            self.site_line(place, Side::Old, old.lo).1,
            name.kind
        ))
    }

    /// A new body of a function that the old tree declares with no body (`fn f(&self);`):
    /// the body takes the place of the `;`.
    fn new_body(&self, id: usize, added: &Added, ctx: &[Place]) -> Option<Done> {
        let place = &ctx[added.place];
        let new = self.new_src(place)?;
        let body = new.node_of((added.lo, added.hi), SyntaxKind::BLOCK_EXPR)?;
        let item = ItemScope::of(new, body.parent().filter(|node| node.kind() == SyntaxKind::FN)?)?;
        let old = self.old_src(place);
        let decl = ItemScope::all(old).iter().find(|candidate| {
            let (lo, hi) = candidate.range(old);
            candidate.kind == "fn" && candidate.name == item.name && place.old.lo <= lo && hi <= place.old.hi && old.tokens.toks[hi - 1].text == ";"
        })?;
        let semi = decl.range(old).1 - 1;
        let (start, end) = old.tokens.bytes(semi, semi + 1);
        let text = format!(
            " {}",
            &new.tokens.text[new.tokens.toks[added.lo].start..new.tokens.toks[added.hi - 1].end]
        );
        let edit = Edit {
            file: place.file.clone(),
            start,
            end,
            stmt: id,
            parts: vec![Part::Text(text)],
            order: None,
            origin: None,
            claim: None,
        };
        Some((vec![edit], vec![self.site_line(place, Side::New, added.lo)]))
    }

    pub(crate) fn add_found(&mut self, id: usize, added: &Added, at: Option<&Anchor>, ctx: &[Place]) -> Result<Done, String> {
        if let Some(done) = at.is_none().then(|| self.new_body(id, added, ctx)).flatten() {
            return Ok(done);
        }
        let place = &ctx[added.place];
        let src = self.new_src(place).ok_or("the new tree has no such file")?;
        let lo = src.snap_start(added.lo, added.hi);
        let hi = Eval::with_end(src, (lo, src.snap_end(lo, added.hi)));
        // A visibility is a part of the head of its owner: the docs and the comments above the
        // owner stay with the owner, so the text of the visibility starts at its first token.
        let start = if src.is_visibility(lo, hi) {
            src.tokens.toks[lo].start
        } else {
            src.own_lead(lo, hi)
        };
        let text = src.tokens.text[start..src.trail(hi, false)].to_string();
        // An attribute is a part of the element after it: it takes no separator of the list.
        let comma = (src.in_comma_list(lo, hi) && !src.attrs_only(lo, hi)).then_some(src.own_comma(lo, hi));
        let taken = self.not_kept(place, src, (lo, hi))?;
        let mut partner = None;
        let (k, point) = match at {
            // In a new file, the anchor fits the moved text, and the place is where the new
            // tree has the node among the moved nodes.
            Some(anchor) if self.trees.added.contains(&place.file) => {
                self.anchor_point(anchor, ctx)
                    .map_err(|error| format!("the anchor fits no one node of the code that moves into \"{}\": {error}", place.new_file))?;
                (added.place, self.place_of(place, src, (lo, hi))?)
            }
            Some(anchor) => self.anchor_point(anchor, ctx)?,
            None if src.is_visibility(lo, hi) => (added.place, self.head_point(place, src, lo)?),
            None => match self.place_and_partner(place, src, (lo, hi)) {
                Ok((point, found)) => {
                    partner = found;
                    (added.place, point)
                }
                Err(message) => (added.place, self.prefix_point(place, src, (lo, hi)).ok_or(message)?),
            },
        };
        let claim = match at {
            Some(anchor) if !self.trees.added.contains(&place.file) => self.anchor_claim(anchor, ctx),
            _ => Eval::partner_claim(partner),
        };
        let old = self.old_src(&ctx[k]);
        let full = text.len();
        let end_comment = at.is_none().then(|| self.under_end_comment(&ctx[k], point, (src, lo), &text)).flatten();
        let (point, text) = match (at, end_comment) {
            (Some(Anchor::After(_)), _) => (point, text),
            (_, Some(rest)) => (point, rest),
            _ if self.owner_stays(&ctx[k], point) && !self.comment_goes(old, point) => {
                Eval::under_kept_comment((old, &self.trees.comment_edits), point, (src, lo, hi), text)
            }
            _ => (point, text),
        };
        let (point, text) = match at {
            Some(Anchor::After(_)) => (point, text),
            _ => self.under_kept_docs(&ctx[k], point, (src, lo, hi), text),
        };
        let node = src.tokens.toks[lo].start - start;
        let kept_head = (text.len() == full && text.len() > node && comma.is_none())
            .then(|| Head::of(id, (old, &ctx[k].file, point), (src, hi), (&text, node)))
            .flatten();
        // A visibility is a part of the item head: it goes after the docs and the attributes.
        let head = src.is_visibility(lo, hi) && matches!(at, Some(Anchor::Before(_)));
        let point = if head {
            let first = old.past_attrs(old.tokens.index_at(point));
            old.tokens.toks.get(first).map_or(point, |tok| tok.start)
        } else {
            point
        };
        // A leaf next to a leaf of a `use` tree with no braces makes a group of the two.
        let group = comma
            .and_then(|_| old.bare_use_leaf(point))
            .map(|leaf| Source::group_parts(leaf, Part::Text(text.clone())));
        let (parts, brace) = match group {
            Some((parts, brace)) => (parts, Some(brace)),
            // An alternative whose text writes its own `|` takes no other one.
            None if comma.is_none()
                && src.alternative(lo, hi)
                && !src
                    .tokens
                    .toks
                    .get(lo.wrapping_sub(1))
                    .is_some_and(|tok| tok.text == "|" && tok.start >= start) =>
            {
                (old.alternative_join(point, Part::Text(text)), None)
            }
            None => (Eval::join(old, point, comma, Part::Text(text)), None),
        };
        let origin = Eval::origin(place, src, (lo, hi));
        if let (Some((_, message)), true) = (&taken, origin.is_none() || ctx[k].file != place.file) {
            return Err(message.clone());
        }
        let origin = origin.map(|origin| Origin { taken, ..origin });
        let mut edit = Eval::insert(&ctx[k], point, (parts, Some(Edit::node_order(lo)), origin), id);
        edit.claim = claim;
        let braces = brace.map(|(at, text)| Eval::insert(&ctx[k], at, (vec![Part::Text(text.to_string())], None, None), id));
        self.heads.extend(kept_head);
        if let Some(open) = comma.and_then(|_| old.group_at(point)) {
            self.use_leaves.push(crate::usegroup::UseLeaf {
                place: ctx[k].clone(),
                open,
                stmt: id,
                removed: None,
                sep: None,
            });
        }
        Ok((std::iter::once(edit).chain(braces).collect(), vec![self.site_line(place, Side::New, lo)]))
    }

    /// True if the old node that starts at the first token at or after byte `point` has a
    /// twin in the new tree: the owner of a comment above it stays, so the comment can become
    /// the comment of a new node. A removed owner takes its comment with it.
    pub(crate) fn owner_stays(&self, place: &Place, point: usize) -> bool {
        let old = self.old_src(place);
        let at = old.tokens.index_at(point);
        let Some((new, scope)) = self.src(place, Side::New) else { return false };
        let outer = old.nodes_at(at).iter().max_by_key(|(end, _)| *end).copied();
        outer.is_some_and(|(end, kind)| Eval::twin((old, (at, end, kind)), new, &scope).is_some())
    }

    /// The text of an added node with no copy of its plain comments above it, when they are the
    /// comment at the end of the line of the old element before the node, and that element
    /// stays (it has a twin in the new tree). The comment then stays where it is, and in the new
    /// tree it is the comment above the added node: the token after it is the added node in the
    /// two texts, so it is one comment, not two. The new tree must not have that comment after
    /// the element before too. `None` when the rule does not apply.
    fn under_end_comment(&self, place: &Place, point: usize, (new, lo): (&Source, usize), text: &str) -> Option<String> {
        let old = self.old_src(place);
        let prev = old.tokens.toks.iter().rposition(|tok| tok.end <= point)?;
        let words = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
        let lead = new.own_lead(lo, lo + 1);
        let lead_len = new.tokens.toks[lo].start - lead;
        let new_lead = words(text.get(..lead_len)?);
        let end = words(&old.tokens.text[old.tokens.toks[prev].end..point]);
        let plain = new.lang.is_comment(&new_lead);
        let before = new
            .tokens
            .index_at(lead)
            .checked_sub(1)
            .map_or("", |b| &new.tokens.text[new.tokens.toks[b].end..lead]);
        if !plain || end != new_lead || words(before).contains(&new_lead) {
            return None;
        }
        let (new_scope, scope) = self.src(place, Side::New)?;
        let owner = old.covering(prev, prev + 1).ancestors().find_map(|node| {
            let (a, b) = old.tok_range(&semilla_syntax::rs::NodeOrToken::Node(node.clone()));
            (b == prev + 1 && old.list_of(a, b).is_some()).then_some((a, b, node.kind()))
        })?;
        Eval::twin((old, owner), new_scope, &scope)?;
        Some(text[lead_len..].to_string())
    }

    /// True if a `comment "FROM" => ""` removes a comment above the old node at byte `point`:
    /// that comment goes, so it is not the comment of an added node there, and the added node
    /// takes its own comment from the new tree. A comment that a `comment` statement changes
    /// stays, with its new text (see `under_kept_comment`).
    fn comment_goes(&self, old: &Source, point: usize) -> bool {
        let next = old.tokens.toks.get(old.tokens.index_at(point)).map_or(point, |tok| tok.start);
        let lead = &old.tokens.text[point..next];
        self.trees
            .comment_edits
            .iter()
            .any(|(from, to)| to.is_empty() && lead.contains(from.as_str()))
    }

    /// An added node whose plain comments above it in the new tree are the plain comments
    /// above the old node at its place: the comments stay where they are, and the node goes
    /// under them, with no copy of them. A comment above a node belongs to that node on its
    /// own side, so the comment of the old node becomes the comment of the added node, and the
    /// `add` says that. (They are one comment, not two, unless the new tree also has the
    /// comment above the next node.) An attribute goes under such a comment only before an
    /// attribute that follows a different attribute: a comment above the first attribute is
    /// the comment of its item. A `comment "FROM" => "TO"` that holds FROM in the old comment
    /// gives it the text TO (`edits`).
    pub(crate) fn under_kept_comment(
        (old, edits): (&Source, &BTreeSet<(String, String)>),
        point: usize,
        (new, lo, hi): (&Source, usize, usize),
        text: String,
    ) -> (usize, String) {
        let start = new.tokens.toks[lo].start;
        let lead_len = start - new.own_lead(lo, lo + 1);
        let next = old.tokens.toks.get(old.tokens.index_at(point)).map_or(point, |tok| tok.start);
        let words = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
        let lead = &old.tokens.text[point..next];
        let edited = edits
            .iter()
            .find(|(from, _)| lead.contains(from.as_str()))
            .map_or(lead, |(_, to)| to.as_str());
        let (new_lead, old_lead) = (words(&text[..lead_len.min(text.len())]), words(edited));
        // Only an attribute before an attribute that follows a different attribute: a comment
        // between two attributes of one item (a comment above the first attribute is the item's).
        let at = old.tokens.index_at(point);
        let attrs =
            old.tokens.toks.get(at).is_some_and(|tok| tok.text == "#") && at.checked_sub(1).is_some_and(|before| old.tokens.toks[before].text == "]");
        let fits = new.tokens.toks[lo].text != "#" || attrs;
        let plain = fits && new.lang.is_comment(&new_lead);
        // The new tree must not have the comment above the next node too (then it is two).
        let gap = new
            .tokens
            .toks
            .get(hi)
            .map_or("", |tok| &new.tokens.text[new.tokens.toks[hi - 1].end..tok.start]);
        if plain && new_lead == old_lead && !words(gap).contains(&new_lead) {
            (next, text[lead_len..].to_string())
        } else {
            (point, text)
        }
    }

    /// The byte of the old tree where a new visibility goes: the first token after the docs
    /// and the attributes of the old twin of its item. A visibility is a part of the head of
    /// its item, so the item names its place.
    fn head_point(&self, place: &Place, new: &Source, lo: usize) -> Result<usize, String> {
        let (old, at) = self.old_head(place, new, lo)?;
        Ok(old.tokens.toks[at].start)
    }

    /// True if a visibility of the new tree is the equal visibility of the old twin of its
    /// item: no `add` adds it.
    pub(crate) fn kept_visibility(&self, place: &Place, new: &Source, (lo, hi): (usize, usize)) -> bool {
        let Ok((old, at)) = self.old_head(place, new, lo) else { return false };
        let texts = |src: &Source, a: usize, b: usize| src.tokens.toks[a..b].iter().map(|tok| tok.text.clone()).collect::<Vec<_>>();
        let end = at + (hi - lo);
        old.is_visibility(at, end) && texts(old, at, end) == texts(new, lo, hi)
    }

    /// The old source and the first token after the docs and the attributes of the old twin
    /// of the item whose head holds token `lo` of the new tree.
    /// The sites of an old pattern with no visibility that stays: a visibility of the old tree
    /// whose item has a new twin with an equal visibility is no site of a `remove` or a
    /// `replace`, as an equal visibility of the new tree is no site of an `add`. So the three
    /// edits of a visibility name only a visibility that changes. When each site stays, the
    /// sites are kept, so the answer names them.
    pub(crate) fn changed_visibilities(&self, found: Vec<Found>, ctx: &[Place], side: Side) -> Vec<Found> {
        if side != Side::Old {
            return found;
        }
        let stays = |f: &Found| {
            let old = self.old_src(&ctx[f.place]);
            old.is_visibility(f.site.lo, f.site.hi) && self.new_visibility_equal(&ctx[f.place], (f.site.lo, f.site.hi))
        };
        let changed: Vec<Found> = found.iter().filter(|f| !stays(f)).cloned().collect();
        if changed.is_empty() { found } else { changed }
    }

    /// True if the item of an old visibility has one new twin whose visibility has equal tokens.
    fn new_visibility_equal(&self, place: &Place, (lo, hi): (usize, usize)) -> bool {
        let old = self.old_src(place);
        let Some((new, scope)) = self.src(place, Side::New) else { return false };
        let NodeOrToken::Token(tok) = old.covering(lo, lo + 1) else {
            return false;
        };
        let Some((x, _)) = Owner::of(old, tok.parent()).and_then(|owner| owner.twin(old, new, &scope)) else {
            return false;
        };
        let at = new.past_attrs(x);
        let end = at + (hi - lo);
        let texts = |src: &Source, a: usize, b: usize| {
            src.tokens
                .toks
                .get(a..b)
                .map(|toks| toks.iter().map(|tok| tok.text.clone()).collect::<Vec<_>>())
        };
        new.is_visibility(at, end) && texts(new, at, end) == texts(old, lo, hi)
    }

    fn old_head(&self, place: &Place, new: &Source, lo: usize) -> Result<(&Source, usize), String> {
        let old = self.old_src(place);
        let NodeOrToken::Token(tok) = new.covering(lo, lo + 1) else {
            return Err("the visibility has no item".to_string());
        };
        let scope = self.src(place, Side::New).map(|(_, scope)| (scope.lo, scope.hi));
        // The item of the scope (`in mod tools { add { pub } }`) is its own twin.
        let twin = Owner::of(new, tok.parent()).and_then(|owner| {
            if scope == Some(owner.range(new)) {
                return Some((place.old.lo, place.old.hi));
            }
            owner.twin(new, old, &place.old)
        });
        let (a, _) = twin.ok_or("the item of the visibility has no one old twin; give `before { OLD }` with the old item")?;
        Ok((old, old.past_attrs(a)))
    }

    /// The claim of a node that goes next to the old partner of its neighbor: the node
    /// follows the partner when a different statement moves the partner, and the result has
    /// the neighbor next to it.
    pub(crate) fn partner_claim(partner: Option<Partner>) -> Option<Claim> {
        let ((a, b), after, key) = partner?;
        Some(Claim {
            anchor: Some((a, b)),
            shown: format!("{} `{}`", if after { "after" } else { "before" }, key.shown()),
            want: Want::Next(after, key),
        })
    }

    /// The origin of a node of the new tree: its range and the keys of its neighbors.
    pub(crate) fn origin(place: &Place, src: &Source, (lo, hi): (usize, usize)) -> Option<Origin> {
        let (prev, next, list) = src.neighbors_in_list(lo, hi)?;
        Some(Origin {
            file: place.new_file.clone(),
            lo,
            hi,
            line: src.tokens.line(src.tokens.bytes(lo, lo).0),
            prev,
            next,
            taken: None,
            open: Vec::new(),
            list: list.into(),
        })
    }

    /// An error when an added node has an equal node in the old scope and the count of such
    /// nodes does not grow: then the node is kept, not added.
    fn not_kept(&self, place: &Place, new: &Source, (lo, hi): (usize, usize)) -> Result<Taken, String> {
        let taken = self.not_named_in_old(place, new, (lo, hi));
        let Some((first, end, kind)) = new
            .nodes_at(lo)
            .iter()
            .map(|(end, kind)| (lo, *end, *kind))
            .filter(|(_, end, _)| *end <= hi)
            .max_by_key(|(_, end, _)| *end)
        else {
            return Ok(taken);
        };
        let count = |src: &Source, scope: &Scope| {
            let texts = || new.tokens.toks[first..end].iter().map(|tok| tok.text.as_str());
            src.nodes_in(scope.lo, scope.hi)
                .filter(|(a, b, k)| *k == kind && b - a == end - first && src.tokens.toks[*a..*b].iter().map(|tok| tok.text.as_str()).eq(texts()))
                .count()
        };
        let old = count(self.old_src(place), &place.old);
        let new_count = place.new.map_or(0, |scope| count(new, &scope));
        // A visibility is a part of the head of its item: the item, not the count, says
        // whether it is new.
        let head = new.is_visibility(lo, hi) && !self.kept_visibility(place, new, (lo, hi));
        if old == 0 || new_count > old || head {
            return Ok(taken);
        }
        Err(format!(
            "the node at new line {} (`{}`) has an equal node in the old scope, so it is kept, not added",
            new.tokens.line(new.tokens.bytes(first, first).0),
            new.tokens.short(first, end, 8)
        ))
    }

    /// The claim of an added item whose kind and name the old scope has, when the new scope
    /// has no more items of that name: the name tokens of the old items, which a different
    /// statement must change (the old item gets a new name, and the added item takes the old
    /// name). With no such statement, the item changed and it is not new.
    fn not_named_in_old(&self, place: &Place, new: &Source, (lo, hi): (usize, usize)) -> Taken {
        let item = new.nodes_of((lo, hi)).iter().find_map(|node| ItemScope::of(new, node.clone()))?;
        let name = ScopeName::plain(item.kind, &item.name);
        if self.moved(&name) {
            return None;
        }
        let old_src = self.old_src(place);
        let olds = Eval::items(old_src, &place.old, &name);
        let count = place.new.map_or(0, |scope| Eval::items(new, &scope, &name).len());
        if olds.is_empty() || count > olds.len() {
            return None;
        }
        let frees = olds
            .iter()
            .filter_map(|old| (old.lo..old.hi).find(|i| old_src.tokens.toks[*i].text == name.name.trim()))
            .map(|tok| old_src.tokens.bytes(tok, tok + 1))
            .collect();
        Some((
            frees,
            format!(
                "the old tree has {} `{}` already, and no other statement gives it a new name, so the node at new line {} is a change of it: write `replace {} {}`, or add only the new part (`add {{ #[inline] }}`); when the old item gets a new name, write that `rename` or `replace` too",
                name.kind,
                name.name.trim(),
                new.tokens.line(new.tokens.bytes(lo, lo).0),
                name.kind,
                name.name.trim()
            ),
        ))
    }

    pub(crate) fn insert(place: &Place, point: usize, (parts, order, origin): (Vec<Part>, Option<usize>, Option<Origin>), stmt: usize) -> Edit {
        Edit {
            file: place.file.clone(),
            start: point,
            end: point,
            stmt,
            parts,
            order,
            origin,
            claim: None,
        }
    }

    /// The parts of an element of a comma list at a point of the old text: a `,` before it
    /// unless the old token before the point is a `,` or an open bracket, and a `,` after it
    /// unless the old token after the point is a `,` or a close bracket, or the element ends
    /// with its own `,` or is a match arm whose body is a block (a match arm needs no `,`
    /// before it after an arm whose body is a block). At the end of a list with an end `,`, the element gets a
    /// `,` after it, so the list keeps its end `,`. `comma` is `None` outside a comma list, else
    /// `Some(own)`.
    pub(crate) fn join(old: &Source, point: usize, comma: Option<bool>, part: Part) -> Vec<Part> {
        let Some(own) = comma else {
            return vec![part];
        };
        let toks = &old.tokens.toks;
        let after = toks.partition_point(|tok| tok.start < point);
        let k = toks[..after].iter().rposition(|tok| tok.end <= point);
        let before = k.map(|k| &toks[k]);
        let (starts, ends) = old.bare_ends((k, after));
        // A match arm needs no `,` after an arm whose body is a block.
        let open = starts
            || before.is_none_or(|tok| matches!(tok.text.as_str(), "," | "(" | "[" | "{" | "<" | "|"))
            || (own && k.is_some_and(|k| old.ends_block_arm(k)));
        let close = ends
            || toks
                .get(after)
                .is_none_or(|tok| matches!(tok.text.as_str(), "," | ")" | "]" | "}" | ">" | "|"));
        let lead = (!open).then(|| Part::Text(",".to_string()));
        let end = close && before.is_some_and(|tok| tok.text == ",");
        let tail = ((!close || end) && !own).then(|| Part::Text(",".to_string()));
        lead.into_iter().chain([part]).chain(tail).collect()
    }

    /// The byte of the old text where an added node of the new tree goes: after the partner
    /// of the element before it, or else before the partner of the element after it, or else
    /// after or before the partner of a farther element. The check of the result shows that
    /// the node is between its neighbors of the new tree (see `neighbors`).
    pub(crate) fn place_of(&self, place: &Place, new: &Source, (lo, hi): (usize, usize)) -> Result<usize, String> {
        self.place_and_partner(place, new, (lo, hi)).map(|(point, _)| point)
    }

    /// The byte of `place_of`, and the old partner that gives it: its old byte range (the
    /// node and its docs), true when the node goes after it, and the key of its new twin.
    pub(crate) fn place_and_partner(&self, place: &Place, new: &Source, (lo, hi): (usize, usize)) -> Result<(usize, Option<Partner>), String> {
        self.neighbor_place(place, new, (lo, hi), false)
    }

    /// The place of a run that moves into an item: as `place_and_partner`, but a neighbor
    /// with no twin takes its old partner by its index (see `by_index`). The moved run goes
    /// to the place of its code in the new tree, also when a different statement changes its
    /// neighbors in their places.
    pub(crate) fn moved_place(&self, place: &Place, new: &Source, (lo, hi): (usize, usize)) -> Result<(usize, Option<Partner>), String> {
        self.neighbor_place(place, new, (lo, hi), true)
    }

    /// The place of an added part of the node of its scope (the type of a `let` in `in let
    /// known { add { : u8 } }`): the smallest list element that holds the part is the node of
    /// the scope or holds it. When the tokens of the new scope before the part equal the first
    /// tokens of the old scope, one for one, the part goes after them.
    fn prefix_point(&self, place: &Place, new: &Source, (lo, hi): (usize, usize)) -> Option<usize> {
        let scope = place.new.as_ref()?;
        let element = Eval::element_of(new, (lo, hi))?;
        let (a, b) = new.tok_range(&NodeOrToken::Node(element));
        (a <= scope.lo && scope.hi <= b).then_some(())?;
        let old = self.old_src(place);
        let count = lo
            .checked_sub(scope.lo)
            .filter(|count| *count > 0 && lo <= scope.hi && place.old.lo + count <= place.old.hi)?;
        let (olds, news) = (&old.tokens.toks[place.old.lo..place.old.lo + count], &new.tokens.toks[scope.lo..lo]);
        olds.iter().zip(news).all(|(a, b)| a.text == b.text).then(|| olds[count - 1].end)
    }

    /// The end of an added node with the `;` that ends its list element (`f(a)` for `f(a);`), in a
    /// language where a `;` only parts two statements. Each other node keeps its end.
    fn with_end(new: &Source, (lo, hi): (usize, usize)) -> usize {
        let element = Eval::element_of(new, (lo, hi)).filter(|_| new.lang.is_lowered());
        let (start, end) = element.map_or((lo, hi), |element| new.tok_range(&NodeOrToken::Node(element)));
        let rest_is_end = end > hi && new.tokens.toks[hi..end].iter().all(|tok| tok.text == ";");
        if start == lo && rest_is_end { end } else { hi }
    }

    /// The smallest list element of the new tree that holds new tokens `lo..hi`.
    fn element_of(new: &Source, (lo, hi): (usize, usize)) -> Option<semilla_syntax::rs::SyntaxNode> {
        match new.covering(lo, hi) {
            NodeOrToken::Node(node) => Some(node),
            NodeOrToken::Token(tok) => tok.parent(),
        }
        .and_then(|node| node.ancestors().find(|up| up.parent().is_some_and(|parent| Source::is_list(&parent))))
    }

    /// The answer for an added node that is no whole list element. A part of a list element
    /// (the payload of a variant, the type of a field) belongs to the element: the answer names
    /// the element and the form that changes it.
    fn part_of_element(new: &Source, (lo, hi): (usize, usize)) -> String {
        Eval::element_of(new, (lo, hi)).map_or_else(
            || "the added node is not a whole list element".to_string(),
            |element| {
                let (a, b) = new.tok_range(&NodeOrToken::Node(element));
                let shown = new.tokens.short(a, b, 8);
                // The old element, when only the added node is new: the element with no added node.
                let toks = &new.tokens.toks;
                let old = (b - a <= 8).then(|| {
                    let words = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
                    let text = &new.tokens.text;
                    words(&format!("{}{}", &text[toks[a].start..toks[lo].start], &text[toks[hi - 1].end..toks[b - 1].end]))
                });
                let old = old.filter(|old| !old.is_empty()).unwrap_or_else(|| "OLD".to_string());
                format!(
                    "the added node is a part of the list element `{shown}` (new line {}), not a whole element: say the change of the element with `replace {{ {old} }} => {{ {shown} }}`",
                    new.tokens.line(toks[a].start)
                )
            },
        )
    }

    fn neighbor_place(&self, place: &Place, new: &Source, (lo, hi): (usize, usize), index: bool) -> Result<(usize, Option<Partner>), String> {
        let old = self.old_src(place);
        let list = new.list_of(lo, hi).ok_or_else(|| Eval::part_of_element(new, (lo, hi)))?;
        let attr = new.nodes_at(lo).iter().any(|(end, kind)| *end == hi && *kind == SyntaxKind::ATTR) && !Source::is_list(&list);
        if attr {
            return self.attr_place(place, new, &list, (lo, hi)).map(|point| (point, None));
        }
        let runs = (list.kind() == SyntaxKind::TOKEN_TREE)
            .then(|| new.tree_runs(&list))
            .filter(|runs| runs.contains(&(lo, hi)));
        let elems: Vec<(usize, usize, SyntaxKind)> = match &runs {
            Some(runs) => runs.iter().map(|(a, b)| (*a, *b, SyntaxKind::TOKEN_TREE)).collect(),
            None => list
                .children()
                .map(|child| {
                    let (a, b) = new.tok_range(&NodeOrToken::Node(child.clone()));
                    (a, b, child.kind())
                })
                .filter(|(a, b, _)| b > a)
                .collect(),
        };
        let prevs: Vec<&(usize, usize, SyntaxKind)> = elems.iter().rev().filter(|(_, b, _)| *b <= lo).collect();
        let nexts: Vec<&(usize, usize, SyntaxKind)> = elems.iter().filter(|(a, _, _)| *a >= hi).collect();
        let scope = self.owner_scope(place, new, &list);
        let by_index = match &runs {
            Some(_) => self.tree_partners(place, new, (&list, &elems), (lo, hi)),
            None if index => self.by_index(place, new, (&list, &elems), (lo, hi)),
            None => Vec::new(),
        };
        let partner = |elem: &(usize, usize, SyntaxKind)| {
            runs.is_none()
                .then(|| Eval::twin((new, *elem), old, &scope).or_else(|| self.renamed_partner((new, *elem), old, &scope)))
                .flatten()
                .or_else(|| by_index.iter().find(|(at, _)| *at == elem.0).map(|(_, range)| *range))
        };
        let hole = |(a, b): (usize, usize)| (old.lead_of(a, b), old.tokens.toks[b - 1].end);
        let (start, end) = (new.own_lead(lo, hi), new.trail(hi, true));
        // A doc that no node owns is an element too: then the partner is not next to the node.
        let next_to = |elem: &(usize, usize, SyntaxKind), between: &[&str]| {
            let parted = between.iter().any(|text| new.lang.is_doc(text));
            new.elem_key(elem.0, elem.1).filter(|_| !parted)
        };
        let after = |elem: &&(usize, usize, SyntaxKind)| {
            let between = new.texts_in(new.trail(elem.1, true), start);
            let key = next_to(elem, &between);
            partner(elem).map(|(a, b)| (old.past_texts(b, &between), key.map(|key| (hole((a, b)), true, key))))
        };
        let before = |elem: &&(usize, usize, SyntaxKind)| {
            let between = new.texts_in(end, new.own_lead(elem.0, elem.1));
            let key = next_to(elem, &between);
            partner(elem).map(|(a, b)| {
                (
                    Eval::gap_start(old, old.before_texts((a, b), &between)),
                    key.map(|key| (hole((a, b)), false, key)),
                )
            })
        };
        let found = prevs
            .first()
            .and_then(after)
            .or_else(|| nexts.first().and_then(before))
            .or_else(|| prevs.iter().skip(1).find_map(after))
            .or_else(|| nexts.iter().skip(1).find_map(before));
        let alone = prevs.is_empty() && nexts.is_empty();
        found
            .or_else(|| Eval::empty_list(place, new, &list).map(|point| (point, None)))
            .or_else(|| self.open_list(place, new, (&list, alone)).map(|point| (point, None)))
            .ok_or_else(|| {
            let show = |elem: Option<&&(usize, usize, SyntaxKind)>| {
                elem.map_or("none".to_string(), |(a, b, _)| format!("`{}` (new line {})", new.tokens.short(*a, *b, 6), new.tokens.line(new.tokens.bytes(*a, *a).0)))
            };
            format!(
                "the place of the added node is not found: its neighbors in the new tree, {} and {}, have no one partner in the old tree; give the place with `after {{ … }}` or `before {{ … }}`",
                show(prevs.first()),
                show(nexts.first())
            )
        })
    }

    /// The old partner of each element of a new list by its index: the elements of the new
    /// list that are not the added node, and the elements of the old partner of the list, in
    /// order, when the two have as many elements. A different statement can change a neighbor
    /// in its place (`replace { c } => { c + b }`): then the neighbor has no twin with equal
    /// tokens, but its index gives the place. The check of the result still shows that the
    /// node is between its neighbors of the new tree.
    fn by_index(
        &self,
        place: &Place,
        new: &Source,
        (list, elems): (&semilla_syntax::rs::SyntaxNode, &[(usize, usize, SyntaxKind)]),
        (lo, hi): (usize, usize),
    ) -> Vec<(usize, (usize, usize))> {
        let old = self.old_src(place);
        let Some((pa, pb)) = self.old_partner(place, new, list) else {
            return Vec::new();
        };
        let old_list = old.node_of((pa, pb), list.kind());
        let olds: Vec<(usize, usize)> = old_list
            .iter()
            .flat_map(semilla_syntax::rs::SyntaxNode::children)
            .map(|child| old.tok_range(&NodeOrToken::Node(child)))
            .filter(|(a, b)| b > a)
            .collect();
        let rest: Vec<usize> = elems.iter().filter(|(a, b, _)| *b <= lo || *a >= hi).map(|(a, _, _)| *a).collect();
        if rest.len() != olds.len() {
            return Vec::new();
        }
        rest.into_iter().zip(olds).collect()
    }

    /// The old partner of each element of a new token tree (its runs between `,`): the one run
    /// of the old partner of the tree with equal tokens, else the run at the same index when
    /// the two trees have as many runs besides the added node.
    fn tree_partners(
        &self,
        place: &Place,
        new: &Source,
        (list, elems): (&semilla_syntax::rs::SyntaxNode, &[(usize, usize, SyntaxKind)]),
        (lo, hi): (usize, usize),
    ) -> Vec<(usize, (usize, usize))> {
        let old = self.old_src(place);
        let olds = self
            .old_partner(place, new, list)
            .and_then(|range| old.node_of(range, SyntaxKind::TOKEN_TREE))
            .map_or_else(Vec::new, |tree| old.tree_runs(&tree));
        let texts = |src: &Source, (a, b): (usize, usize)| src.tokens.toks[a..b].iter().map(|tok| tok.text.clone()).collect::<Vec<_>>();
        let rest: Vec<(usize, usize)> = elems.iter().filter(|(a, b, _)| *b <= lo || *a >= hi).map(|(a, b, _)| (*a, *b)).collect();
        let same = rest.len() == olds.len();
        rest.iter()
            .enumerate()
            .filter_map(|(k, run)| {
                let equal: Vec<&(usize, usize)> = olds.iter().filter(|o| texts(old, **o) == texts(new, *run)).collect();
                let found = match equal.as_slice() {
                    [one] => Some(**one),
                    _ => same.then(|| olds[k]),
                };
                found.map(|range| (run.0, range))
            })
            .collect()
    }

    /// The start of the gap of spaces and line breaks that ends at byte `at`: an insertion
    /// before a node goes to the same byte as an insertion after the node before it, so the
    /// order of the new tree orders the two.
    pub(crate) fn gap_start(old: &Source, at: usize) -> usize {
        at - old.tokens.text[..at].len() + old.tokens.text[..at].trim_end().len()
    }

    /// The byte of the old text where an added attribute of a node goes. The docs and the
    /// attributes of the node are its list: the attribute goes after the old partner of the
    /// element before it, or else before the old partner of the element after it. With no
    /// element before it, it goes at the start of the old node; with no element after it and
    /// no partner before it, after the old docs and attributes.
    fn attr_place(&self, place: &Place, new: &Source, owner: &semilla_syntax::rs::SyntaxNode, (lo, hi): (usize, usize)) -> Result<usize, String> {
        let old = self.old_src(place);
        let (olo, ohi) = self.old_partner(place, new, owner).ok_or_else(|| {
            format!(
                "the node that holds the added attribute at new line {} has no one partner in the old tree; give the place with `after {{ … }}` or `before {{ … }}`",
                new.tokens.line(new.tokens.bytes(lo, lo).0)
            )
        })?;
        let (a, b) = new.tok_range(&NodeOrToken::Node(owner.clone()));
        let (nelems, oelems) = (new.head_elems((new.docs_above(a), b)), old.head_elems((old.docs_above(olo), ohi)));
        let texts = |src: &Source, (x, y): (usize, usize)| {
            src.tokens.toks[x..y]
                .iter()
                .map(|tok| tok.text.trim_end().to_string())
                .collect::<Vec<_>>()
        };
        let partner = |elem: &(usize, usize)| {
            let found: Vec<&(usize, usize)> = oelems.iter().filter(|o| texts(old, **o) == texts(new, *elem)).collect();
            let [one] = found.as_slice() else { return None };
            Some(**one)
        };
        let prev = nelems.iter().rev().find(|(_, y)| *y <= lo);
        let next = nelems.iter().find(|(x, _)| *x >= hi);
        let start = oelems.first().map_or(olo, |(x, _)| *x);
        let end = oelems.last().map_or(olo, |(_, y)| *y);
        // The added attribute goes to the same side of the plain comments above the next
        // token as in the new tree.
        let over = new.tokens.toks.get(hi).is_some_and(|tok| new.comments_above(hi) < tok.start);
        let at = |i: usize| match old.tokens.toks.get(i) {
            Some(_) if over => old.comments_above(i),
            Some(tok) => tok.start,
            None => old.tokens.text.len(),
        };
        let found = prev
            .and_then(partner)
            .map(|(_, y)| old.tokens.toks[y - 1].end)
            .or_else(|| next.and_then(partner).map(|(x, _)| at(x)))
            .or_else(|| prev.is_none().then(|| at(start)))
            .or_else(|| next.is_none().then(|| at(end)));
        found.ok_or_else(|| {
            format!(
                "the place of the added attribute at new line {} is not found: the docs and attributes next to it have no one partner in the old node; give the place with `after {{ … }}` or `before {{ … }}`",
                new.tokens.line(new.tokens.bytes(lo, lo).0)
            )
        })
    }

    /// The old partner of a node of the new tree: the scope itself when the node is the
    /// scope; else the item of the same kind and name, or the one node of the same kind with
    /// equal tokens; else the node at the same index among the children of the same kind of
    /// the old partner of its parent, when the two parents have as many such children.
    pub(crate) fn old_partner(&self, place: &Place, new: &Source, node: &semilla_syntax::rs::SyntaxNode) -> Option<(usize, usize)> {
        let old = self.old_src(place);
        let range = new.tok_range(&NodeOrToken::Node(node.clone()));
        if place.new.is_some_and(|scope| scope.owned && (scope.lo, scope.hi) == range) {
            return Some((place.old.lo, place.old.hi));
        }
        if node.parent().is_none() {
            return Some((0, old.tokens.toks.len()));
        }
        let twin = Eval::twin((new, (range.0, range.1, node.kind())), old, &Scope { owned: false, ..place.old });
        twin.or_else(|| {
            let parent = node.parent()?;
            let (pa, pb) = self.old_partner(place, new, &parent)?;
            let old_parent = old.node_of((pa, pb), parent.kind())?;
            let same = |p: &semilla_syntax::rs::SyntaxNode| p.children().filter(|c| c.kind() == node.kind()).collect::<Vec<_>>();
            let (news, olds) = (same(&parent), same(&old_parent));
            let k = news.iter().position(|c| c == node).filter(|_| news.len() == olds.len())?;
            Some(old.tok_range(&NodeOrToken::Node(olds[k].clone())))
        })
    }

    /// The old scope where the partners of the elements of a new list are: the old twin of
    /// the nearest named item that holds the list (or is it), else the whole place.
    pub(crate) fn owner_scope(&self, place: &Place, new: &Source, list: &semilla_syntax::rs::SyntaxNode) -> Scope {
        let old = self.old_src(place);
        let owner = std::iter::successors(Some(list.clone()), semilla_syntax::rs::SyntaxNode::parent).find_map(|node| {
            ItemScope::of(new, node.clone())?;
            let (a, b) = new.tok_range(&NodeOrToken::Node(node.clone()));
            Eval::twin((new, (a, b, node.kind())), old, &place.old)
        });
        owner.map_or(place.old, |(lo, hi)| Scope::of_range(old, lo, hi))
    }

    /// The one node of `to` in a scope with the same key as a node of `from`: the item of the
    /// same kind and name (a definition for a definition, and a declaration for a declaration), or
    /// else the one node of the same kind with equal tokens. So of two items with one name, the one
    /// with the same code is the twin.
    pub(crate) fn twin((from, (a, b, kind)): (&Source, (usize, usize, SyntaxKind)), to: &Source, scope: &Scope) -> Option<(usize, usize)> {
        from.nodes_at(a).iter().find(|(end, k)| *end == b && *k == kind)?;
        let named = from.node_of((a, b), kind);
        if let Some(item) = named.and_then(|n| ItemScope::of(from, n)) {
            let found = Eval::like(to, scope, &item);
            if let [one] = found[..] {
                return Some((one.lo, one.hi));
            }
        }
        let texts: Vec<&str> = from.tokens.toks[a..b].iter().map(|tok| tok.text.as_str()).collect();
        let equal: Vec<(usize, usize)> = to
            .nodes_in(scope.lo, scope.hi)
            .filter(|(lo, hi, k)| {
                *k == kind && hi - lo == texts.len() && to.tokens.toks[*lo..*hi].iter().map(|tok| tok.text.as_str()).eq(texts.iter().copied())
            })
            .map(|(lo, hi, _)| (lo, hi))
            .collect();
        (equal.len() == 1).then(|| equal[0])
    }

    /// The one old item in a scope that a `rename` with a kind gives the name of a new item:
    /// after `rename fn compare => check`, the old `fn compare` is the partner of the new `fn
    /// check`, so a new node next to it takes its place there.
    fn renamed_partner(&self, (new, (a, b, kind)): (&Source, (usize, usize, SyntaxKind)), old: &Source, scope: &Scope) -> Option<(usize, usize)> {
        let item = ItemScope::of(new, new.node_of((a, b), kind)?)?;
        let (_, from, _) = (self.trees.item_renames.iter()).find(|(rename, _, to)| *to == item.name && rename.as_deref() == Some(item.kind))?;
        let name = ScopeName::plain(item.kind, from);
        let [one] = Eval::items(old, scope, &name)[..] else { return None };
        Some((one.lo, one.hi))
    }

    /// The start of the old scope, when the new list is the whole new scope or a file.
    fn empty_list(place: &Place, new: &Source, list: &semilla_syntax::rs::SyntaxNode) -> Option<usize> {
        let range = new.tok_range(&NodeOrToken::Node(list.clone()));
        let whole = place.new.is_some_and(|scope| range.0 <= scope.lo + 1 && range.1 + 1 >= scope.hi) || list.kind() == SyntaxKind::SOURCE_FILE;
        whole.then_some(place.old.start)
    }
}
