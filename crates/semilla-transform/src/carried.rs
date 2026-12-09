//! The second pass of the pairs: the nodes that a move or a copy takes to a different parent,
//! and the same code at a new place.

use std::collections::BTreeSet;

use crate::pairs::{At, Coarse, Kind, Pairs, Record};
use crate::trace::{Carry, Prov};

/// The class of an element that can stand by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stand {
    Item,
    Stmt,
}

impl Stand {
    /// The class of a node that can stand by itself: an item, or a statement (also the tail
    /// of a block). A `use` item is no such node: it declares names in its own scope, so an
    /// equal `use` item under a different parent is a declaration of that scope.
    fn of(node: &semilla_syntax::rs::SyntaxNode) -> Option<Stand> {
        use semilla_syntax::rs::SyntaxKind;
        if node.kind() == SyntaxKind::USE {
            return None;
        }
        if crate::source::Source::is_item(node) {
            return Some(Stand::Item);
        }
        node.parent().filter(|parent| parent.kind() == SyntaxKind::STMT_LIST).map(|_| Stand::Stmt)
    }
}

/// The statement number of a hit that is a note: equal code under two statements that is no
/// definition, which the pairs list as code that possibly moved.
const NOTE: usize = usize::MAX;

/// True if a node is a definition: an item with a name (a function, also a declaration in a
/// trait, a struct, an enum, a union, a trait, a constant, a static, a type alias, a macro
/// definition), an impl, or a module with a block. A definition has an identity, at each size:
/// an equal one at a new place is that item, not a chance. A declaration of a name in its own
/// scope (`use`, `extern crate`, `mod NAME;`), a macro call, and an extern block are none.
fn defines(node: &semilla_syntax::rs::SyntaxNode) -> bool {
    use semilla_syntax::rs::SyntaxKind;
    match node.kind() {
        SyntaxKind::MODULE => node.children().any(|child| child.kind() == SyntaxKind::ITEM_LIST),
        kind => [
            SyntaxKind::FN,
            SyntaxKind::STRUCT,
            SyntaxKind::ENUM,
            SyntaxKind::UNION,
            SyntaxKind::TRAIT,
            SyntaxKind::IMPL,
            SyntaxKind::CONST,
            SyntaxKind::STATIC,
            SyntaxKind::TYPE_ALIAS,
            SyntaxKind::MACRO_RULES,
            SyntaxKind::MACRO_DEF,
        ]
        .contains(&kind),
    }
}

impl Pairs {
    /// Pairs each new node that a move or a copy carries with its old node.
    pub(crate) fn carried(&mut self) {
        let news = std::mem::take(self.pending_new());
        for f in news {
            self.carried_one(f);
        }
        let olds = std::mem::take(self.pending_old());
        for o in olds {
            self.carried_out(o);
        }
    }

    fn carried_one(&mut self, f: At) {
        // A node that new code wraps is kept already.
        if self
            .records
            .iter()
            .any(|r| matches!(r.kind, Kind::Kept | Kind::Moved) && r.new.as_slice() == std::slice::from_ref(&f))
        {
            return;
        }
        let Some(o) = self.source_of(&f) else {
            let stmts = self.made_stmts(&f);
            self.records.push(Record::of(Kind::Added, (Vec::new(), vec![f]), stmts));
            return;
        };
        // A newly added impl can hold several copied methods. Its own tokens belong to the
        // add, and the copied tokens inside it belong to the individual methods.
        let els = &self.new_els[&f.0];
        let container = &els.list[f.1];
        if matches!(self.carry(&f), Some(Carry::Copy(_)))
            && container.kind != self.old_els[&o.0].list[o.1].kind
            && (container.lo..container.hi)
                .filter(|i| els.at_tok(*i) == Some(f.1))
                .all(|i| !matches!(self.map.toks[&f.0].0[i], Prov::Old { .. }))
        {
            let children = els.children(Some(f.1));
            self.records
                .push(Record::of(Kind::Added, (Vec::new(), vec![f.clone()]), self.made_stmts(&f)));
            for child in children {
                let at = (f.0.clone(), child);
                if self.source_of(&at).is_some() {
                    self.carried_one(at);
                }
            }
            return;
        }
        // New code around the carried node (a copy whose head a statement writes again): the
        // partner of the old node is the element inside that is equal to it.
        if let Some(d) = self.inside_equal(&o, &f) {
            let stmts = self.made_stmts(&f);
            self.records.push(Record::of(Kind::Added, (Vec::new(), vec![f]), stmts));
            self.carried_one(d);
            return;
        }
        // A comment unit that a statement removes or makes is a change of the carried node.
        let same = self.equal(&o, &f) && self.made_stmts(&f).is_empty() && !self.units_changed(&o, &f);
        let carry = self.carry(&f).unwrap_or(Carry::None);
        let mut stmts = self.made_stmts(&f);
        let kind = match carry {
            Carry::Copy(stmt) => {
                stmts.insert(stmt);
                Kind::Copied
            }
            Carry::Move(stmt) => {
                stmts.insert(stmt);
                Kind::Moved
            }
            // No statement carries the text: a statement writes a new parent around it (an
            // added item under the doc lines of an old item that stays).
            Carry::None => {
                if stmts.is_empty() {
                    stmts = self.enclosing_stmt(&f);
                }
                Kind::Moved
            }
        };
        self.pending_old().retain(|old| *old != o);
        let mut record = Record::of(kind, (vec![o.clone()], vec![f.clone()]), stmts);
        record.changed = !same;
        self.records.push(record);
        if kind == Kind::Moved && !same {
            self.relink(&o, &f);
        }
        if let (false, Carry::Copy(stmt)) = (same, carry) {
            self.copy_link(&o, &f, stmt);
        }
    }

    /// Pairs the children of a copy that changes (`o` is the old item, `f` the copy). A new
    /// child that the copy carries pairs with its old child; the other new children are made
    /// by inner statements, and the other old children are the ones that an inner statement
    /// changes in the copy (the smallest edit that overlaps the child, outside its holes). These form one unit for each statement, with the granularity
    /// rule: an old child and a new child of one statement with equal tokens is coarse.
    fn copy_link(&mut self, o: &At, f: &At, copy: usize) {
        let (ofile, nfile) = (o.0.clone(), f.0.clone());
        let olds = self.old_els[&ofile].children(Some(o.1));
        let news = self.new_els[&nfile].children(Some(f.1));
        let mut used = BTreeSet::new();
        let mut made = Vec::new();
        for n in news {
            let source = self.source_of(&(nfile.clone(), n)).filter(|(_, c)| olds.contains(c));
            match source {
                Some(c) if self.carry(&(nfile.clone(), n)) == Some(Carry::Copy(copy)) && used.insert(c.1) => {
                    let same = self.equal(&c, &(nfile.clone(), n)) && self.made_stmts(&(nfile.clone(), n)).is_empty();
                    let mut stmts = self.made_stmts(&(nfile.clone(), n));
                    stmts.insert(copy);
                    let mut record = Record::of(Kind::Copied, (vec![c.clone()], vec![(nfile.clone(), n)]), stmts);
                    record.changed = !same;
                    self.records.push(record);
                    if !same {
                        self.copy_link(&c, &(nfile.clone(), n), copy);
                    }
                }
                _ => made.push(n),
            }
        }
        let owner = |c: &usize| {
            let el = &self.old_els[&ofile].list[*c];
            let edits = self.map.edits.get(&ofile).map_or(&[][..], Vec::as_slice);
            edits
                .iter()
                .filter(|edit| edit.2 != copy && edit.0 < el.end && el.start < edit.1)
                .filter(|edit| !edit.3.iter().any(|(lo, hi)| *lo <= el.start && el.end <= *hi))
                .min_by_key(|edit| edit.1 - edit.0)
                .map_or(0, |edit| edit.2)
        };
        let changed: Vec<(usize, usize)> = olds.iter().filter(|c| !used.contains(*c)).map(|c| (owner(c), *c)).collect();
        let made: Vec<(usize, usize)> = made.into_iter().map(|n| (self.first_stmt_new(&(nfile.clone(), n)), n)).collect();
        let stmts: BTreeSet<usize> = changed.iter().chain(&made).map(|(stmt, _)| *stmt).collect();
        let pick = |side: &[(usize, usize)], stmt: usize| side.iter().filter(|(s, _)| *s == stmt).map(|(_, el)| *el).collect::<Vec<_>>();
        for stmt in stmts {
            let parents = ((ofile.clone(), Some(o.1)), (nfile.clone(), Some(f.1)));
            self.stmt_unit(&parents, stmt, (&pick(&changed, stmt), &pick(&made, stmt)));
        }
    }

    /// An old node whose tokens go to a node that a different unit holds: a move into it.
    fn carried_out(&mut self, o: At) {
        if self.records.iter().any(|r| r.old.as_slice() == std::slice::from_ref(&o)) {
            return;
        }
        let (file, index) = &o;
        let el = &self.old_els[file].list[*index];
        // A node whose head is gone is removed when a move takes only some of its children.
        let children = self.old_els[file].children(Some(*index));
        // The move is a different statement than the one that removes the head (an inline
        // takes its body and removes its fn in one statement).
        let moved = || {
            let edits = self.map.edits.get(file).map_or(&[][..], Vec::as_slice);
            let remover = edits
                .iter()
                .filter(|(start, end, _, holes)| *start <= el.start && el.start < *end && !holes.iter().any(|(a, b)| *a <= el.start && el.start < *b))
                .min_by_key(|(start, end, _, _)| end - start)
                .map(|(_, _, stmt, _)| *stmt);
            self.map.images[file].0[el.lo..el.hi]
                .iter()
                .flatten()
                .any(|(nfile, tok)| matches!(self.map.toks[nfile].0[*tok], Prov::Old { carry: Carry::Move(stmt), .. } if Some(stmt) != remover))
        };
        if self.map.images[file].0[el.lo].is_none() && !children.is_empty() && moved() {
            self.records
                .push(Record::of(Kind::Removed, (vec![o.clone()], Vec::new()), BTreeSet::new()));
            for child in children {
                self.carried_out((file.clone(), child));
            }
            return;
        }
        let image = self.map.images[file].0[el.lo..el.hi].iter().flatten().next().cloned();
        let Some((nfile, tok)) = image else { return };
        let Some(n) = self.new_els[&nfile].at_tok(tok) else { return };
        let same = self.equal(&o, &(nfile.clone(), n));
        let mut record = Record::of(Kind::Moved, (vec![o], vec![(nfile, n)]), BTreeSet::new());
        record.changed = !same;
        self.records.push(record);
    }

    /// The element strictly inside new element `f` that has equal tokens with old element `o`
    /// and holds each image of it, when `f` is not equal to `o`.
    fn inside_equal(&self, o: &At, f: &At) -> Option<At> {
        if self.equal(o, f) {
            return None;
        }
        let (nfile, n) = f;
        let els = &self.new_els[nfile];
        let end = els.list[*n].hi;
        (*n + 1..els.list.len())
            .take_while(|k| els.list[*k].lo < end)
            .map(|k| (nfile.clone(), k))
            .find(|d| self.equal(o, d) && self.source_of(d).as_ref() == Some(o))
    }

    /// The smallest old node that holds each old token of new node `f` with the carry of its
    /// first old token (a declaration that a move takes and a body that a different move puts
    /// into it come from the declaration).
    pub(crate) fn source_of(&self, (file, n): &At) -> Option<At> {
        let el = &self.new_els[file].list[*n];
        let sources: Vec<(&String, usize, Carry)> = self.map.toks[file].0[el.lo..el.hi]
            .iter()
            .filter_map(|prov| match prov {
                Prov::Old { file, index, carry } if self.map.old[file].tokens.toks.len() > *index => Some((file, *index, *carry)),
                _ => None,
            })
            .collect();
        let (ofile, first, carry) = *sources.first()?;
        let last = sources.iter().filter(|(f, _, c)| *f == ofile && *c == carry).map(|(_, i, _)| *i).max()?;
        let els = &self.old_els[ofile];
        let holds = |i: &usize| els.list[*i].lo <= first && last < els.list[*i].hi;
        std::iter::successors(els.at_tok(first), |i| els.list[*i].parent)
            .find(holds)
            .map(|i| (ofile.clone(), i))
    }

    fn made_stmts(&self, (file, n): &At) -> BTreeSet<usize> {
        let el = &self.new_els[file].list[*n];
        self.map.toks[file].0[el.lo..el.hi]
            .iter()
            .filter_map(|prov| match prov {
                Prov::Made(stmt) => Some(*stmt),
                _ => None,
            })
            .collect()
    }

    /// The statements of the coarse units with equal elements.
    fn equal_stmts(&self) -> BTreeSet<usize> {
        self.coarse
            .iter()
            .filter(|coarse| !coarse.equal.is_empty())
            .map(|coarse| coarse.stmt)
            .collect()
    }

    /// The same code at a new place: an old element that a unit removes and a new element that
    /// a unit writes, with equal tokens, under two parents that do not pair. Only a run of whole
    /// items or of whole statements can be such code (see [`Stand::of`]); a part of a head (a
    /// parameter, a generic, an attribute, a `use` leaf) and an expression inside a statement
    /// never are. The one definition for each kind of statement (an item statement, a file
    /// statement, a group):
    /// - one statement removes and writes the run: context (written text that is equal on the
    ///   two sides, or code under a hole whose class `holes.rs` decides), no answer;
    /// - two statements remove and write it, and each element of the run is a definition (see
    ///   [`defines`]): COARSE, the item moved;
    /// - else (a statement, a declaration such as `mod NAME;`, under two statements): a note.
    ///   Equal statements are common in real code, so the check cannot know which one moved;
    ///   the pairs list each such pair with its two places, and a writer says `move` where the
    ///   code moved.
    ///
    /// So the answer for a statement depends on its own code and its partner, never on a
    /// different file or on how many equal nodes the change has. A group (old elements that
    /// one statement replaces with new elements) counts on each side, so a run of statements
    /// that goes into a new block is such code (a `wrap` says it).
    pub(crate) fn moved_inside(&mut self) {
        let olds = self.below_units(&[Kind::Removed, Kind::Group, Kind::Changed], true);
        let news = self.below_units(&[Kind::Added, Kind::Group, Kind::Changed], false);
        // A unit with equal elements says more than a unit of one element inside another
        // (`inside.rs`): it takes the place of such a unit of the same statement.
        let known = self.equal_stmts();
        let hits = news.iter().fold(Vec::new(), |hits, (n, stmt)| self.hit(&olds, (&news, n, *stmt), hits));
        self.small = hits.iter().filter(|(stmt, _)| *stmt == NOTE).map(|(_, pair)| pair.clone()).collect();
        let stmts: BTreeSet<usize> = hits
            .iter()
            .map(|(stmt, _)| *stmt)
            .filter(|stmt| *stmt != 0 && *stmt != NOTE && !known.contains(stmt))
            .collect();
        let found: Vec<Coarse> = stmts
            .into_iter()
            .map(|stmt| {
                let equal: Vec<(At, At)> = hits.iter().filter(|(s, _)| *s == stmt).map(|(_, pair)| pair.clone()).collect();
                Coarse {
                    stmt,
                    old: equal.iter().map(|(o, _)| o.clone()).collect(),
                    new: equal.iter().map(|(_, n)| n.clone()).collect(),
                    equal,
                    unique: false,
                }
            })
            .collect();
        self.coarse.extend(found);
        let equal = self.equal_stmts();
        self.coarse.retain(|coarse| !coarse.equal.is_empty() || !equal.contains(&coarse.stmt));
    }

    /// Each element at or below a unit of one of the kinds, with the first statement of the unit.
    fn below_units(&self, kinds: &[Kind], old: bool) -> std::collections::BTreeMap<At, usize> {
        let roots: Vec<(At, usize)> = self
            .records
            .iter()
            .filter(|r| kinds.contains(&r.kind))
            .flat_map(|r| {
                let ats = if old { r.old.clone() } else { r.new.clone() };
                ats.into_iter().map(move |at| (at, r.stmts.first().copied().unwrap_or(0)))
            })
            .collect();
        let els = |file: &String| if old { &self.old_els[file] } else { &self.new_els[file] };
        roots
            .iter()
            .flat_map(|((file, root), stmt)| {
                let list = els(file);
                (*root..list.list.len())
                    .take_while(|i| std::iter::successors(Some(*i), |k| list.list[*k].parent).any(|k| k == *root))
                    .map(move |i| ((file.clone(), i), *stmt))
            })
            .collect()
    }

    /// The hits with the pairs that start at new element `n`, when `n` is no part of a hit:
    /// the longest run of items or of statements from `n` that equals a run of removed ones
    /// of the same class, with the rules of [`Pairs::moved_inside`]. A new element that holds
    /// an old token has its partner by a statement (a move, an extract, a copy), so an equal
    /// removed element is removed code.
    fn hit(
        &self,
        olds: &std::collections::BTreeMap<At, usize>,
        (news, n, stmt): (&std::collections::BTreeMap<At, usize>, &At, usize),
        mut hits: Vec<(usize, (At, At))>,
    ) -> Vec<(usize, (At, At))> {
        let inside = |at: &At| {
            let list = &self.new_els[&at.0];
            hits.iter()
                .any(|(_, (_, h))| h.0 == at.0 && std::iter::successors(Some(at.1), |k| list.list[*k].parent).any(|k| k == h.1))
        };
        // An item can always be said with a move (`move fn g to trait B` into a new parent),
        // and a run of statements in a new block with a `wrap`.
        let Some(class) = self.stands(n, false).filter(|_| !inside(n) && !self.holds_old(n)) else {
            return hits;
        };
        let old_fits = |o: &At, n: &At| self.stands(o, true) == Some(class) && self.gone(o) && self.equal(o, n) && !self.carries(o, n);
        let candidates = olds.keys().filter(|o| old_fits(o, n));
        let runs = candidates.map(|o| {
            let step = |pair: &(At, At)| {
                let next = (self.sibling(&pair.0, true)?, self.sibling(&pair.1, false)?);
                (olds.contains_key(&next.0) && news.get(&next.1) == Some(&stmt) && old_fits(&next.0, &next.1)).then_some(next)
            };
            std::iter::successors(Some((o.clone(), n.clone())), step).collect::<Vec<(At, At)>>()
        });
        // Of equal runs, the one that the same statement removes, else the one in an item of
        // the same name: an equal line of a different function is no partner.
        let best = runs.max_by_key(|run| (run.len(), self.near(&run[0].0, n, stmt))).unwrap_or_default();
        let own = !best.is_empty() && best.iter().all(|(o, _)| olds.get(o) == Some(&stmt));
        let defined = |((file, o), _): &(At, At)| self.old_els[file].list[*o].node.as_ref().is_some_and(defines);
        // Code that one statement removes and writes again is context: written text, or code
        // under a hole whose class `holes.rs` decides.
        if !own {
            hits.extend(best.into_iter().map(|pair| (if defined(&pair) { stmt } else { NOTE }, pair)));
        }
        hits
    }

    /// True if no token of old element `o` has an image in the new tree.
    fn gone(&self, (file, o): &At) -> bool {
        let el = &self.old_els[file].list[*o];
        self.map.images[file].0[el.lo..el.hi].iter().all(Option::is_none)
    }

    /// How near old element `o` is to new element `n` of statement `stmt`: the same statement
    /// removes it, and its nearest named item has the label of that of `n`.
    fn near(&self, o: &At, n: &At, stmt: usize) -> (bool, bool) {
        let item = |els: &crate::elems::Els, i: usize| {
            std::iter::successors(els.list[i].parent, |k| els.list[*k].parent)
                .map(|k| els.list[k].label.clone())
                .find(|label| label.split_once(' ').is_some_and(|(kind, _)| crate::intent::KINDS.contains(&kind)))
        };
        let same_item = item(&self.old_els[&o.0], o.1) == item(&self.new_els[&n.0], n.1);
        (self.first_stmt_old(o) == stmt, same_item)
    }

    /// The class of element `i` (see [`Stand::of`]).
    fn stands(&self, (file, i): &At, old: bool) -> Option<Stand> {
        let el = if old {
            &self.old_els[file].list[*i]
        } else {
            &self.new_els[file].list[*i]
        };
        el.node.as_ref().and_then(Stand::of)
    }

    /// The next element in the same list as element `i`.
    fn sibling(&self, (file, i): &At, old: bool) -> Option<At> {
        let els = if old { &self.old_els[file] } else { &self.new_els[file] };
        let el = &els.list[*i];
        (*i + 1..els.list.len())
            .find(|j| els.list[*j].parent == el.parent && els.list[*j].list == el.list)
            .map(|j| (file.clone(), j))
    }
}
