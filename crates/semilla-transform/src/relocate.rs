//! The statements that take old code to a new place: `move` (in one file or to a different
//! file) and `copy` (a new item that is an old item with a new name and inner edits).
//!
//! A `copy { OLD }` with no name copies old list elements (a match arm, a field, a run of
//! statements) to an anchor, by default after OLD; its new node is the run of new elements next
//! to the new twin of the anchor, with as many elements as OLD.
//!
//! A moved node is a hole of the old text: the inner statements change it there. A move to a
//! different file exports the hole from its old file and imports the text in the new file. A
//! copy is a hole that holds only the edits of its own inner statements, so the old item stays.

use crate::edits::{Edit, Part};
use crate::eval::{Done, Eval};
use crate::intent::{Anchor, Block, Entry, ScopeName};
use crate::ops::{Found, Side};
use crate::pattern::{Accept, Holes};
use crate::scope::{Place, Scope};

/// A `move` statement: the old pattern, the place, the target file, and the inner statements.
pub(crate) struct Move<'a> {
    pub(crate) old: &'a Block,
    pub(crate) to: &'a Anchor,
    pub(crate) file: Option<&'a str>,
    pub(crate) inner: &'a [Entry],
}

impl Eval<'_> {
    /// The edits of a move. The inner statements are checked on the moved node also when the
    /// place of the move is not found.
    pub(crate) fn move_edits(&mut self, id: usize, mv: &Move, ctx: &[Place]) -> Result<Done, String> {
        let (_, found) = self.one_first(mv.old, ctx, (Side::Old, Holes::Strict), &[Accept::Elem, Accept::Node])?;
        let place = ctx[found.place].clone();
        let targets = match mv.file {
            Some(path) => self
                .file_place(path)
                .map(|target| vec![target])
                .ok_or_else(|| format!("the target file \"{path}\" is not an old Rust file or a new Rust file of the new tree")),
            None => Ok(ctx.to_vec()),
        };
        let mut site_place = self.site_place(&place, &found.site);
        let src = self.old_src(&place);
        let twin = targets.iter().flatten().find_map(|target| {
            let (lo, hi) = self.new_twin(target, (src, (found.site.lo, found.site.hi)))?;
            Some((target.new_file.clone(), Scope::of_range(self.new_src(target)?, lo, hi)))
        });
        // The place of the moved code in the new tree orders it among the other nodes that go to
        // its point (an `add` in a function that an extract makes, next to a moved run).
        let order = twin.as_ref().map(|(file, scope)| (file.clone(), Edit::node_order(scope.lo)));
        if let Some((file, scope)) = twin {
            site_place.new_file = file;
            site_place.new = Some(scope);
        }
        if site_place.new_file != place.new_file && site_place.new.is_some() {
            let wide = |scope: Scope| Scope { owned: false, ..scope };
            self.made.push(Place {
                old: wide(site_place.old),
                new: site_place.new.map(wide),
                ..site_place.clone()
            });
        }
        if !mv.inner.is_empty() {
            self.entries(mv.inner, &[site_place]);
        }
        let targets = targets?;
        if let Some(order) = self.fill_order(mv, &targets)? {
            let mut done = self.move_parts(id, (&place, &found), (&targets[0], targets[0].old.end, None));
            if let Some(insert) = done.0.get_mut(1) {
                insert.order = Some(order);
            }
            return Ok(done);
        }
        if matches!(mv.to, Anchor::Tree) {
            return self.move_to_tree(id, (&place, &found), &targets[0]);
        }
        let (k, point) = self.anchor_point(mv.to, &targets)?;
        let edge = match mv.to {
            Anchor::Start => Some(0),
            Anchor::End => Some(usize::MAX),
            _ => None,
        };
        let claim = self.anchor_claim(mv.to, &targets);
        let mut done = self.move_parts(id, (&place, &found), (&targets[k], point, edge));
        if let Some(insert) = done.0.get_mut(1) {
            insert.claim = claim;
            let inner = || {
                self.inner_twin(id, (&place, &found.site), &targets[k])
                    .map(|(lo, _)| Edit::node_order(lo))
            };
            let order = order
                .filter(|(file, _)| *file == targets[k].new_file)
                .map(|(_, order)| order)
                .or_else(inner);
            insert.order = insert.order.or(order);
        }
        Ok(done)
    }

    /// The edits of a move with no stated place: the node goes where the new tree has its
    /// code (its twin by key, or after the edits of its inner statements), as an `add` with no
    /// anchor, and its place in the new tree orders it among the other nodes at that point.
    fn move_to_tree(&self, id: usize, (place, found): (&Place, &Found), target: &Place) -> Result<Done, String> {
        let src = self.old_src(place);
        let twin = self
            .new_twin(target, (src, (found.site.lo, found.site.hi)))
            .or_else(|| self.inner_twin(id, (place, &found.site), target))
            .ok_or_else(|| {
                self.split_run(target, (src, (found.site.lo, found.site.hi))).unwrap_or_else(|| {
                    format!(
                        "the new tree has no node of the moved code in \"{}\"; state the place with `at end`, `after {{ … }}`, or `before {{ … }}`",
                        target.new_file
                    )
                })
            })?;
        let new_src = self.new_src(target).ok_or("the new tree has no such file")?;
        let (point, partner) = self.place_and_partner(target, new_src, twin)?;
        let mut done = self.move_parts(id, (place, found), (target, point, None));
        if let Some(insert) = done.0.get_mut(1) {
            insert.order = Some(Edit::node_order(twin.0));
            insert.claim = Eval::partner_claim(partner);
        }
        Ok(done)
    }

    /// The order of a move into a new file that moves fill, with an anchor: the anchor is a
    /// pattern of the NEW file (the old file is empty), and the moved node goes next to it in
    /// the order of the new tree. `None` for each other move.
    fn fill_order(&self, mv: &Move, targets: &[Place]) -> Result<Option<usize>, String> {
        let (Some(path), Anchor::After(block) | Anchor::Before(block)) = (mv.file, mv.to) else {
            return Ok(None);
        };
        if !self.trees.added.contains(path) {
            return Ok(None);
        }
        let (_, found) = self
            .one(block, targets, (Side::New, Holes::Strict, Accept::Node))
            .map_err(|error| format!("the place of line {} in the new file \"{path}\": {error}", block.line))?;
        let after = matches!(mv.to, Anchor::After(_));
        Ok(Some(Edit::node_order(if after {
            found.site.hi.saturating_sub(1)
        } else {
            found.site.lo.saturating_sub(1)
        })))
    }

    /// The delete and the insert of a move. The insert is ordered by the place of the node in
    /// the new tree, else by `at start` or `at end`.
    pub(crate) fn move_parts(&self, id: usize, (place, found): (&Place, &Found), (target, point, edge): (&Place, usize, Option<usize>)) -> Done {
        let src = self.old_src(place);
        let (whole, hole) = Eval::elem_bytes(src, &found.site, true);
        let hole = hole.unwrap_or(whole);
        let lo = src.snap_start(found.site.lo, found.site.hi);
        let hi = src.snap_end(lo, found.site.hi);
        let comma = src.in_comma_list(lo, hi).then_some(src.own_comma(lo, hi));
        let cross = target.file != place.file;
        let (cut, moved) = if cross {
            (vec![Part::Export(hole.0, hole.1)], Part::Import(id))
        } else {
            (Vec::new(), Part::Old(hole.0, hole.1))
        };
        let delete = Edit {
            file: place.file.clone(),
            start: whole.0,
            end: whole.1,
            stmt: id,
            parts: cut,
            order: None,
            origin: None,
            claim: None,
        };
        let order = self.new_order(target, (src, (lo, hi))).or(edge);
        let parts = Eval::join(self.old_src(target), point, comma, moved);
        let insert = Eval::insert(target, point, (parts, order, None), id);
        let lines = vec![
            self.site_line(place, Side::Old, found.site.lo),
            (target.file.clone(), self.old_src(target).tokens.line(point)),
        ];
        (vec![delete, insert], lines)
    }

    /// The place in the new tree of a moved node, by its key, to order it among insertions.
    /// A moved item whose inner statements change its key (`impl T for S` becomes `impl S`)
    /// has no twin by key: its place is the new item of its kind with the most tokens in
    /// common, when that item is one and holds more than half of the old tokens.
    /// A run of nodes has no order of its own: it keeps the order that its statement gives.
    fn new_order(&self, target: &Place, (src, (lo, hi)): (&crate::source::Source, (usize, usize))) -> Option<usize> {
        let lo = src.snap_start(lo, hi);
        let hi = src.snap_end(lo, hi);
        let one = src.nodes_at(lo).iter().any(|(end, _)| *end == hi);
        one.then(|| self.new_twin(target, (src, (lo, hi))).map(|(at, _)| Edit::node_order(at)))
            .flatten()
    }

    /// The token range of the new node of a moved run in the new tree of the target: its twin
    /// by key, else the nearest item of its kind. The inner statements of the move see this
    /// node as their new scope.
    pub(crate) fn new_twin(&self, target: &Place, (src, (lo, hi)): (&crate::source::Source, (usize, usize))) -> Option<(usize, usize)> {
        let lo = src.snap_start(lo, hi);
        let hi = src.snap_end(lo, hi);
        let (new_src, scope) = self.src(target, Side::New)?;
        let Some(kind) = src.nodes_at(lo).iter().rfind(|(end, _)| *end == hi).map(|(_, kind)| *kind) else {
            return Eval::run_twin((src, (lo, hi)), new_src, &scope);
        };
        self.renamed_twin((src, (lo, hi, kind)), new_src, &scope)
            .or_else(|| Eval::twin((src, (lo, hi, kind)), new_src, &scope))
            .or_else(|| Eval::nearest_item((src, (lo, hi, kind)), new_src, &scope))
    }

    /// The one item in the scope of the new source with the name that a `rename` with the kind
    /// gives to the old item at the range: a moved item with a new name is that item, never a
    /// new item of its old name or the nearest item by its tokens.
    fn renamed_twin(
        &self,
        (src, (lo, hi, kind)): (&crate::source::Source, (usize, usize, semilla_syntax::rs::SyntaxKind)),
        new: &crate::source::Source,
        scope: &Scope,
    ) -> Option<(usize, usize)> {
        let node = src.node_of((lo, hi), kind)?;
        let item = crate::scope::ItemScope::of(src, node)?;
        let name = crate::intent::ScopeName {
            kind: item.kind.to_string(),
            name: item.name,
            within: Vec::new(),
            pick: crate::renames::Pick::Any,
        };
        let found = Eval::items(new, scope, &self.renamed(&name)?);
        let [one] = found.as_slice() else { return None };
        Some((one.lo, one.hi))
    }

    /// The twin of a run of list elements in the scope of the new source: from the twin of
    /// its first element to the twin of its last element, in one list.
    fn run_twin((src, (lo, hi)): (&crate::source::Source, (usize, usize)), new: &crate::source::Source, scope: &Scope) -> Option<(usize, usize)> {
        let first = src
            .nodes_at(lo)
            .iter()
            .filter(|(end, _)| *end <= hi)
            .max_by_key(|(end, _)| *end)
            .copied()?;
        let last = (lo..hi)
            .find_map(|at| src.nodes_at(at).iter().rfind(|(end, _)| *end == hi).map(|(_, kind)| (at, *kind)))
            .filter(|(at, _)| *at >= first.0)?;
        let one = |range: (usize, usize, semilla_syntax::rs::SyntaxKind)| {
            Eval::twin((src, range), new, scope).or_else(|| Eval::nearest_item((src, range), new, scope))
        };
        let (a, _) = one((lo, first.0, first.1))?;
        let (_, b) = one((last.0, hi, last.1))?;
        let count = |source: &crate::source::Source, (lo, hi): (usize, usize)| {
            let parent = source.list_of(lo, hi)?;
            Some(source.elems(&parent).iter().filter(|elem| lo <= elem.lo && elem.hi <= hi).count())
        };
        (a < b && count(new, (a, b)).is_some_and(|n| Some(n) == count(src, (lo, hi)))).then_some((a, b))
    }

    /// The range of the one item of `kind` in the scope of the new source that is nearest to
    /// the old run: the most tokens in common, and of those the fewest tokens that only one
    /// side has. The item must share more than half of the old tokens. (The fewest tokens
    /// that only one side has, alone, takes a small new method in place of a moved method
    /// that its inner statements make larger.)
    fn nearest_item(
        (src, (lo, hi, kind)): (&crate::source::Source, (usize, usize, semilla_syntax::rs::SyntaxKind)),
        new: &crate::source::Source,
        scope: &Scope,
    ) -> Option<(usize, usize)> {
        let bag = |toks: &[crate::lex::Tok]| {
            toks.iter().fold(std::collections::BTreeMap::new(), |mut bag, tok| {
                *bag.entry(tok.text.clone()).or_insert(0_usize) += 1;
                bag
            })
        };
        let old = bag(&src.tokens.toks[lo..hi]);
        let shared = |range: (usize, usize)| {
            bag(&new.tokens.toks[range.0..range.1])
                .iter()
                .map(|(text, count)| old.get(text).map_or(0, |mine| (*mine).min(*count)))
                .sum::<usize>()
        };
        let scored: Vec<(usize, usize, (usize, usize))> = crate::scope::ItemScope::all(new)
            .iter()
            .filter(|item| item.node.kind() == kind && scope.holds(item.range(new)))
            .map(|item| {
                let (a, b) = item.range(new);
                let common = shared((a, b));
                ((hi - lo - common) + (b - a - common), common, (a, b))
            })
            .collect();
        let key = |(apart, common, _): &(usize, usize, (usize, usize))| (*common, std::cmp::Reverse(*apart));
        let best = scored.iter().map(key).max()?;
        let [(_, common, at)] = scored.iter().filter(|scored| key(scored) == best).copied().collect::<Vec<_>>()[..] else {
            return None;
        };
        (common * 2 > hi - lo).then_some(at)
    }

    /// The edits of a copy: the new item `to` is the old item `from` with the name `to` and
    /// the edits of the inner statements.
    pub(crate) fn copy(&mut self, id: usize, (from, name, inner): (&ScopeName, &ScopeName, &[Entry]), ctx: &[Place]) -> Result<Done, String> {
        let item = self.one_item(from, ctx)?;
        let to = name.name.as_str();
        let path = name
            .within
            .iter()
            .find(|scope| scope.kind == "file")
            .map_or(item.file.as_str(), |scope| scope.name.as_str());
        let file = [self
            .file_place(self.trees.old_path(path))
            .ok_or_else(|| format!("no file \"{path}\" in the scope"))?];
        let ctx = if name.within.is_empty() { ctx } else { &file[..] };
        let (k, copy) = if name.within.is_empty() {
            self.new_item(name, ctx)?
        } else {
            self.new_in_path(&file[0], name)?
        };
        let place = &ctx[k];
        let olds = if name.within.is_empty() {
            vec![place.clone()]
        } else {
            self.old_scopes(place, name)
        };
        olds.iter().try_for_each(|scope| self.not_in_old(scope, name))?;
        let new_src = self.new_src(place).ok_or("the new tree has no such file")?;
        let point = match self.place_of(place, new_src, (copy.lo, copy.hi)) {
            Ok(point) => Some(point),
            Err(_) if olds.is_empty() && name.within.iter().any(|scope| scope.kind != "file") => None,
            Err(reason) => return Err(reason),
        };
        let old = self.old_src(&item);
        let name_tok = (item.old.lo..item.old.hi)
            .find(|i| old.tokens.toks[*i].text == from.name.trim())
            .ok_or_else(|| format!("the name of {} `{}` is not found", from.kind, from.name.trim()))?;
        let (start, end) = (old.lead(item.old.lo), old.tokens.toks[item.old.hi - 1].end);
        let (name_start, name_end) = old.tokens.bytes(name_tok, name_tok + 1);
        let origin = Eval::origin(place, new_src, (copy.lo, copy.hi));
        let order = Some(Edit::node_order(copy.lo));
        let point_line = self.site_line(place, Side::New, copy.lo);
        let inner_place = Place {
            old: item.old,
            new: Some(Scope { owned: true, ..copy }),
            new_file: place.new_file.clone(),
            ..item.clone()
        };
        let file = item.file.clone();
        self.entries(inner, &[inner_place]);
        // An inner edit over the name (a `replace` of the head) writes the new name itself.
        let over: Vec<&Edit> = self
            .edits
            .iter()
            .filter(|edit| edit.file == file && edit.start <= name_start && name_end <= edit.end && self.inner_of(edit.stmt, id))
            .collect();
        let named = !over.is_empty();
        let writes = |part: &Part| matches!(part, Part::Text(text) if text.split(|c: char| !c.is_alphanumeric() && c != '_').any(|word| word == to));
        if named && !over.iter().any(|edit| edit.parts.iter().any(writes)) {
            return Err(format!(
                "an inner statement replaces the name of the copy, so its new side must write the new name `{to}`; or leave the name out of its site"
            ));
        }
        let mut parts = if named || from.name == to {
            vec![Part::Copy(start, end)]
        } else {
            vec![Part::Copy(start, name_start), Part::Text(to.to_string()), Part::Copy(name_end, end)]
        };
        let mut edits = Vec::new();
        if item.file != place.file || point.is_none() {
            parts.push(Part::CopyOut);
            edits.push(Edit::whole(&item.file, (start, start), id, parts));
            parts = vec![Part::Import(id)];
        }
        if let Some(point) = point {
            edits.push(Eval::insert(place, point, (parts, order, origin), id));
        } else {
            // The parent has no old place. Its add imports the copied item at the new range.
            self.slots.push(crate::into::Slot {
                stmt: id,
                file: place.new_file.clone(),
                lo: copy.lo,
                hi: copy.hi,
                target: name
                    .within
                    .iter()
                    .rev()
                    .find(|scope| scope.kind != "file")
                    .map_or_else(|| name.text(), ScopeName::text),
                unplaced: None,
            });
        }
        Ok((edits, vec![point_line]))
    }

    /// The edits of a copy of old list elements with no name: the copy goes to the anchor
    /// (with no anchor: after the old code), and only the inner statements change it.
    pub(crate) fn copy_run(&mut self, id: usize, (old, at, inner): (&Block, Option<&Anchor>, &[Entry]), ctx: &[Place]) -> Result<Done, String> {
        let (_, found) = self.one_first(old, ctx, (Side::Old, Holes::Strict), &[Accept::Elem, Accept::Node])?;
        let place = ctx[found.place].clone();
        let src = self.old_src(&place);
        let lo = src.snap_start(found.site.lo, found.site.hi);
        let hi = src.snap_end(lo, found.site.hi);
        let count = Eval::elem_count(src, (lo, hi))
            .ok_or("a copy with no name takes whole list elements: a statement, a match arm, a field, an item, or a run of them")?;
        let anchor = at.cloned().unwrap_or_else(|| Anchor::After(old.clone()));
        let (k, point) = self.anchor_point(&anchor, ctx)?;
        if ctx[k].file != place.file {
            return Err("a copy to a different file is not built; write `add` with the new code".to_string());
        }
        let copy = self.copy_node(&anchor, ctx, count);
        let new_src = self.new_src(&ctx[k]);
        let (whole, hole) = Eval::elem_bytes(src, &found.site, true);
        let hole = hole.unwrap_or(whole);
        // The only element of a comma list has no `,`: the list of the copy in the new tree has one.
        let listed = copy.zip(new_src).is_some_and(|((a, b), new)| new.in_comma_list(a, b));
        let comma = (src.in_comma_list(lo, hi) || listed).then_some(src.own_comma(lo, hi));
        let parts = Eval::join(src, point, comma, Part::Copy(hole.0, hole.1));
        let mut edit = Eval::insert(&ctx[k], point, (parts, copy.map(|(a, _)| Edit::node_order(a)), None), id);
        edit.claim = self.anchor_claim(&anchor, ctx);
        let mut inner_place = self.site_place(&place, &found.site);
        inner_place.new = copy.zip(new_src).map(|((a, b), new)| Scope {
            owned: true,
            ..Scope::of_range(new, a, b)
        });
        self.entries(inner, &[inner_place]);
        let lines = vec![
            self.site_line(&place, Side::Old, found.site.lo),
            (place.file.clone(), src.tokens.line(point)),
        ];
        Ok((vec![edit], lines))
    }

    /// The count of the list elements of the old tokens `lo..hi`; `None` when they are no
    /// whole elements of one list.
    fn elem_count(src: &crate::source::Source, (lo, hi): (usize, usize)) -> Option<usize> {
        let list = src.list_of(lo, hi)?;
        let count = src.elems(&list).iter().filter(|elem| lo <= elem.lo && elem.hi <= hi).count();
        (count > 0).then_some(count)
    }

    /// The new node of a copy: the run of `count` new elements next to the new twin of the
    /// anchor, on the side of the anchor. `None` when the anchor has no twin.
    fn copy_node(&self, anchor: &Anchor, ctx: &[Place], count: usize) -> Option<(usize, usize)> {
        let (block, after) = match anchor {
            Anchor::After(block) => (block, true),
            Anchor::Before(block) => (block, false),
            Anchor::Start | Anchor::End | Anchor::Tree => return None,
        };
        let found = self.anchor_site(block, ctx).ok()?;
        let target = &ctx[found.place];
        let (a, b) = self.new_twin(target, (self.old_src(target), (found.site.lo, found.site.hi)))?;
        let (new, _) = self.src(target, Side::New)?;
        let elems = new.elems(&new.list_of(a, b)?);
        let first = elems.iter().position(|elem| elem.hi > a)?;
        let last = elems.iter().rposition(|elem| elem.lo < b)?;
        let run = if after {
            elems.get(last + 1..last + 1 + count)?
        } else {
            elems.get(first.checked_sub(count)?..first)?
        };
        Some((run.first()?.lo, run.last()?.hi))
    }
}
