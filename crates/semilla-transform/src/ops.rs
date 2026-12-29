//! The edits of each statement.

use semilla_syntax::lang::Layout;

use crate::edits::{Edit, Part};
use crate::eval::{Done, Eval, FileOp};
use crate::intent::{Anchor, Block, Entry, Op, ScopeName, Stmt};
use crate::lex::Class;
use crate::neighbors::{Claim, Want};
use crate::pattern::{Accept, Bind, Holes, Pattern, Site};
use crate::relocate::Move;
use crate::scope::{ItemScope, Place, Scope};
use crate::source::Source;
use crate::trace::SiteHoles;

/// Token ranges of one file.
type TokenRanges = Vec<(usize, usize)>;

/// The token ranges of each hole of a NEW in the new tree, of its runs `…` in their order, and
/// of the site that it fits there; the first byte of its new code (with the docs, the
/// attributes, and the comments above the site).
pub(crate) type NewHoles = (TokenRanges, TokenRanges, (usize, usize), usize);

/// The name of a run that stands for a hole of the old side in a probe of the new tree.
const KEEP: &str = "semilla_keep";

/// A site in the place with this index of the scope.
#[derive(Clone, Debug)]
pub(crate) struct Found {
    pub(crate) place: usize,
    pub(crate) site: Site,
}

/// The tree where a pattern looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Side {
    Old,
    New,
}

impl Eval<'_> {
    pub(crate) fn edits_of(&mut self, stmt: &Stmt, ctx: &[Place]) -> Result<Done, String> {
        let id = stmt.id;
        match &stmt.op {
            Op::Replace { old, new, inner } => self.pair(id, (old, new, inner), (ctx, &[]), true),
            Op::Rewrite { old, new, inner, except } => self.pair(id, (old, new, inner), (ctx, except), false),
            Op::ReplaceItem(name) => self.replace_item(id, name, ctx),
            Op::Remove { old, keep_comment } => self.remove(id, (old, *keep_comment), ctx),
            Op::RemoveItem(name) => self.remove_item(id, name, ctx),
            Op::Add { new, at, inner } => self.add(id, new, (at.as_ref(), inner), ctx),
            Op::AddItem(name, at) => self.add_item(id, (name, at.as_ref()), ctx),
            Op::Move { old, to, file, inner } => {
                let mv = Move {
                    old,
                    to,
                    file: file.as_deref(),
                    inner,
                };
                self.move_edits(id, &mv, ctx)
            }
            Op::MoveInto { old, into, inner } => self.move_into(id, (old, into, inner), ctx),
            Op::Wrap { old, new, inner } => self.wrap(id, (old, new, inner), ctx),
            Op::Extract { old, call, item, at, inner } => {
                let ex = crate::extract::Extract {
                    old,
                    call,
                    item,
                    at: at.as_ref(),
                    inner,
                };
                self.extract(id, &ex, ctx)
            }
            Op::ExtractLet {
                old,
                call,
                name,
                mutable,
                at,
                inner,
            } => {
                let mv = crate::letx::LetMove {
                    old,
                    call,
                    name,
                    mutable: *mutable,
                    at: at.as_ref(),
                    inner,
                };
                self.move_to_let(id, &mv, ctx)
            }
            Op::Inline { item, site, inner } => self.inline(id, (item, site, inner), ctx),
            Op::Doc(name) => self.doc(id, name, ctx),
            Op::InlineLet(name) => self.inline_let(id, name, ctx),
            Op::Copy { from, to, within, inner } => {
                let to = ScopeName {
                    within: within.clone(),
                    ..ScopeName::plain(&from.kind, to)
                };
                self.copy(id, (from, &to, inner), ctx)
            }
            Op::CopyRun { old, at, inner } => self.copy_run(id, (old, at.as_ref(), inner), ctx),
            Op::Text { from, to } => self.text(id, (from, to), ctx),
            Op::FileText { path, edits } => self.file_text(id, path, edits),
            Op::TomlKey { path, key, action } => self.toml_key(id, path, key, *action),
            Op::BulkText { selector, edit } => self.bulk_text(id, selector, edit),
            Op::ChangeFile(path) => self.change_file(path),
            Op::ModeFile(path) => self.mode_file(path),
            Op::MoveFile { from, to, changed, inner } => self.move_file((from, to, *changed), inner),
            Op::MoveFolder { from, .. } => self.move_folder(id, from),
            Op::FileToModule { file, module, inner } => self.file_to_module(id, (file, module), inner),
            Op::ModuleToFile { module, file, inner } => self.module_to_file(id, (module, file), inner),
            Op::Rename { kind, from, to } => self.rename(id, (kind.as_deref(), from, to), ctx),
            Op::Comment { from, to } => self.comment(id, (from, to), ctx),
            Op::MoveComment { from, at, line, inner } => self.move_comment(id, (from, at, *line), inner, ctx),
            Op::AddFile { path, body } => self.add_file(id, path, body.as_deref()),
            Op::RemoveFile(path) => self.remove_file(path),
        }
    }

    pub(crate) fn src(&self, place: &Place, side: Side) -> Option<(&Source, Scope)> {
        match side {
            Side::Old => Some((self.old_src(place), place.old)),
            Side::New => self.new_src(place).zip(place.new),
        }
    }

    /// The new source and the new node of a place. A place with no new node is an old node
    /// that the new tree does not have at its place: the message says so, and names the file.
    pub(crate) fn new_side(&self, place: &Place) -> Result<(&Source, Scope), String> {
        let src = self
            .new_src(place)
            .ok_or_else(|| format!("the new tree has no file \"{}\"", place.new_file))?;
        let scope = place.new.ok_or_else(|| {
            let line = self.site_line(place, Side::Old, place.old.lo).1;
            format!(
                "the old node of the scope at \"{}\" line {line} has no new node: no new node of its kind and name, and no one node of its kind at its index",
                place.file
            )
        })?;
        Ok((src, scope))
    }

    pub(crate) fn site_line(&self, place: &Place, side: Side, tok: usize) -> (String, usize) {
        let file = if side == Side::Old { &place.file } else { &place.new_file };
        let line = self.src(place, side).map_or(0, |(src, _)| src.tokens.line(src.tokens.bytes(tok, tok).0));
        (file.clone(), line)
    }

    pub(crate) fn show_lines(&self, ctx: &[Place], found: &[Found], side: Side) -> String {
        let lines: Vec<String> = found
            .iter()
            .map(|f| {
                let (file, line) = self.site_line(&ctx[f.place], side, f.site.lo);
                format!("\"{file}\" line {line}")
            })
            .collect();
        lines.join(", ")
    }

    /// The sites of a pattern in each place of a scope. With `Accept::Elem`, a pattern with no
    /// run of whole elements may fit as a node (`fallback`).
    pub(crate) fn search(&self, block: &Block, ctx: &[Place], (side, holes, accept): (Side, Holes, Accept)) -> Result<(Pattern, Vec<Found>), String> {
        let pattern = self.conditioned(block, holes)?;
        if pattern.elems.is_empty() {
            return Err(format!("the pattern of line {} has no token", block.line));
        }
        let (found, near) = self.sites_in(&pattern, ctx, (side, accept));
        if found.is_empty() {
            let error = near.unwrap_or_else(|| format!("the pattern of line {}: the {side:?} tree has no place for it", block.line));
            let condition = if pattern.conditions.is_empty() {
                ""
            } else {
                "no site satisfies the hole conditions; "
            };
            return Err(format!("{condition}{error}{}", self.longer_paths(&pattern, block, ctx, (side, accept))));
        }
        Ok((pattern, found))
    }

    /// The sites where a pattern that starts with a path fits at the end of a longer path
    /// (`Followers::split(b)` in `followers::Followers::split(b)`), with their full paths, as
    /// the end of a message. A path of a pattern fits only a whole path of the code, so these
    /// are no sites; the message names them.
    fn longer_paths(&self, pattern: &Pattern, block: &Block, ctx: &[Place], (side, accept): (Side, Accept)) -> String {
        let path =
            matches!(pattern.elems.first(), Some(crate::pattern::Elem::Tok(word)) if word.starts_with(|c: char| c.is_alphabetic() || c == '_'));
        let Some(mut longer) = path
            .then(|| {
                Pattern::parse(
                    &format!("$..{} :: {}", crate::pattern::LONGER_PATH, block.text),
                    block.lang,
                    Holes::Strict,
                )
                .ok()
            })
            .flatten()
        else {
            return String::new();
        };
        longer.conditions.clone_from(&pattern.conditions);
        let (found, _) = self.sites_in(&longer, ctx, (side, accept));
        let shown: Vec<String> = found
            .iter()
            .filter_map(|f| {
                let (src, _) = self.src(&ctx[f.place], side)?;
                let (file, line) = self.site_line(&ctx[f.place], side, f.site.lo);
                Some(format!("`{}` (\"{file}\" line {line})", src.tokens.short(f.site.lo, f.site.hi, 12)))
            })
            .collect();
        if shown.is_empty() {
            return String::new();
        }
        format!(
            "; the pattern fits the end of a longer path at {}: a path of a pattern fits only a whole path, so write the full path or a hole (`$p::…`)",
            shown.join(", ")
        )
    }

    fn sites_in(&self, pattern: &Pattern, ctx: &[Place], (side, accept): (Side, Accept)) -> (Vec<Found>, Option<String>) {
        let mut best: Option<(usize, String)> = None;
        let mut found = Vec::new();
        ctx.iter().enumerate().for_each(|(k, place)| {
            let Some((src, scope)) = self.src(place, side) else { return };
            let mut matcher = crate::pattern::Matcher::new(src, pattern, (scope.hi, accept));
            // A site of the new tree counts once: two places can hold one new range (a moved
            // node and its new file), and the first place wins.
            let seen = |site: &crate::pattern::Site, found: &[Found]| {
                side == Side::New
                    && found
                        .iter()
                        .any(|f| ctx[f.place].new_file == place.new_file && (f.site.lo, f.site.hi) == (site.lo, site.hi))
            };
            let sites: Vec<crate::pattern::Site> = matcher.sites(scope.lo).into_iter().filter(|site| !seen(site, &found)).collect();
            found.extend(sites.into_iter().map(|site| Found { place: k, site }));
            let near = matcher.near;
            if best.as_ref().is_none_or(|(fit, _)| near.fit > *fit) {
                best = Some((near.fit, Eval::no_site(src, pattern, (scope, near))));
            }
        });
        (found, best.map(|(_, text)| text))
    }

    fn no_site(src: &Source, pattern: &Pattern, (scope, near): (Scope, crate::pattern::Near)) -> String {
        let tokens = &src.tokens;
        let span = |lo: usize, hi: usize| format!("{}-{}", tokens.line(tokens.bytes(lo, lo).0), tokens.line(tokens.bytes(hi, hi).0));
        let head = format!("the pattern fits no site in lines {}", span(scope.lo, scope.hi.saturating_sub(1)));
        let want = pattern
            .elems
            .get(near.fit)
            .map_or_else(|| "the end".to_string(), crate::pattern::Elem::show);
        match near.fit {
            0 => format!("{head}: no token fits its first element {want}"),
            fit if fit == pattern.elems.len() => format!(
                "{head}: all {fit} elements fit at line {} (`{}`), but the site is not a whole node of the kind of the pattern{}",
                tokens.line(tokens.bytes(near.start, near.start).0),
                tokens.short(near.start, near.at.min(tokens.toks.len()), 8),
                // A parsed macro element has no node in the tree of the file, so no head to name.
                (src.macro_node(near.start, near.at.min(tokens.toks.len())).is_none())
                    .then(|| src.left_out(near.start, near.at.min(tokens.toks.len())))
                    .flatten()
                    .map_or_else(String::new, |head| format!(
                        "; the node starts with `{head}`, which the pattern leaves out: a pattern starts at the first token of a node after its attributes and docs, so write `{head}` in it"
                    )),
            ),
            fit => format!(
                "{head}: the nearest fit starts at line {} (`{}`); {fit} of {} elements fit; the pattern has {want}, the tree has {}",
                tokens.line(tokens.bytes(near.start, near.start).0),
                tokens.short(near.start, near.at.min(tokens.toks.len()), 8),
                pattern.elems.len(),
                tokens.tok_or_end(near.at)
            ),
        }
    }

    /// The old sites of a statement for one site that lie outside the code that a different
    /// statement removes (see `eval::Gone`), when there is such a site; else each site.
    fn live(&self, found: Vec<Found>, ctx: &[Place], side: Side) -> Vec<Found> {
        let gone = |f: &Found| {
            let src = self.old_src(&ctx[f.place]);
            self.in_gone(&ctx[f.place].file, src.tokens.bytes(f.site.lo, f.site.hi))
        };
        if side != Side::Old || found.iter().all(gone) {
            return found;
        }
        found.into_iter().filter(|f| !gone(f)).collect()
    }

    /// Exactly one site.
    pub(crate) fn one(&self, block: &Block, ctx: &[Place], how: (Side, Holes, Accept)) -> Result<(Pattern, Found), String> {
        let (pattern, found) = self.search(block, ctx, how)?;
        let mut found = self.live(self.changed_visibilities(found, ctx, how.0), ctx, how.0);
        if found.len() == 1 {
            return Ok((pattern, found.remove(0)));
        }
        Err(format!(
            "the pattern of line {} fits {} sites, at {}; add tokens to it, or use `rewrite` for each site",
            block.line,
            found.len(),
            self.show_lines(ctx, &found, how.0)
        ))
    }

    /// One site of a whole list element, or else of a node, or else of a run of whole list
    /// elements whose last one the pattern names by its first tokens (`fn a … fn b`).
    pub(crate) fn one_elem(&self, block: &Block, ctx: &[Place], (side, holes): (Side, Holes)) -> Result<(Pattern, Found), String> {
        self.one_first(block, ctx, (side, holes), &[Accept::Elem, Accept::Node, Accept::Head])
    }

    /// Exactly one site: the first kind of `accepts` that fits gives the form of the site.
    /// The syntax kind of a fit is the kind of the outermost node with its tokens (see
    /// `outer_kind`). Two fits on nodes of one syntax kind are two sites, whatever list holds them: a fit of
    /// a later kind that does not overlap a fit of the first kind and has the syntax kind of
    /// such a fit is one more site. So an expression that is the tail of one block and the
    /// value of a `let` in an other block fits two sites; a use-list element `A` and a path
    /// `A` in a type are different kinds of node.
    pub(crate) fn one_first(
        &self,
        block: &Block,
        ctx: &[Place],
        (side, holes): (Side, Holes),
        accepts: &[Accept],
    ) -> Result<(Pattern, Found), String> {
        let mut error = None;
        let hit = accepts.iter().find_map(|accept| {
            self.search(block, ctx, (side, holes, *accept))
                .map_err(|text| error.get_or_insert(text).clone())
                .ok()
                .map(|hit| (*accept, hit))
        });
        let Some((first, (pattern, found))) = hit else {
            return Err(error.unwrap_or_default());
        };
        let mut found = self.live(self.changed_visibilities(found, ctx, side), ctx, side);
        let file = |f: &Found| (&ctx[f.place].file, &ctx[f.place].new_file);
        let same = |a: &Found, b: &Found| file(a) == file(b) && a.site.lo < b.site.hi && b.site.lo < a.site.hi;
        let later = accepts.iter().skip_while(|accept| **accept != first).skip(1);
        let kind = |f: &Found| self.src(&ctx[f.place], side).map(|(src, _)| src.outer_kind(f.site.lo, f.site.hi));
        let kinds: Vec<_> = found.iter().map(kind).collect();
        let more: Vec<Found> = later
            .filter_map(|accept| self.search(block, ctx, (side, holes, *accept)).ok())
            .flat_map(|(_, sites)| sites)
            .filter(|site| kinds.contains(&kind(site)))
            .collect();
        let all = more.into_iter().fold(found.clone(), |mut all, site| {
            if !all.iter().any(|seen| same(seen, &site)) {
                all.push(site);
            }
            all
        });
        let all = self.live(self.changed_visibilities(all, ctx, side), ctx, side);
        if all.len() == 1 {
            return Ok((pattern, found.remove(0)));
        }
        Err(format!(
            "the pattern of line {} fits {} sites, at {}; add tokens to it, or use `rewrite` for each site",
            block.line,
            all.len(),
            self.show_lines(ctx, &all, side)
        ))
    }

    fn pair(
        &mut self,
        id: usize,
        (old, new, inner): (&Block, &Block, &[Entry]),
        (ctx, except): (&[Place], &[ScopeName]),
        one: bool,
    ) -> Result<Done, String> {
        let (pattern, found) = if one {
            self.one(old, ctx, (Side::Old, Holes::Strict, Accept::Node))
                .map(|(pattern, found)| (pattern, vec![found]))?
        } else {
            let (pattern, found) = self.search(old, ctx, (Side::Old, Holes::Strict, Accept::Node))?;
            (pattern, self.except(found, ctx, except)?)
        };
        if let Some(first) = found.first() {
            let src = self.old_src(&ctx[first.place]);
            let shown = first.site.binds.iter().filter(|bind| !bind.name.starts_with("..") && !bind.again);
            let texts = shown
                .map(|bind| format!("${} = `{}`", bind.name, src.tokens.short(bind.lo, bind.hi, 12)))
                .collect();
            self.binds.insert(id, texts);
        }
        self.note_macro_sites(id, ctx, &found);
        let imports = crate::pairimports::PairImports::from_inner(inner)?;
        if !imports.is_empty() {
            let [from] = found.as_slice() else {
                return Err("a replacement that receives moved code needs exactly one old site".into());
            };
            let place = &ctx[from.place];
            let imported = imports.bind(self, place, &from.site, new)?;
            let outer = std::mem::replace(&mut self.add_holes, imported.destinations);
            self.entries(inner, &[self.site_place(place, &from.site)]);
            self.add_holes = outer;
            // Each import is already one part of the replacement, at its named hole.
            self.slots.retain(|slot| !imports.contains(slot.stmt));
            let (edit, mut holes) = self.pair_edit(id, place, (&from.site, &pattern), (imported.parts, None));
            let (ranges, runs, site, start) = imported.holes;
            holes.new = Some((place.new_file.clone(), ranges));
            holes.new_runs = runs;
            holes.lead_new = Some((start, site));
            self.holes.push(holes);
            return Ok((vec![edit], vec![self.site_line(place, Side::Old, from.site.lo)]));
        }
        let (edits, holes): (Vec<Edit>, Vec<SiteHoles>) = found
            .iter()
            .map(|f| {
                let place = &ctx[f.place];
                Ok(self.pair_edit(id, place, (&f.site, &pattern), self.new_parts(place, &f.site, new)?))
            })
            .collect::<Result<Vec<(Edit, SiteHoles)>, String>>()?
            .into_iter()
            .unzip();
        self.holes.extend(holes);
        if !inner.is_empty() {
            let places: Vec<Place> = found.iter().map(|f| self.site_place(&ctx[f.place], &f.site)).collect();
            self.entries(inner, &places);
        }
        let sites = found.iter().map(|f| self.site_line(&ctx[f.place], Side::Old, f.site.lo)).collect();
        Ok((edits, sites))
    }

    /// Records the holes of one old site of a statement whose NEW the statement writes in full
    /// (a `wrap`, an extract, `move { … } => { … } to let`): the token ranges that the holes of
    /// OLD bind. A new token of the statement is under no hole.
    pub(crate) fn record_holes(&mut self, id: usize, file: &str, site: &Site) {
        self.holes.push(SiteHoles::of(id, file, site, None));
    }

    /// The place of one site of the old tree, for inner statements.
    pub(crate) fn site_place(&self, place: &Place, site: &Site) -> Place {
        // A site that starts after the docs and the attributes of its item holds them: an inner
        // `doc` or `text` finds them. The plain comments directly above the site belong to its
        // node, so an inner `comment` finds them too.
        let src = self.old_src(place);
        let lo = src.snap_start(site.lo, site.hi);
        let scope = Scope::of_range(src, src.docs_above(lo), site.hi);
        Place {
            old: Scope {
                outer: (src.lead(lo).min(scope.outer.0), scope.outer.1),
                ..scope
            },
            new: None,
            ..place.clone()
        }
    }

    /// The edit of a `replace` or a `rewrite` site, and the holes of the site. The comments, the
    /// attributes, and the doc comments above the site belong to its node; they stay, up to the
    /// first comment of the pattern when that comment is above the site.
    fn pair_edit(
        &self,
        id: usize,
        place: &Place,
        (site, pattern): (&Site, &Pattern),
        (mut new_parts, new_holes): (Vec<Part>, Option<NewHoles>),
    ) -> (Edit, SiteHoles) {
        let src = self.old_src(place);
        if src.lang.is_lowered() && src.lang.layout() != Layout::Blocks {
            Eval::trim_ends(&mut new_parts);
        }
        let lo = src.snap_start(site.lo, site.hi);
        let elem = src.list_of(lo, src.snap_end(lo, site.hi)).is_some();
        let start = if elem { src.lead_of(lo, site.hi) } else { src.tokens.toks[lo].start };
        let first = src.tokens.toks[site.lo].start;
        let from_new = new_holes.is_some();
        let cut = pattern.comments.first().map_or(first, |wanted| {
            let above = |comment: &&crate::lex::Comment| comment.start >= start && comment.end <= first && Pattern::normal(&comment.text) == *wanted;
            src.tokens.comments.iter().find(above).map_or(first, |comment| comment.start)
        });
        let keep = (!from_new && start < cut).then_some(Part::Old(start, cut));
        let comma = Eval::arm_comma(src, site.hi, &new_parts).then(|| Part::Text(",".to_string()));
        // An empty NEW takes a whole list element away with one separator, as `remove` does: the
        // `,` after it, or the `,` before the last element of a token tree.
        let gone = elem && new_parts.iter().all(|part| matches!(part, Part::Text(text) if text.trim().is_empty()));
        let ((start, end), _) = if gone {
            Eval::elem_bytes(src, site, true)
        } else if Eval::rest_of_record(src, (lo, site.hi), &new_parts) {
            ((start, src.tokens.toks[site.hi].end), None)
        } else {
            ((start, src.tokens.toks[site.hi - 1].end), None)
        };
        // A statement of NEW in the place of a statement with no mark at its end needs its own.
        let ended = Eval::own_end(src, (lo, site.hi), &new_parts).filter(|_| !gone);
        let parts = keep.into_iter().chain(new_parts).chain(comma).chain(ended).collect();
        let new_side = new_holes.map(|(ranges, runs, site, start)| crate::stmttokens::NewSide {
            file: place.new_file.clone(),
            ranges,
            runs,
            site,
            start,
        });
        let mut holes = SiteHoles::of(id, &place.file, site, new_side);
        // A NEW from the new tree takes the code above the new site in place of the code above
        // the old site: that code is under a hole.
        holes.lead = from_new.then_some((start, cut));
        let edit = Edit {
            file: place.file.clone(),
            start,
            end,
            stmt: id,
            parts,
            order: None,
            origin: None,
            claim: None,
        };
        (edit, holes)
    }

    /// True if the site `lo..hi` is a field of a struct expression or of a struct pattern with
    /// a `,` after it, and its NEW text `parts` is the base of the struct (`..T::default()`) or
    /// the rest of the pattern (`..`). The base and the rest are the last element of the list,
    /// and the grammar takes no `,` after them, so the `,` goes with the old field.
    fn rest_of_record(src: &Source, (lo, hi): (usize, usize), parts: &[Part]) -> bool {
        let comma = src.tokens.toks.get(hi).is_some_and(|tok| tok.text == ",");
        let rest = parts
            .iter()
            .find(|part| !matches!(part, Part::Text(text) if text.trim().is_empty()))
            .is_some_and(|part| matches!(part, Part::Text(text) if text.trim_start().starts_with("..")));
        let list = src.list_of(lo, hi).is_some_and(|list| {
            matches!(
                list.kind(),
                semilla_syntax::rs::SyntaxKind::RECORD_EXPR_FIELD_LIST | semilla_syntax::rs::SyntaxKind::RECORD_PAT_FIELD_LIST
            )
        });
        comma && rest && list
    }

    /// True if a site that ends at token `hi` ends a match arm whose body is a block, with no
    /// `,` after it and a next arm, and its NEW text `parts` does not end with a `,`. A match
    /// arm of Rust whose body is no block needs its `,`, and a `,` after a block body does not
    /// count, so the edit writes one.
    fn arm_comma(src: &crate::source::Source, hi: usize, parts: &[Part]) -> bool {
        let next = src.tokens.toks.get(hi).map(|tok| tok.text.as_str());
        let ends = parts
            .last()
            .is_some_and(|part| matches!(part, Part::Text(text) if text.trim_end().ends_with(',')));
        !src.lang.is_lowered() && src.ends_block_arm(hi - 1) && !matches!(next, None | Some("," | "}")) && !ends
    }

    /// The part of a NEW text after the part `hole`. A run of statements holds the `;` of its last
    /// one, so a `;` that NEW writes after it (`{ $..b; f(); }`) is that same `;`.
    fn text_after(src: &crate::source::Source, hole: Option<&Part>, text: &str) -> Part {
        let ended = src.lang.is_lowered() && matches!(hole, Some(Part::Old(lo, hi)) if src.tokens.text[*lo..*hi].ends_with(';'));
        let rest = text.trim_start().strip_prefix(';').filter(|_| ended);
        Part::Text(rest.unwrap_or(text).to_string())
    }

    /// The parts of a NEW text: its holes are the old text of their binding. A NEW text with a
    /// run `…` is read from the new tree, with the comments above it (then the token ranges of
    /// its holes in the new tree).
    /// With a run `…` in NEW, the token ranges of each hole of NEW in the new tree and of its
    /// runs `…` in their order.
    fn new_parts(&self, place: &Place, site: &Site, new: &Block) -> Result<(Vec<Part>, Option<NewHoles>), String> {
        let spans = Pattern::spans(&new.text, new.lang).map_err(|error| format!("the new text of line {}: {error}", new.line))?;
        let src = self.old_src(place);
        let bound = |name: &str| site.binds.iter().find(|bind| bind.name == name && !name.starts_with(".."));
        let (mut parts, at) = spans.iter().fold((Vec::new(), 0), |(mut parts, at), (start, end, name)| {
            parts.push(Eval::text_after(src, parts.last(), &new.text[at..*start]));
            parts.push(match bound(name) {
                Some(bind) => {
                    let (lo, hi) = Eval::hole_bytes(src, site, bind);
                    Part::Old(lo, hi)
                }
                None if name == "$" => Part::Text("$".to_string()),
                None => Part::Text(new.text[*start..*end].to_string()),
            });
            (parts, *end)
        });
        parts.push(Eval::text_after(src, parts.last(), &new.text[at..]));
        if !spans.iter().any(|(_, _, name)| name.starts_with("..") && bound(name).is_none()) {
            return Ok((parts, None));
        }
        // A hole is a run `$..KEEPk` in the probe (`Some(false)`), its old text between two marks
        // (`Some(true)`), or its old text (`None`).
        let text = |hole: Option<bool>| -> String {
            parts
                .iter()
                .scan(0, |k, part| {
                    Some(match (part, hole) {
                        (Part::Text(text), _) => text.clone(),
                        (Part::Old(..), Some(false)) => {
                            *k += 1;
                            format!(" $..{KEEP}{} ", *k - 1)
                        }
                        (Part::Old(start, end), Some(true)) => {
                            *k += 1;
                            let mark = crate::pattern::MARK;
                            format!(" $..{mark}{0}a {1} $..{mark}{0}b ", *k - 1, &src.tokens.text[*start..*end])
                        }
                        (Part::Old(start, end) | Part::Copy(start, end) | Part::Export(start, end), _) => src.tokens.text[*start..*end].to_string(),
                        (Part::Import(_) | Part::CopyOut, _) => String::new(),
                    })
                })
                .collect()
        };
        let olds: Vec<&Part> = parts.iter().filter(|part| matches!(part, Part::Old(..))).collect();
        let block = |hole: Option<bool>| Block {
            conditions: Box::default(),
            text: text(hole),
            lang: new.lang,
            line: new.line,
        };
        // The new code of a run `…` next to a hole ends at the image of the hole: where the text
        // with the old code of each hole fits, the marks around that code give the new range of
        // each hole. The text of a hole can change by an inner statement: when the text with the
        // old code of each hole fits no site, the site is the one where the probe with a run for
        // each hole fits.
        let plain = self.read_new(place, &block(None));
        let (marked, (nsrc, found)) = match plain {
            Ok(found) => (true, found),
            Err(error) if olds.is_empty() => return Err(error),
            Err(error) => (false, self.read_new(place, &block(Some(false))).map_err(|_| error)?),
        };
        let ((start, _), _) = Eval::elem_bytes(nsrc, &found, false);
        let end = nsrc.tokens.bytes(found.lo, found.hi).1;
        let kept = self.kept_holes(place, &block(Some(marked)), (&found, olds.len())).unwrap_or_default();
        let runs = found.binds.iter().map(|bind| (bind.lo, bind.hi));
        let holes = runs.chain(kept.iter().map(|(lo, hi)| nsrc.tokens.range_of(*lo, *hi))).collect();
        let site = (found.lo, found.hi);
        Ok((
            Eval::with_holes((nsrc, start, end), &olds, &kept),
            Some((holes, SiteHoles::runs(&found), site, start)),
        ))
    }

    /// The text of a NEW text with a run `…`, from the new tree, as parts: the text of each hole
    /// `$x` of the old side stays the old text of its binding (the hole states kept code), and
    /// the rest is new text. `kept` holds the new byte range of each hole in the order of `olds`.
    fn with_holes((nsrc, start, end): (&Source, usize, usize), olds: &[&Part], kept: &[(usize, usize)]) -> Vec<Part> {
        // The kept ranges give the parts only when they follow each other inside the new range.
        let in_order = kept
            .iter()
            .try_fold(start, |at, (lo, hi)| (at <= *lo && lo <= hi && *hi <= end).then_some(*hi))
            .is_some();
        if kept.len() != olds.len() || kept.is_empty() || !in_order {
            return vec![Part::Text(nsrc.tokens.text[start..end].to_string())];
        }
        let (mut out, at) = kept.iter().zip(olds).fold((Vec::new(), start), |(mut out, at), ((lo, hi), part)| {
            out.push(Part::Text(nsrc.tokens.text[at..*lo].to_string()));
            out.push((*part).clone());
            (out, *hi)
        });
        out.push(Part::Text(nsrc.tokens.text[at..end].to_string()));
        out
    }

    /// The new byte ranges of the holes of a NEW text with a run `…`: the pattern `block` has a
    /// run `$..KEEPk` for hole `k`, or the old code of hole `k` between the marks `MARKka` and
    /// `MARKkb`, and it must fit at the site `found`. `None` when it does not fit there.
    fn kept_holes(&self, place: &Place, block: &Block, (found, count): (&Site, usize)) -> Option<Vec<(usize, usize)>> {
        let (nsrc, again) = self.read_new(place, block).ok()?;
        let bind = |name: String| again.binds.iter().find(|bind| bind.name == name);
        let mark = crate::pattern::MARK;
        let runs: Vec<Bind> = (0..count)
            .map(
                |k| match (bind(format!("{KEEP}{k}")), bind(format!("{mark}{k}a")), bind(format!("{mark}{k}b"))) {
                    (Some(run), _, _) => Some(run.clone()),
                    (None, Some(a), Some(b)) => Some(Bind {
                        name: a.name.clone(),
                        lo: a.lo,
                        hi: b.lo,
                        again: false,
                    }),
                    _ => None,
                },
            )
            .collect::<Option<_>>()?;
        (again.lo == found.lo && again.hi == found.hi).then(|| runs.iter().map(|bind| Eval::hole_bytes(nsrc, &again, bind)).collect())
    }

    /// The one site of the new tree where a pattern fits, with the source of the new file.
    fn read_new(&self, place: &Place, block: &Block) -> Result<(&Source, Site), String> {
        let probe = Place {
            new: place.new.or_else(|| self.file_place(&place.file).and_then(|file| file.new)),
            ..place.clone()
        };
        let (_, found) = self.one(block, std::slice::from_ref(&probe), (Side::New, Holes::RunsOnly, Accept::Node))?;
        let src = self.new_src(&probe).ok_or("the new tree has no such file")?;
        Ok((src, found.site))
    }

    /// The bytes of a hole: its tokens, and the comments in the gap before it and after it
    /// inside the site.
    pub(crate) fn hole_bytes(src: &Source, site: &Site, bind: &Bind) -> (usize, usize) {
        let toks = &src.tokens.toks;
        let gap = |i: usize| {
            let (from, to) = (toks[i - 1].end, toks[i].start);
            let inside: Vec<_> = src.tokens.comments.iter().filter(|c| c.start >= from && c.end <= to).collect();
            inside.first().map(|first| (first.start, inside[inside.len() - 1].end))
        };
        let before = (bind.lo > site.lo).then(|| gap(bind.lo)).flatten();
        let after = (bind.hi < site.hi && bind.hi > bind.lo).then(|| gap(bind.hi)).flatten();
        if bind.lo == bind.hi {
            let point = toks.get(bind.lo).map_or(src.tokens.text.len(), |tok| tok.start);
            return before.unwrap_or((point, point));
        }
        let start = before.map_or(toks[bind.lo].start, |(start, _)| start);
        let end = after.map_or(toks[bind.hi - 1].end, |(_, end)| end);
        (start, end)
    }

    /// The byte range of a whole list element with its comments and its `,`, or of a node.
    pub(crate) fn elem_bytes(src: &Source, site: &Site, comma: bool) -> ((usize, usize), Option<(usize, usize)>) {
        let lo = src.snap_start(site.lo, site.hi);
        let hi = src.snap_end(lo, site.hi);
        if comma && src.alternative(lo, hi) {
            return (src.alternative_bytes(lo, hi), Some(src.tokens.bytes(lo, hi)));
        }
        if src.list_of(lo, hi).is_none() {
            return (src.tokens.bytes(site.lo, site.hi), None);
        }
        let start = src.lead_of(lo, hi);
        ((start, src.trail(hi, comma)), Some((start, src.trail(hi, false))))
    }

    fn replace_item(&mut self, id: usize, name: &ScopeName, ctx: &[Place]) -> Result<Done, String> {
        let item = self.one_item(name, ctx)?;
        let new = item.new.ok_or_else(|| {
            format!(
                "the new tree has no {} `{}` in that place; write `remove` and `add`",
                name.kind,
                name.name.trim()
            )
        })?;
        let (old_src, new_src) = (self.old_src(&item), self.new_src(&item).ok_or("the new tree has no such file")?);
        let text = new_src.tokens.text[new_src.lead(new.lo)..new_src.trail(new.hi, false)].to_string();
        let edit = Edit {
            file: item.file.clone(),
            start: old_src.lead(item.old.lo),
            end: old_src.trail(item.old.hi, false),
            stmt: id,
            parts: vec![Part::Text(text)],
            order: None,
            origin: None,
            claim: None,
        };
        Ok((vec![edit], vec![self.site_line(&item, Side::Old, item.old.lo)]))
    }

    /// True when a statement moves an item of this kind and name: the name is free again at
    /// the old place of that item.
    pub(crate) fn moved(&self, name: &ScopeName) -> bool {
        self.trees.moved_items.contains(&(name.kind.clone(), name.normal()))
    }

    /// The one item of a kind and a name in the old side of a scope.
    /// True if a scope is itself the item of a name: the node of a move or a copy, for an inner
    /// statement. The item has the name on the old side, or on the new side (a copy or a move
    /// with a new name).
    pub(crate) fn is_scope_item(&self, place: &Place, name: &ScopeName) -> bool {
        let wide = |scope: &Scope| Scope { owned: false, ..*scope };
        let is = |src: &crate::source::Source, scope: &Scope, names: &ScopeName| {
            Eval::items(src, &wide(scope), names)
                .iter()
                .any(|item| (item.lo, item.hi) == (scope.lo, scope.hi))
        };
        let new = match (self.new_src(place), &place.new) {
            (Some(src), Some(scope)) => is(src, scope, name),
            _ => false,
        };
        name.within.is_empty() && (is(self.old_src(place), &place.old, name) || new)
    }

    pub(crate) fn one_item(&self, name: &ScopeName, ctx: &[Place]) -> Result<Place, String> {
        let ctx = &self.narrow(&name.within, ctx)?;
        let top = name.within.last().is_some_and(|scope| scope.kind == "file");
        let mut found: Vec<Place> = ctx.iter().flat_map(|place| self.items_of(place, name)).collect();
        if found.is_empty() {
            found = ctx.iter().filter(|place| self.is_scope_item(place, name)).cloned().collect();
        }
        if top && found.len() > 1 {
            found.retain(|place| Eval::top_level(self.old_src(place), &place.old));
        }
        let mut found = ItemScope::only_defined(found, |place| Some((self.old_src(place), place.old)));
        match found.len() {
            1 => Ok(found.remove(0)),
            0 => Err(format!(
                "the old tree has no {} `{}` in the scope{}",
                name.kind,
                name.name.trim(),
                self.new_name_hint(name)
            )),
            n => {
                let lines: Vec<String> = found
                    .iter()
                    .map(|place| format!("{:?}", self.site_line(place, Side::Old, place.old.lo)))
                    .collect();
                Err(format!(
                    "{n} items `{} {}` in the scope, at {}; put the statement in an `in` that holds one, or name the scope after the name: `{} {} in impl {{ … }}`, or `in file \"P\"` for the item at the top level of the file",
                    name.kind,
                    name.name.trim(),
                    lines.join(", "),
                    name.kind,
                    name.name.trim()
                ))
            }
        }
    }

    /// `remove { OLD }`. With `keep comment`, the plain comments above the node are no part of
    /// it: they stay, above the node that follows.
    fn remove(&mut self, id: usize, (old, keep_comment): (&Block, bool), ctx: &[Place]) -> Result<Done, String> {
        let (_, found) = self.one_elem(old, ctx, (Side::Old, Holes::Strict))?;
        let place = &ctx[found.place];
        let src = self.old_src(place);
        let ((cut, end), _) = Eval::elem_bytes(src, &found.site, true);
        let first = src.tokens.toks[src.snap_start(found.site.lo, found.site.hi)].start;
        let start = if keep_comment {
            let has_comment = src.tokens.comment_units().iter().any(|(lo, hi)| cut <= *lo && *hi <= first);
            if !has_comment {
                return Err("`keep comment`: no plain comment lies directly above the node".to_string());
            }
            first
        } else {
            cut
        };
        if let Some(open) = src.group_of_leaf(found.site.lo, found.site.hi) {
            self.use_leaves.push(crate::usegroup::UseLeaf {
                place: place.clone(),
                open,
                stmt: id,
                removed: Some((start, end)),
                sep: src.sep_before_leaf(found.site.lo, found.site.hi),
            });
        }
        Ok((
            vec![Eval::cut(place, (start, end), id)],
            vec![self.site_line(place, Side::Old, found.site.lo)],
        ))
    }

    pub(crate) fn cut(place: &Place, (start, end): (usize, usize), stmt: usize) -> Edit {
        Edit {
            file: place.file.clone(),
            start,
            end,
            stmt,
            parts: Vec::new(),
            order: None,
            origin: None,
            claim: None,
        }
    }

    fn remove_item(&mut self, id: usize, name: &ScopeName, ctx: &[Place]) -> Result<Done, String> {
        if crate::intent::MEMBER_KINDS.contains(&name.kind.as_str()) {
            return self.remove_member(id, name, ctx);
        }
        let item = self.one_item(name, ctx)?;
        if let Some(new) = item.new.filter(|_| !self.moved(name)) {
            let line = self.site_line(&item, Side::New, new.lo).1;
            return Err(format!(
                "the new tree still has {} `{}` at new line {line}; write `replace {} …` for a changed item",
                name.kind,
                name.name.trim(),
                name.kind
            ));
        }
        let src = self.old_src(&item);
        let range = (src.lead(item.old.lo), src.trail(item.old.hi, true));
        Ok((vec![Eval::cut(&item, range, id)], vec![self.site_line(&item, Side::Old, item.old.lo)]))
    }

    /// The edit of `remove variant X` or `remove field f`: the one old member of the name goes,
    /// with its docs, its attributes, and its `,`; the new scope must not have it.
    fn remove_member(&mut self, id: usize, name: &ScopeName, ctx: &[Place]) -> Result<Done, String> {
        let (place, (lo, hi)) = self.one_member(name, ctx)?;
        let (new, scope) = self.new_side(&place)?;
        let wanted = self.renamed(name).map_or_else(|| name.name.trim().to_string(), |to| to.name);
        if let Some((a, _)) = Eval::members(new, &Scope { owned: false, ..scope }, (&name.kind, &wanted)).first() {
            let line = new.tokens.line(new.tokens.bytes(*a, *a).0);
            return Err(format!(
                "the new tree still has {} `{wanted}` at new line {line}; write `replace {{ … }}` for a changed {}",
                name.kind, name.kind
            ));
        }
        let src = self.old_src(&place);
        let range = (src.lead(lo), src.trail(hi, true));
        Ok((vec![Eval::cut(&place, range, id)], vec![self.site_line(&place, Side::Old, lo)]))
    }

    fn rename(&mut self, id: usize, (kind, from, to): (Option<&str>, &String, &String), ctx: &[Place]) -> Result<Done, String> {
        let named: Vec<(usize, usize)> = ctx
            .iter()
            .enumerate()
            .flat_map(|(k, place)| {
                let src = self.old_src(place);
                (place.old.lo..place.old.hi)
                    .filter(move |i| {
                        let tok = &src.tokens.toks[*i];
                        (tok.class == Class::Ident || tok.text.starts_with('\'')) && tok.text == *from
                    })
                    .map(move |i| (k, i))
            })
            .collect();
        let uses: Vec<crate::renames::NameUse> = named.iter().map(|(k, i)| self.old_src(&ctx[*k]).name_use(*i)).collect();
        let method = uses.contains(&crate::renames::NameUse::Def("method"));
        let hits: Vec<(usize, usize)> = named
            .iter()
            .zip(&uses)
            .filter(|(_, name_use)| kind.is_none_or(|kind| name_use.fits(kind, method)))
            .map(|(hit, _)| *hit)
            .collect();
        // The global spelling of a plain rename can also refer to a local. Only a hit on
        // the actual declaration supplies a new name for its documentation, in either statement order.
        if kind.is_none() && self.trees.doc_names.contains(from) && !self.inside_carrier() {
            for &(k, i) in &hits {
                let place = &ctx[k];
                let src = self.old_src(place);
                let Some(item) = src.named_item_at(i) else { continue };
                self.doc_renames
                    .entry(place.file.clone())
                    .or_default()
                    .entry(item)
                    .or_default()
                    .insert(to.clone());
            }
        }
        if hits.is_empty() {
            let kind = kind.map_or(String::new(), |kind| format!(" that can name a {kind}"));
            return Err(format!("no name `{from}`{kind} in the scope"));
        }
        if let Some(note) = kind.map_or_else(|| self.two_classes(from, &named, &uses, ctx), |_| None) {
            self.hints.entry(id).or_default().push(note);
        }
        let edits = hits
            .iter()
            .map(|(k, i)| {
                let src = self.old_src(&ctx[*k]);
                let (start, end) = src.tokens.bytes(*i, i + 1);
                Edit {
                    parts: vec![Part::Text(src.name_use(*i).renamed(kind, from, to))],
                    ..Eval::cut(&ctx[*k], (start, end), id)
                }
            })
            .collect();
        Ok((edits, hits.iter().map(|(k, i)| self.site_line(&ctx[*k], Side::Old, *i)).collect()))
    }

    /// A note for a plain rename of a name that the scope has as a value and as a module or
    /// a type path: the rename renames the two, and a kind renames one.
    fn two_classes(&self, from: &str, named: &[(usize, usize)], uses: &[crate::renames::NameUse], ctx: &[Place]) -> Option<String> {
        let firsts: Vec<(&str, String)> = ["a value", "a module or a type"]
            .into_iter()
            .filter_map(|class| {
                let at = uses.iter().position(|name_use| name_use.class() == Some(class))?;
                let (file, line) = self.site_line(&ctx[named[at].0], Side::Old, named[at].1);
                Some((class, format!("\"{file}\" line {line}")))
            })
            .collect();
        match firsts.as_slice() {
            [(a, at_a), (b, at_b)] => Some(format!(
                "the name `{from}` names {a} ({at_a}) and {b} ({at_b}) in the scope, and a plain rename renames the two; for one kind, write `rename fn {from} => …` or `rename mod {from} => …`"
            )),
            _ => None,
        }
    }

    fn add_file(&mut self, id: usize, path: &str, body: Option<&[Entry]>) -> Result<Done, String> {
        if !self.trees.new_files.contains(path) || self.trees.old_files.contains(path) {
            return Err(format!(
                "`add file \"{path}\"`: the new tree must have the file and the old tree must not"
            ));
        }
        let site = vec![(path.to_string(), 1)];
        let Some(body) = body else {
            if self.trees.added.contains(path) {
                self.fills.push((id, path.to_string()));
                self.file_ops.push(FileOp::Mode(path.to_string()));
                return Ok((Vec::new(), site));
            }
            if self.trees.move_targets.contains(path) {
                return Err(format!(
                    "conflict: `add file \"{path}\"` takes the whole file from the new tree, and a `move` puts code into it; write `add file \"{path}\" {{ add {{ … }} }}` for its new nodes, or no `add file`"
                ));
            }
            self.file_ops.push(FileOp::Add(path.to_string()));
            return Ok((Vec::new(), site));
        };
        self.file_ops.push(FileOp::Add(path.to_string()));
        let place = self
            .file_place(path)
            .ok_or_else(|| format!("`add file \"{path}\" {{ … }}`: statements need a source file"))?;
        self.entries(body, &[place]);
        Ok((Vec::new(), site))
    }

    fn remove_file(&mut self, path: &str) -> Result<Done, String> {
        if !self.trees.old_files.contains(path) || self.trees.new_files.contains(path) {
            return Err(format!(
                "`remove file \"{path}\"`: the old tree must have the file and the new tree must not"
            ));
        }
        self.file_ops.push(FileOp::Remove(path.to_string()));
        Ok((Vec::new(), vec![(path.to_string(), 1)]))
    }

    /// The byte where an anchor of the old tree is, and the index of its place.
    pub(crate) fn anchor_point(&self, anchor: &Anchor, ctx: &[Place]) -> Result<(usize, usize), String> {
        let (block, after) = match anchor {
            Anchor::After(block) => (block, true),
            Anchor::Before(block) => (block, false),
            Anchor::Tree => return Err("a move with no stated place takes the place of its code in the new tree".to_string()),
            Anchor::Start | Anchor::End => {
                let [place] = ctx else {
                    return Err(format!(
                        "`at start` and `at end` need a scope with one place; this scope has {}",
                        ctx.len()
                    ));
                };
                return Ok((
                    0,
                    if matches!(anchor, Anchor::Start) {
                        place.old.start
                    } else {
                        place.old.end
                    },
                ));
            }
        };
        let found = self.anchor_site(block, ctx).map_err(|error| {
            format!(
                "the place `{} {{ … }}` of line {}: {error}",
                if after { "after" } else { "before" },
                block.line
            )
        })?;
        let src = self.old_src(&ctx[found.place]);
        // An anchor on an alternative of an or-pattern is the alternative with no `|`: the
        // added alternative writes its `|`.
        let whole = if src.alternative(found.site.lo, found.site.hi) {
            src.tokens.bytes(found.site.lo, found.site.hi)
        } else {
            Eval::elem_bytes(src, &found.site, true).0
        };
        Ok((found.place, if after { whole.1 } else { whole.0 }))
    }

    /// The one site of an anchor in the old tree. An anchor names the place of a list
    /// element, so a whole list element wins over a node of a different kind: in `fn size(n:
    /// usize) -> usize { n }`, `before { n }` names the tail `n`, not the pattern of the
    /// parameter, and `before { $e:expr }` names the tail, not the body block.
    pub(crate) fn anchor_site(&self, block: &Block, ctx: &[Place]) -> Result<Found, String> {
        self.one_first(block, ctx, (Side::Old, Holes::Strict), &[Accept::Elem, Accept::Node])
            .map(|(_, found)| found)
    }

    /// What the result must show for a node at an anchor: the anchor next to it on the
    /// stated side. `None` when the anchor is no one list element, and for `at start` and
    /// `at end` (several nodes can go to one end; the order of the new tree orders them).
    pub(crate) fn anchor_claim(&self, anchor: &Anchor, ctx: &[Place]) -> Option<Claim> {
        let (block, after) = match anchor {
            Anchor::After(block) => (block, true),
            Anchor::Before(block) => (block, false),
            Anchor::Start | Anchor::End | Anchor::Tree => return None,
        };
        let found = self.anchor_site(block, ctx).ok()?;
        let src = self.old_src(&ctx[found.place]);
        let lo = src.snap_start(found.site.lo, found.site.hi);
        let hi = src.snap_end(lo, found.site.hi);
        let key = src.elem_key(lo, hi)?;
        let (whole, hole) = Eval::elem_bytes(src, &found.site, true);
        Some(Claim {
            anchor: Some(hole.unwrap_or(whole)),
            want: Want::Next(after, key),
            shown: format!("{} {{ {} }}", if after { "after" } else { "before" }, src.tokens.short(lo, hi, 6)),
        })
    }
}
