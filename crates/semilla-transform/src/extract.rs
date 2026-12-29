//! The statements that move a run of statements between a body and the body of a new or a
//! removed item: an extract (`move { RUN } => { CALL } to fn NAME`) and an inline
//! (`inline fn NAME into { SITE }`).
//!
//! The moved run is a hole of the old text, so inner statements change it. The head of the new
//! item (its docs, attributes, signature, and braces) is text of the new tree, as an `add`
//! takes it; the place check of an `add` shows its place. The CALL text takes the place of the
//! run in the old body. An inline removes the old item and puts the statements of its body in
//! place of the one SITE. A wrap (`wrap { OLD } => { if c { … } }`) puts the old code
//! unchanged into new code around it: the old code is a hole of the NEW text at its `…`.

use semilla_syntax::lang::marks;

use crate::edits::{Edit, Part};
use crate::eval::{Done, Eval};
use crate::intent::{Block, Entry, ScopeName};
use crate::ops::Side;
use crate::pattern::{Accept, Holes, Pattern, Site};
use crate::scope::{Place, Scope};
use crate::source::Source;

/// An extract: the old run, the text in its place, the new item, and the inner statements.
pub(crate) struct Extract<'a> {
    pub(crate) old: &'a Block,
    pub(crate) call: &'a Block,
    pub(crate) item: &'a ScopeName,
    pub(crate) at: Option<&'a crate::intent::Anchor>,
    pub(crate) inner: &'a [Entry],
}

impl Source {
    /// The open and the close brace of the body at the end of the item `lo..hi`.
    pub(crate) fn body_braces(&self, (lo, hi): (usize, usize)) -> Option<(usize, usize)> {
        let toks = &self.tokens.toks;
        let close = (lo..hi).rev().find(|i| toks[*i].text == "}")?;
        let open = (lo..close).find(|i| toks[*i].text == "{" && self.tokens.tree_end[*i] == close + 1)?;
        Some((open, close))
    }
}

impl Eval<'_> {
    /// The edits of an extract: the run becomes the CALL text, and the new item is its head
    /// from the new tree around the run.
    pub(crate) fn extract(&mut self, id: usize, ex: &Extract, ctx: &[Place]) -> Result<Done, String> {
        let (_, found) = self.one_first(ex.old, ctx, (Side::Old, Holes::Strict), &[Accept::Elem, Accept::Node])?;
        let place = ctx[found.place].clone();
        self.record_holes(id, &place.file, &found.site);
        // `in file "P"` after the name puts the new item into P: the run goes there as a move
        // to a different file.
        let path = ex
            .item
            .within
            .iter()
            .rfind(|scope| scope.kind == "file")
            .map_or(place.file.as_str(), |scope| scope.name.as_str());
        let file = self
            .file_place(path)
            .ok_or_else(|| format!("the file \"{path}\" of the new item is not an old source file"))?;
        let cross = file.file != place.file;
        let (_, item) = if ex.item.within.is_empty() {
            self.new_item(ex.item, std::slice::from_ref(&file))?
        } else {
            self.new_in_path(&file, ex.item)?
        };
        let olds = self.old_scopes(&file, ex.item);
        olds.iter().try_for_each(|scope| self.not_in_old(scope, ex.item))?;
        // The scopes of the new item are new: the statement that adds them holds the item,
        // and the run fills its body.
        let open_item = self.new_scope(&file, item);
        let new = self.new_src(&file).ok_or("the new tree has no such file")?;
        let (open, close) = new.body_braces((item.lo, item.hi)).ok_or("the new item has no body in braces")?;
        if !ex.inner.is_empty() {
            let site_place = Place {
                new: Some(Scope::of_range(new, open + 1, close)),
                new_file: file.new_file.clone(),
                ..self.site_place(&place, &found.site)
            };
            self.entries(ex.inner, &[site_place]);
        }
        if let Some((target, true)) = open_item {
            return Ok(self.extract_into_new(id, (target, &place, &found.site), (&file, open, close), ex.call));
        }
        // An outer item that is new and that no statement adds is text of the extract too.
        let made = match &open_item {
            Some((_, false)) => self.new_outer(&file, item).unwrap_or((item.lo, item.hi)),
            _ => (item.lo, item.hi),
        };
        let whole_file = std::slice::from_ref(&file);
        let point = match ex.at {
            Some(anchor) => self.anchor_point(anchor, whole_file)?.1,
            None => self.place_of(&file, new, made).map_err(|error| match &open_item {
                Some((target, _)) => format!(
                    "no statement adds {target}, which holds the new item: write `add {target}`; the add leaves the body of the new item open, and the run fills it"
                ),
                None => error,
            })?,
        };
        let src = self.old_src(&place);
        let (whole, hole) = Eval::elem_bytes(src, &found.site, false);
        let hole = hole.unwrap_or(whole);
        let text = &new.tokens.text;
        let head = text[new.lead(made.0)..new.tokens.toks[open].end].to_string();
        let tail = text[new.tokens.toks[close].start..new.trail(made.1, false)].to_string();
        let moved = if cross { Part::Import(id) } else { Part::Old(hole.0, hole.1) };
        let parts = vec![Part::Text(head), moved, Part::Text(tail)];
        let origin = Eval::origin(&file, new, made);
        let mut insert = Eval::insert(&file, point, (parts, Some(Edit::node_order(made.0)), origin), id);
        insert.claim = ex.at.and_then(|anchor| self.anchor_claim(anchor, whole_file));
        let call = Edit {
            file: place.file.clone(),
            start: whole.0,
            end: whole.1,
            stmt: id,
            parts: Eval::call_parts(src, &found.site, ex.call),
            order: None,
            origin: None,
            claim: None,
        };
        let lines = vec![
            self.site_line(&place, Side::Old, found.site.lo),
            self.site_line(&file, Side::New, item.lo),
        ];
        if cross {
            let export = Edit {
                parts: vec![Part::Export(hole.0, hole.1)],
                ..call.clone()
            };
            let call = Edit { start: whole.1, ..call };
            return Ok((vec![export, call, insert], lines));
        }
        Ok((vec![call, insert], lines))
    }

    /// The CALL text in the place of the run, with the end of its last statement.
    fn call_parts(src: &Source, site: &Site, call: &Block) -> Vec<Part> {
        let call = vec![Part::Text(call.text.clone())];
        let end = Eval::own_end(src, (site.lo, site.hi), &call);
        call.into_iter().chain(end).collect()
    }

    /// The text of the nearest item around a new item of the file place when that item is new
    /// (the old file has no item of its name, or see [`Eval::new_outer`]), and true when a
    /// statement adds it.
    fn new_scope(&self, file: &Place, item: Scope) -> Option<(String, bool)> {
        let new = self.new_src(file)?;
        let outer = Eval::nearest_outer(new, item)?;
        let name = ScopeName::plain(outer.kind, &outer.name);
        let made = self.trees.made_items.contains(&(outer.kind.to_string(), outer.normal()));
        let none_old = Eval::items(self.old_src(file), &Scope::file(self.old_src(file)), &name).is_empty();
        (none_old || self.new_outer(file, item).is_some()).then(|| {
            let shown = match outer.kind {
                "impl" => format!("impl {{ {} }}", outer.name.trim()),
                kind => format!("{kind} {}", outer.name.trim()),
            };
            (shown, made)
        })
    }

    /// The nearest item of a source around an item.
    fn nearest_outer(new: &crate::source::Source, item: Scope) -> Option<crate::scope::ItemScope> {
        crate::scope::ItemScope::all(new)
            .iter()
            .filter(|outer| {
                let (lo, hi) = outer.range(new);
                (lo, hi) != (item.lo, item.hi) && lo <= item.lo && item.hi <= hi
            })
            .min_by_key(|outer| {
                let (lo, hi) = outer.range(new);
                hi - lo
            })
            .cloned()
    }

    /// The token range of the nearest item around a new item when that item is new although the
    /// old file has items of its name: it holds no code but the new item, and the new file has
    /// more items of its name than the old file (a new `impl T` block that holds only the new
    /// function, beside other `impl T` blocks).
    pub(crate) fn new_outer(&self, file: &Place, item: Scope) -> Option<(usize, usize)> {
        let new = self.new_src(file)?;
        let old = self.old_src(file);
        let outer = &Eval::nearest_outer(new, item)?;
        let (lo, hi) = outer.range(new);
        let (open, close) = new.body_braces((lo, hi))?;
        let key = |other: &crate::scope::ItemScope| (other.kind, other.normal());
        let count = |all: &[crate::scope::ItemScope]| all.iter().filter(|other| key(other) == key(outer)).count();
        let alone = open + 1 == item.lo && item.hi == close;
        (alone && count(crate::scope::ItemScope::all(new)) > count(crate::scope::ItemScope::all(old))).then_some((lo, hi))
    }

    /// The edits of an extract into an item whose scope a different statement adds: the run
    /// takes the place of the body of the new item in the text of that statement.
    fn extract_into_new(
        &mut self,
        id: usize,
        (target, place, site): (String, &Place, &Site),
        (file, open, close): (&Place, usize, usize),
        call: &Block,
    ) -> Done {
        let src = self.old_src(place);
        let (whole, hole) = Eval::elem_bytes(src, site, false);
        let hole = hole.unwrap_or(whole);
        self.slots.push(crate::into::Slot {
            stmt: id,
            file: file.new_file.clone(),
            lo: open + 1,
            hi: close,
            target,
            unplaced: None,
        });
        let export = Edit {
            file: place.file.clone(),
            start: whole.0,
            end: whole.1,
            stmt: id,
            parts: vec![Part::Export(hole.0, hole.1)],
            order: None,
            origin: None,
            claim: None,
        };
        let call = Edit {
            start: whole.1,
            parts: Eval::call_parts(self.old_src(place), site, call),
            ..export.clone()
        };
        let lines = vec![self.site_line(place, Side::Old, site.lo), self.site_line(file, Side::New, open)];
        (vec![export, call], lines)
    }

    /// The edits of a wrap: the one site of OLD becomes the NEW text with the old code at its
    /// one `…`. The old code is a hole, so inner statements change it.
    pub(crate) fn wrap(&mut self, id: usize, (old, new, inner): (&Block, &Block, &[Entry]), ctx: &[Place]) -> Result<Done, String> {
        let places = new.text.matches('…').count() + new.text.matches("$..").count();
        let (before, after) = new
            .text
            .split_once('…')
            .or_else(|| new.text.split_once("$.."))
            .filter(|_| places == 1)
            .ok_or_else(|| format!("the NEW of line {} needs one `…` for the place of the old code", new.line))?;
        let (pattern, found) = self.one_first(old, ctx, (Side::Old, Holes::Strict), &[Accept::Elem, Accept::Node])?;
        let place = ctx[found.place].clone();
        self.record_holes(id, &place.file, &found.site);
        if !inner.is_empty() {
            let site_place = self.site_place(&place, &found.site);
            self.entries(inner, &[site_place]);
        }
        let src = self.old_src(&place);
        let (whole, hole) = Eval::elem_bytes(src, &found.site, false);
        // A plain comment above the wrapped node has two places: above the new outer node, or
        // inside it above the wrapped code. It goes inside when the OLD pattern names it or the
        // new tree has a plain comment there; else it stays above the new outer node. The docs
        // and the attributes of the node go with it.
        let texts: Vec<String> = src.tokens.toks[found.site.lo..found.site.hi].iter().map(|tok| tok.text.clone()).collect();
        let inside = self.wrap_node(id, (new, &texts), ctx).unwrap_or(true);
        let src = self.old_src(&place);
        let (lead, end) = hole.unwrap_or(whole);
        // The mark after an old statement goes inside with it, so the new outer one needs its own.
        let whole = src.tokens.text[..end].ends_with(marks::END) || src.ends_with_no_mark(found.site.lo, found.site.hi);
        let needs = whole && !after.trim().is_empty() && marks::is_ended(src.lang, &new.text);
        let after = format!("{}{}", after.trim_end(), if needs { marks::END.to_string() } else { String::new() });
        let first = src.tokens.toks[src.snap_start(found.site.lo, found.site.hi)].start;
        let named = pattern.comments.first().and_then(|wanted| {
            let above = |comment: &&crate::lex::Comment| comment.start >= lead && comment.end <= first && Pattern::normal(&comment.text) == *wanted;
            src.tokens.comments.iter().find(above).map(|comment| comment.start)
        });
        let hole = (if inside { lead } else { named.unwrap_or(first).max(lead) }, end);
        let edit = Edit {
            file: place.file.clone(),
            start: hole.0,
            end: hole.1,
            stmt: id,
            parts: vec![Part::Text(before.to_string()), Part::Old(hole.0, hole.1), Part::Text(after)],
            order: None,
            origin: None,
            claim: None,
        };
        Ok((vec![edit], vec![self.site_line(&place, Side::Old, found.site.lo)]))
    }

    /// Records the one node of the new tree that the NEW of a wrap fits, with the text of
    /// the new tree before its `…`: a move can fill a slot in that text (see `fill_slots`).
    /// The comments above the wrapped code belong to it, so the text ends before them. When the
    /// `…` of NEW holds more than the old code and ends with its tokens `old` (a statement that a
    /// move puts into the new block before it), the wrapped code is that end, and the text
    /// before it is a part of the text before `…`. True when the new tree has a plain comment
    /// above the wrapped code.
    fn wrap_node(&mut self, id: usize, (new, old): (&Block, &[String]), ctx: &[Place]) -> Option<bool> {
        let block = Block {
            conditions: Box::default(),
            text: new.text.replacen(if new.text.contains('…') { "…" } else { "$.." }, "$..wrapped", 1),
            lang: new.lang,
            line: new.line,
        };
        let (_, found) = self.one(&block, ctx, (Side::New, Holes::Strict, Accept::Node)).ok()?;
        let place = &ctx[found.place];
        let src = self.new_src(place)?;
        let bind = found.site.binds.iter().find(|bind| bind.name == "wrapped")?;
        let ends = bind.hi - bind.lo > old.len() && src.tokens.toks[bind.hi - old.len()..bind.hi].iter().map(|tok| &tok.text).eq(old.iter());
        let bind = crate::pattern::Bind {
            lo: if ends { bind.hi - old.len() } else { bind.lo },
            ..bind.clone()
        };
        let before = src.tokens.text.get(src.tokens.toks[found.site.lo].start..src.lead_of(bind.lo, bind.hi))?;
        self.wraps.push(crate::into::WrapNode {
            stmt: id,
            file: place.new_file.clone(),
            lo: found.site.lo,
            hi: found.site.hi,
            before: before.to_string(),
        });
        let (lead, code) = (src.lead_of(bind.lo, bind.hi), src.tokens.toks.get(bind.lo)?.start);
        Some(src.tokens.comments.iter().any(|comment| comment.start >= lead && comment.end <= code))
    }

    /// The edits of an inline: the old item goes away, and the statements of its body take
    /// the place of the one SITE.
    pub(crate) fn inline(&mut self, id: usize, (name, site, inner): (&ScopeName, &Block, &[Entry]), ctx: &[Place]) -> Result<Done, String> {
        let item = self.one_item(name, ctx)?;
        let src = self.old_src(&item);
        let (open, close) = src.body_braces((item.old.lo, item.old.hi)).ok_or("the old item has no body in braces")?;
        let (_, found) = self.one(site, ctx, (Side::Old, Holes::Strict, Accept::Node))?;
        let place = ctx[found.place].clone();
        if place.file != item.file {
            return Err("an inline into a different file is not built".to_string());
        }
        let body = (src.tokens.toks[open].end, src.tokens.toks[close].start);
        if !inner.is_empty() {
            let body_place = Place {
                old: Scope::of_range(src, open + 1, close),
                new: None,
                ..item.clone()
            };
            self.entries(inner, &[body_place]);
        }
        let gone = Edit {
            file: item.file.clone(),
            start: src.lead(item.old.lo),
            end: src.trail(item.old.hi, false),
            stmt: id,
            parts: Vec::new(),
            order: None,
            origin: None,
            claim: None,
        };
        let at = src.tokens.bytes(found.site.lo, found.site.hi);
        let body_edit = Edit {
            file: place.file.clone(),
            start: at.0,
            end: at.1,
            stmt: id,
            parts: vec![Part::Old(body.0, body.1)],
            order: None,
            origin: None,
            claim: None,
        };
        let lines = vec![
            self.site_line(&item, Side::Old, item.old.lo),
            self.site_line(&place, Side::Old, found.site.lo),
        ];
        Ok((vec![gone, body_edit], lines))
    }
}
