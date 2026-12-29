//! The statement `move … to KIND NAME [in KIND NAME]…`: a move into an item that the new
//! tree names.
//!
//! The target is the one item of that path in the new tree. When a different statement adds
//! the target whole (`add trait B`), the add takes the text of the new tree, but it leaves the
//! range of the moved node open, and the move fills it with the old node and the edits of its
//! inner statements. When the target is an old item, the move goes into it at the place that
//! the new tree shows, as an `add` with no anchor.

use semilla_syntax::lang::Lang;

use crate::edits::{Edit, Part};
use crate::eval::{Done, Eval};
use crate::intent::{Entry, Moved, ScopeName};
use crate::ops::{Found, Side};
use crate::pattern::{Accept, Holes, Site};
use crate::scope::{ItemScope, Place, Scope};
use crate::source::Source;

/// A range of the new tree that a move fills inside an item that a different statement adds.
#[derive(Clone, Debug)]
pub(crate) struct Slot {
    pub(crate) stmt: usize,
    pub(crate) file: String,
    pub(crate) lo: usize,
    pub(crate) hi: usize,
    /// The text of the target for a message.
    pub(crate) target: String,
    /// For a move into an old item: its edits at the place among old neighbors, or the reason
    /// why that place is not found. They apply when no statement adds code that holds the slot.
    pub(crate) unplaced: Option<Result<Vec<Edit>, String>>,
}

/// The edit that holds a slot and the byte of the new text where its first text part starts.
type Holder = Option<(usize, usize)>;

/// The node of the new tree that the NEW of a `wrap` fits, and the text of the new tree from
/// its start to the wrapped code: a move fills a slot there.
#[derive(Clone, Debug)]
pub(crate) struct WrapNode {
    pub(crate) stmt: usize,
    pub(crate) file: String,
    pub(crate) lo: usize,
    pub(crate) hi: usize,
    pub(crate) before: String,
}

impl Slot {
    /// The edits of a slot that no statement holds, or its statement and the reason why it is
    /// false.
    fn alone(&self) -> Result<(usize, Vec<Edit>), (usize, String)> {
        match &self.unplaced {
            Some(Ok(edits)) => Ok((self.stmt, edits.clone())),
            Some(Err(message)) => Err((self.stmt, message.clone())),
            None => Err((
                self.stmt,
                format!(
                    "no statement adds {}; write `add {}`: the add leaves the moved code open, and this move fills it",
                    self.target, self.target
                ),
            )),
        }
    }
}

impl Eval<'_> {
    /// The edits of a move into an item by its path.
    pub(crate) fn move_into(&mut self, id: usize, (old, into, inner): (&Moved, &[ScopeName], &[Entry]), ctx: &[Place]) -> Result<Done, String> {
        if let [hole] = into
            && hole.kind == crate::intent::HOLE_KIND
        {
            return self.move_to_hole(id, (old, &hole.name, inner), ctx);
        }
        let (place, found) = self.moved_site(old, ctx)?;
        let src = self.old_src(&place);
        let target = self.target_item(into, src.lang);
        let twin = target.as_ref().ok().and_then(|target| {
            let (lo, hi) = self.new_twin(target, (src, (found.site.lo, found.site.hi)))?;
            Some((target.new_file.clone(), Scope::of_range(self.new_src(target)?, lo, hi)))
        });
        if !inner.is_empty() {
            let mut site_place = self.site_place(&place, &found.site);
            if let Some((file, scope)) = twin.clone() {
                site_place.new_file = file;
                site_place.new = Some(scope);
            }
            self.entries(inner, &[site_place]);
        }
        let twin = twin.or_else(|| {
            let target = target.as_ref().ok()?;
            let (lo, hi) = self.inner_twin(id, (&place, &found.site), target)?;
            Some((target.new_file.clone(), Scope::of_range(self.new_src(target)?, lo, hi)))
        });
        let target = target?;
        let named = into.last().map_or_else(String::new, ScopeName::text);
        let split = || self.split_run(&target, (src, (found.site.lo, found.site.hi)));
        let (file, scope) = twin.ok_or_else(|| {
            split().unwrap_or_else(|| {
                format!(
                    "the new tree has no node of the moved code in {named}: the moved code with the edits of its inner statements must be one node there"
                )
            })
        })?;
        let new_src = self.new_src(&target).ok_or("the new tree has no such file")?;
        let lines = vec![
            self.site_line(&place, Side::Old, found.site.lo),
            self.site_line(&target, Side::New, target.new.map_or(scope.lo, |item| item.lo)),
        ];
        if let Some(decl) = self.declared(&target) {
            return Ok(self.body_of_decl(id, (&place, &found), &decl, lines));
        }
        let slot = Slot {
            stmt: id,
            file,
            lo: scope.lo,
            hi: scope.hi,
            target: named.clone(),
            unplaced: None,
        };
        let Some(old_item) = self.old_side(&target, into) else {
            return Ok(self.slot_move(slot, (&place, &found), lines));
        };
        let target = Place { old: old_item, ..target };
        let placed = self.moved_place(&target, new_src, (scope.lo, scope.hi)).map(|(point, partner)| {
            let mut done = self.move_parts(id, (&place, &found), (&target, point, None));
            if let (Some(insert), Some(last)) = (done.0.get_mut(1), into.last()) {
                insert.claim = Some(crate::neighbors::Claim {
                    anchor: partner.map(|(range, _, _)| range),
                    want: crate::neighbors::Want::Inside(last.kind.clone(), last.normal()),
                    shown: format!("in {named}"),
                });
            }
            done.0
        });
        let slot = Slot {
            unplaced: Some(placed),
            ..slot
        };
        Ok(self.slot_move(slot, (&place, &found), lines))
    }

    /// The inner statements of an `add` whose NEW has holes: each inner `move { OLD } to $x`
    /// fills the node of the new tree that `$x` fits. The `add` has one site.
    pub(crate) fn fill_holes(&mut self, inner: &[Entry], found: &[Found], ctx: &[Place]) -> Result<(), String> {
        if inner.is_empty() {
            return Ok(());
        }
        let [one] = found else {
            return Err(format!("an `add` with inner statements needs one site; it fits {} sites", found.len()));
        };
        let file = ctx[one.place].new_file.clone();
        let holes = one
            .site
            .binds
            .iter()
            .filter(|bind| !bind.again)
            .map(|bind| (bind.name.clone(), file.clone(), bind.lo, bind.hi))
            .collect();
        let outer = std::mem::replace(&mut self.add_holes, holes);
        self.entries(inner, ctx);
        self.add_holes = outer;
        Ok(())
    }

    /// The edits of `move { OLD } to $x` inside an `add`: the old code leaves its place, and
    /// `fill_slots` puts it into the text of the `add` at the node that the hole `$x` fits, so
    /// its tokens are moved, not written.
    fn move_to_hole(&mut self, id: usize, (old, hole, inner): (&Moved, &str, &[Entry]), ctx: &[Place]) -> Result<Done, String> {
        let Some((_, file, lo, hi)) = self.add_holes.iter().find(|(name, ..)| name == hole).cloned() else {
            return Err(format!(
                "no hole `${hole}` in the NEW of an outer `add`: `move {{ … }} to ${hole}` is an inner statement of an `add` whose NEW has `${hole}` where the new tree has the moved code"
            ));
        };
        let (place, found) = self.moved_site(old, ctx)?;
        let new = &self.trees.new[&file];
        // A hole binds a statement with no `;`, and the moved code goes with its own.
        let ends = |src: &Source, at: usize| src.tokens.toks.get(at).is_some_and(|tok| tok.text == ";");
        let src = self.old_src(&place);
        let end = src.snap_end(src.snap_start(found.site.lo, found.site.hi), found.site.hi);
        let hi = if ends(src, end - 1) && ends(new, hi) { hi + 1 } else { hi };
        let new_place = Place {
            new_file: file.clone(),
            new: Some(Scope::of_range(new, lo, hi)),
            ..place.clone()
        };
        if !inner.is_empty() {
            let mut site_place = self.site_place(&place, &found.site);
            site_place.new_file.clone_from(&file);
            site_place.new = new_place.new;
            self.entries(inner, &[site_place]);
        }
        let lines = vec![
            self.site_line(&place, Side::Old, found.site.lo),
            self.site_line(&new_place, Side::New, lo),
        ];
        let slot = Slot {
            stmt: id,
            file,
            lo,
            hi,
            target: format!("`${hole}`"),
            unplaced: None,
        };
        Ok(self.slot_move(slot, (&place, &found), lines))
    }

    /// The edits of a move whose node of the new tree a different statement adds: the moved
    /// code leaves its old place, and `fill_slots` puts it into the text of that statement.
    pub(crate) fn slot_move(&mut self, slot: Slot, (place, found): (&Place, &Found), lines: Vec<(String, usize)>) -> Done {
        let (whole, hole) = Eval::elem_bytes(self.old_src(place), &found.site, true);
        let hole = hole.unwrap_or(whole);
        let delete = Edit {
            file: place.file.clone(),
            start: whole.0,
            end: whole.1,
            stmt: slot.stmt,
            parts: vec![Part::Export(hole.0, hole.1)],
            order: None,
            origin: None,
            claim: None,
        };
        self.slots.push(slot);
        (vec![delete], lines)
    }

    /// The old declaration that a target fn of the new tree gives a body: the one old fn with
    /// no body whose tokens from `fn` to its `;` are the tokens of the target from `fn` to its
    /// body (an end `,` does not count). The declaration can stay or move. The file and the
    /// token of its `;`.
    fn declared(&self, target: &Place) -> Option<(String, usize)> {
        let new = self.new_src(target)?;
        let item = target.new?;
        let head = |src: &Source, node: &semilla_syntax::rs::SyntaxNode| {
            let decl = <semilla_syntax::rs::ast::Fn as semilla_syntax::rs::AstNode>::cast(node.clone())?;
            let start = src.tok_range(&decl.fn_token()?.into()).0;
            let end = match (decl.body(), decl.semicolon_token()) {
                (Some(body), None) => {
                    src.tok_range(&semilla_syntax::rs::NodeOrToken::Node(semilla_syntax::rs::AstNode::syntax(&body).clone()))
                        .0
                }
                (None, Some(semi)) => src.tok_range(&semi.into()).0,
                _ => return None,
            };
            let comma = usize::from(end > start && src.tokens.toks[end - 1].text == ",");
            let texts: Vec<String> = src.tokens.toks[start..end - comma].iter().map(|tok| tok.text.clone()).collect();
            Some((texts, end))
        };
        let fns = |src: &'_ crate::source::Source| {
            crate::scope::ItemScope::all(src)
                .iter()
                .filter(|scope| scope.kind == "fn")
                .cloned()
                .collect::<Vec<_>>()
        };
        let in_trait = |scope: &crate::scope::ItemScope| {
            scope
                .node
                .parent()
                .and_then(|list| list.parent())
                .is_some_and(|parent| parent.kind() == semilla_syntax::rs::SyntaxKind::TRAIT)
        };
        // Only a provided method of a trait is a declaration that takes a body.
        let made = fns(new)
            .into_iter()
            .find(|scope| scope.range(new) == (item.lo, item.hi) && in_trait(scope))?;
        let (want, _) = head(new, &made.node)?;
        // Each old declaration of the name with `;`, and true when its head has the tokens of
        // the new head. A different statement can change the head (`replace { u8 } => { u16 }`
        // inside the move of the declaration): then the one declaration of the name is it.
        let found: Vec<(String, usize, bool)> = self
            .trees
            .old
            .iter()
            .flat_map(|(file, old)| {
                fns(old)
                    .into_iter()
                    .filter(|scope| scope.name == made.name && in_trait(scope))
                    .filter_map(|scope| head(old, &scope.node))
                    .filter(|(_, end)| old.tokens.toks[*end].text == ";")
                    .map(|(texts, end)| (file.clone(), end, texts == want))
                    .collect::<Vec<_>>()
            })
            .collect();
        let equal: Vec<(String, usize, bool)> = found.iter().filter(|(_, _, same)| *same).cloned().collect();
        match (equal.as_slice(), found.as_slice()) {
            ([one], _) | (_, [one]) => Some((one.0.clone(), one.1)),
            _ => None,
        }
    }

    /// The edits of a move into a fn that an old declaration becomes: the moved code takes the
    /// place of the `;` of the declaration as its body, and goes with the declaration when a
    /// different statement moves it.
    fn body_of_decl(&self, id: usize, (place, found): (&Place, &Found), (file, semi): &(String, usize), lines: Vec<(String, usize)>) -> Done {
        let src = self.old_src(place);
        let (whole, hole) = Eval::elem_bytes(src, &found.site, true);
        let hole = hole.unwrap_or(whole);
        let block = src
            .nodes_at(found.site.lo)
            .iter()
            .any(|(end, kind)| *end == found.site.hi && *kind == semilla_syntax::rs::SyntaxKind::BLOCK_EXPR);
        let cross = *file != place.file;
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
        let (start, end) = self.trees.old[file].tokens.bytes(*semi, semi + 1);
        let parts = if block {
            vec![Part::Text(" ".to_string()), moved]
        } else {
            vec![Part::Text(" {\n".to_string()), moved, Part::Text("\n}".to_string())]
        };
        let insert = Edit {
            file: file.clone(),
            start,
            end,
            stmt: id,
            parts,
            order: None,
            origin: None,
            claim: None,
        };
        (vec![delete, insert], lines)
    }

    /// The twin of a moved node in the target after the edits of its inner statements: the one
    /// node of the same kind in the new scope of the target with the tokens of the moved code
    /// as the inner statements make it (`move { g(A(1)); } to fn t { rename A => B }`).
    pub(crate) fn inner_twin(&self, id: usize, (place, site): (&Place, &Site), target: &Place) -> Option<(usize, usize)> {
        let src = self.old_src(place);
        let lo = src.snap_start(site.lo, site.hi);
        let hi = src.snap_end(lo, site.hi);
        let kind = src.nodes_at(lo).iter().rfind(|(end, _)| *end == hi).map(|(_, kind)| *kind);
        let (start, end) = (src.tokens.toks[lo].start, src.tokens.toks[hi - 1].end);
        let edits: Vec<Edit> = self
            .edits
            .iter()
            .filter(|edit| edit.file == place.file && start <= edit.start && edit.end <= end && self.inner_of(edit.stmt, id))
            .cloned()
            .collect();
        if edits.is_empty() {
            return None;
        }
        let imports = std::collections::BTreeMap::new();
        let text = crate::edits::Compose {
            old: src,
            new_parses: false,
            imports: &imports,
            placed: &std::collections::BTreeMap::new(),
            blames: &std::collections::BTreeMap::new(),
            parents: &self.parents,
            places: false,
        }
        .run(&edits, &std::collections::BTreeMap::new())
        .text;
        let moved = crate::source::Source::part(text.get(start..text.len().checked_sub(src.tokens.text.len() - end)?)?, src.lang);
        let texts = || moved.tokens.toks.iter().map(|tok| tok.text.as_str());
        let (new, scope) = self.src(target, Side::New)?;
        // A node has a twin of its kind; a run of nodes has a twin that is a run of whole nodes.
        let count = moved.tokens.toks.len();
        let mut found: Vec<(usize, usize)> = new
            .nodes_in(scope.lo, scope.hi)
            .filter(|(a, _, k)| a + count <= scope.hi.min(new.tokens.toks.len()) && kind.is_none_or(|kind| *k == kind))
            .filter(|(a, _, _)| count > 0 && new.tokens.toks[*a..a + count].iter().map(|tok| tok.text.as_str()).eq(texts()))
            .filter(|(a, b, _)| kind.is_some() || (*b > *a && new.is_node_run(*a, a + count)))
            .map(|(a, _, _)| (a, a + count))
            .collect();
        found.dedup();
        let [one] = found.as_slice() else { return None };
        Some(*one)
    }

    /// True if statement `inner` is an inner statement of `outer`, at any depth.
    pub(crate) fn inner_of(&self, inner: usize, outer: usize) -> bool {
        self.parents
            .get(&inner)
            .is_some_and(|parent| *parent == outer || self.inner_of(*parent, outer))
    }

    /// The place and the one site of the moved code: a pattern or an item.
    fn moved_site(&self, old: &Moved, ctx: &[Place]) -> Result<(Place, Found), String> {
        match old {
            Moved::Pattern(block) => {
                let (_, found) = self.one_first(block, ctx, (Side::Old, Holes::Strict), &[Accept::Elem, Accept::Node])?;
                Ok((ctx[found.place].clone(), found))
            }
            Moved::Item(name) => {
                let item = self.one_item(name, ctx)?;
                let site = Site {
                    lo: item.old.lo,
                    hi: item.old.hi,
                    binds: Vec::new(),
                };
                Ok((item, Found { place: 0, site }))
            }
        }
    }

    /// The items of a path in a source, from a scope: each name narrows the scope.
    pub(crate) fn path_items(src: &Source, scope: Scope, path: &[ScopeName]) -> Vec<Scope> {
        path.iter().fold(vec![scope], |scopes, name| {
            scopes.iter().flat_map(|scope| Eval::items(src, scope, name)).collect()
        })
    }

    /// The one item of a name and its scopes in the new side of a file place: the scopes are
    /// items of the new tree, also new ones.
    pub(crate) fn new_in_path(&self, file: &Place, name: &ScopeName) -> Result<(usize, Scope), String> {
        let (src, scope) = self.new_side(file)?;
        let mut path: Vec<ScopeName> = name.within.iter().filter(|scope| scope.kind != "file").cloned().collect();
        path.push(ScopeName::plain(&name.kind, &name.name));
        let found = ItemScope::only_defined(Eval::path_items(src, scope, &path), |item| Some((src, *item)));
        let [one] = found.as_slice() else {
            let shown: Vec<String> = path.iter().rev().map(ScopeName::text).collect();
            // A target scope names the new tree: a scope by an old name that a `rename` changes
            // gets the new name in the answer.
            let hint = path[..path.len() - 1].iter().find_map(|scope| {
                self.renamed(scope).map(|to| {
                    format!(
                        "; a target scope names the new tree: `{}` is the old name, write `in {}`",
                        scope.text(),
                        to.text()
                    )
                })
            });
            return Err(format!(
                "the new tree has {} items `{}` in \"{}\"; one is needed{}",
                found.len(),
                shown.join(" in "),
                file.new_file,
                hint.unwrap_or_default()
            ));
        };
        Ok((0, *one))
    }

    /// The old places of the scopes of a new item, for the check that the old tree has no
    /// item of its name there: none when the old tree does not have the scopes.
    pub(crate) fn old_scopes(&self, file: &Place, name: &ScopeName) -> Vec<Place> {
        self.narrow(&name.within, std::slice::from_ref(file)).unwrap_or_default()
    }

    /// The place of the one target item of a path in the new tree, over each file: the old
    /// side is the whole old file, the new side is the item. The code of the move has the
    /// language `lang`, so its target has it too.
    fn target_item(&self, path: &[ScopeName], lang: Lang) -> Result<Place, String> {
        let added = self.trees.added.iter().filter_map(|file| self.file_place(file));
        let files: Vec<&str> = path
            .iter()
            .filter(|scope| scope.kind == "file")
            .map(|scope| scope.name.as_str())
            .collect();
        let path: Vec<ScopeName> = path.iter().filter(|scope| scope.kind != "file").cloned().collect();
        let path = path.as_slice();
        let found: Vec<Place> = self
            .top()
            .into_iter()
            .chain(added)
            .filter(|place| files.iter().all(|file| *file == place.new_file) && self.old_src(place).lang.is_family(lang))
            .flat_map(|place| {
                let items = self
                    .src(&place, Side::New)
                    .map_or_else(Vec::new, |(src, scope)| Eval::path_items(src, scope, path));
                items.into_iter().map(move |item| Place {
                    new: Some(item),
                    ..place.clone()
                })
            })
            .collect();
        let found = ItemScope::only_defined(found, |place| Some((self.new_src(place)?, place.new?)));
        // The chain in the order of the statement: the target first, then its scopes.
        let shown: Vec<String> = path.iter().rev().map(ScopeName::text).collect();
        match found.as_slice() {
            [one] => Ok(one.clone()),
            _ => Err(format!(
                "the new tree has {} items `{}`; one is needed: name its scope with `in KIND NAME` or `in file \"P\"` after the target",
                found.len(),
                shown.join(" in ")
            )),
        }
    }

    /// The old side of a target: the one item of its path in the old file, when no statement
    /// makes an item of that kind and name.
    fn old_side(&self, target: &Place, path: &[ScopeName]) -> Option<Scope> {
        let last = path.last()?;
        let key = (last.kind.clone(), last.normal());
        if self.trees.made_items.contains(&key) {
            return None;
        }
        let path: Vec<ScopeName> = path.iter().filter(|scope| scope.kind != "file").cloned().collect();
        let src = self.old_src(target);
        let old = ItemScope::only_defined(Eval::path_items(src, Scope::file(src), &path), |item| Some((src, *item)));
        let [one] = old.as_slice() else { return None };
        Some(*one)
    }

    /// Each slot goes into the text of the statement that writes the node of the new tree
    /// around it (see `holder`): the text of the new tree there becomes the text that the move
    /// exports. A slot with no such statement takes the edits of its move at an old place, or
    /// its statement is false.
    pub(crate) fn fill_slots(&mut self) {
        let slots = std::mem::take(&mut self.slots);
        let holders: Vec<Holder> = slots.iter().map(|slot| self.holder(slot)).collect();
        let edits: std::collections::BTreeSet<(usize, usize)> = holders.iter().flatten().copied().collect();
        let mut fails: Vec<(usize, String)> = edits.into_iter().flat_map(|holder| self.fill(holder, (&slots, &holders))).collect();
        let alone = slots.iter().zip(&holders).filter(|(_, holder)| holder.is_none()).map(|(slot, _)| slot);
        let (placed, unplaced): (Vec<_>, Vec<_>) = alone.map(Slot::alone).partition(Result::is_ok);
        fails.extend(unplaced.into_iter().filter_map(Result::err));
        placed.into_iter().flatten().for_each(|(stmt, edits)| {
            self.edits.retain(|edit| edit.stmt != stmt);
            self.edits.extend(edits);
        });
        for (stmt, message) in fails {
            self.fail_slot(stmt, &message);
        }
    }

    /// Makes the statement of a slot false: its edits go away.
    fn fail_slot(&mut self, stmt: usize, message: &str) {
        self.edits.retain(|edit| edit.stmt != stmt);
        self.results
            .iter_mut()
            .filter(|result| result.id == stmt)
            .for_each(|result| result.outcome = crate::eval::Outcome::Fail(message.to_string()));
    }

    /// Puts each slot of one holder into the text of its edit. The statements whose slot has
    /// no place there, with the message.
    fn fill(&mut self, (i, base): (usize, usize), (slots, holders): (&[Slot], &[Holder])) -> Vec<(usize, String)> {
        let mine: Vec<&Slot> = slots
            .iter()
            .zip(holders)
            .filter(|(_, holder)| **holder == Some((i, base)))
            .map(|(slot, _)| slot)
            .collect();
        // The NEW of a wrap takes the text of the new tree before its `…`, where the slot is.
        let stmt = self.edits[i].stmt;
        if let (Some(wrap), Some(first)) = (self.wraps.iter().find(|wrap| wrap.stmt == stmt), self.edits[i].parts.first_mut()) {
            *first = Part::Text(wrap.before.clone());
        }
        let copy = match self.edits[i].parts.as_slice() {
            [Part::Import(id)] => self
                .edits
                .iter()
                .position(|edit| edit.stmt == *id && matches!(edit.parts.last(), Some(Part::CopyOut))),
            parts if parts.iter().any(|part| matches!(part, Part::Copy(..))) => Some(i),
            _ => None,
        };
        let filled = match copy {
            Some(source) => self.split_copy((i, source), &mine),
            None => self.split((i, base), &mine),
        };
        let holder = self.edits[i].stmt;
        let message = |slot: &&Slot| {
            format!(
                "the moved code has no place in {}, which statement {holder} makes: the tool cannot put it there",
                slot.target
            )
        };
        if filled {
            Vec::new()
        } else {
            mine.iter().map(|slot| (slot.stmt, message(slot))).collect()
        }
    }

    /// The smallest node of the new tree that a different statement writes and that holds
    /// the slot: an insert of a node of the new tree, or the NEW of a `wrap`. The index of the
    /// edit and the byte of the new text where its first text part starts.
    fn holder(&self, slot: &Slot) -> Option<(usize, usize)> {
        let new = self.trees.new.get(&slot.file)?;
        let holds = |file: &str, lo: usize, hi: usize| file == slot.file && lo <= slot.lo && slot.hi <= hi;
        let inserts = self
            .edits
            .iter()
            .enumerate()
            .filter(|(_, edit)| edit.stmt != slot.stmt)
            .filter_map(|(i, edit)| {
                let origin = edit.origin.as_ref()?;
                holds(&origin.file, origin.lo, origin.hi).then(|| (origin.hi - origin.lo, i, new.lead_of(origin.lo, origin.hi)))
            });
        let wraps = self
            .wraps
            .iter()
            .filter(|wrap| wrap.stmt != slot.stmt && holds(&wrap.file, wrap.lo, wrap.hi))
            .filter_map(|wrap| {
                let i = self.edits.iter().position(|edit| edit.stmt == wrap.stmt)?;
                Some((wrap.hi - wrap.lo, i, new.tokens.toks[wrap.lo].start))
            });
        inserts.chain(wraps).min().map(|(_, i, base)| (i, base))
    }

    /// Cuts the ranges of the slots out of the text of the new tree in edit `i`, whose first
    /// text part starts at byte `base` of the new text, and puts the import of each move
    /// there. False when a slot is not inside that text part.
    fn split(&mut self, (i, base): (usize, usize), slots: &[&Slot]) -> bool {
        let Some(new) = slots.first().and_then(|slot| self.trees.new.get(&slot.file)) else {
            return false;
        };
        let mut cuts: Vec<(usize, usize, usize)> = slots
            .iter()
            .map(|slot| (new.lead_of(slot.lo, slot.hi) - base, new.tokens.toks[slot.hi - 1].end - base, slot.stmt))
            .collect();
        cuts.sort_unstable();
        let whole = |part: &Part| matches!(part, Part::Text(text) if new.tokens.text.get(base..base + text.len()) == Some(text.as_str()));
        let Some(k) = self.edits[i].parts.iter().position(whole) else {
            return false;
        };
        let Part::Text(text) = self.edits[i].parts[k].clone() else {
            return false;
        };
        if cuts.iter().any(|(_, hi, _)| *hi > text.len()) {
            return false;
        }
        let (mut parts, at) = cuts.iter().fold((Vec::new(), 0), |(mut parts, at), (lo, hi, stmt)| {
            parts.push(Part::Text(text.get(at..*lo).unwrap_or_default().to_string()));
            parts.push(Part::Import(*stmt));
            (parts, *hi)
        });
        parts.push(Part::Text(text.get(at..).unwrap_or_default().to_string()));
        self.edits[i].parts.splice(k..=k, parts);
        if let Some(origin) = self.edits[i].origin.as_mut() {
            origin.open.extend(slots.iter().map(|slot| (slot.lo, slot.hi)));
        }
        true
    }

    /// Puts the import of each move into the copy of insert `i`: at the place in the old item
    /// where the new tree has the moved node among the copied nodes (after the name, which the
    /// copy writes). False when a place is not found.
    fn split_copy(&mut self, (insert, source): (usize, usize), slots: &[&Slot]) -> bool {
        let edit = &self.edits[source];
        let Some(last) = edit.parts.iter().rposition(|part| matches!(part, Part::Copy(..))) else {
            return false;
        };
        let (Some(origin), Some(Part::Copy(first, _)), Part::Copy(after_name, end)) =
            (&self.edits[insert].origin, edit.parts.first(), &edit.parts[last])
        else {
            return false;
        };
        let (Some(new), Some(old)) = (self.trees.new.get(&origin.file), self.trees.old.get(&edit.file)) else {
            return false;
        };
        let (lo, hi) = old.tokens.range_of(*first, *end);
        let place = Place {
            file: edit.file.clone(),
            new_file: origin.file.clone(),
            old: Scope::of_range(old, lo, hi),
            new: Some(Scope::of_range(new, origin.lo, origin.hi)),
        };
        let points: Option<Vec<(usize, usize)>> = slots
            .iter()
            .map(|slot| {
                let point = self.place_of(&place, new, (slot.lo, slot.hi)).ok()?;
                (*after_name <= point && point <= *end).then_some((point, slot.stmt))
            })
            .collect();
        let Some(mut points) = points else { return false };
        points.sort_unstable();
        let (mut parts, at) = points.iter().fold((Vec::new(), *after_name), |(mut parts, at), (point, stmt)| {
            parts.push(Part::Copy(at, *point));
            parts.push(Part::Import(*stmt));
            (parts, *point)
        });
        parts.push(Part::Copy(at, *end));
        self.edits[source].parts.splice(last..=last, parts);
        true
    }
}
