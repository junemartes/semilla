//! [R106.18-1] The sites of a stated extract, inline, or map of code in pass A (design 106):
//! the statement names the body and each callee, and the syntax relates the changed nodes to
//! them. Pass A needs no compiled code. Pass B compares the moved code of each site; it changes
//! no site.

use std::collections::{BTreeMap, BTreeSet};

use semilla_core::{Anchor, EntryKind};
use semilla_syntax::{Edit, EditKind, Workspace};

use super::fit::Tok;
use super::syntax::SyntaxClaims;
use crate::transforms::MovedSite;
use crate::{StepInput, StepOutcome};

/// The longest text of a body that the search of moved code reads: a longer body gives no
/// site (the search tries each run of its tokens).
const MAX_TEXT: usize = 8000;

/// The longest code of a node that the cause of a false statement quotes.
const NEAREST_TEXT: usize = 80;

/// True when the tokens call the function or method with the last name `name`: the name is
/// followed by its argument list, at any depth of the groups.
fn calls(tokens: &[Tok], name: &str) -> bool {
    tokens.iter().zip(tokens.iter().skip(1)).any(|pair| match pair {
        (Tok::Word(word), Tok::Group('(', _)) => word == name,
        (Tok::Path(segments), Tok::Group('(', _)) => segments.last().is_some_and(|last| last == name),
        _ => false,
    }) || tokens.iter().any(|token| matches!(token, Tok::Group(_, inner) if calls(inner, name)))
}

/// The tokens of the node of an anchor in a tree, with no last `;`.
pub(super) fn tokens_at(tree: &Workspace, anchor: &Anchor) -> Option<Vec<Tok>> {
    let node = semilla_syntax::resolve_node(tree, anchor)?;
    let mut tokens = Tok::list(&node.text, &BTreeSet::new())?;
    if matches!(tokens.last(), Some(Tok::Word(mark)) if mark == ";") {
        tokens.pop();
    }
    Some(tokens)
}

/// One callee of a statement: its item in each version, and its last name.
struct Callee {
    items: [Option<String>; 2],
    name: String,
}

impl Callee {
    /// The callee of a path, with its item in each version by the item tree; `None` when the
    /// side of the callee has no such item (the statement waits for pass B).
    fn of(resolver: &SyntaxClaims<'_>, path: &str, side: usize) -> Option<Callee> {
        let items = resolver.scope_items(path)?;
        let name = items[side].as_deref()?.rsplit("::").next()?.to_string();
        Some(Callee { items, name })
    }
}

/// One stated extract (the code of the body goes into the callees) or inline (the code of the
/// callees goes into the body). `side` is the version of the callees: the new tree for an
/// extract, the old tree for an inline; the body has the code on the other side.
struct Moved {
    body: [Option<String>; 2],
    callees: Vec<Callee>,
    side: usize,
}

/// [R110.1-5] The rule of the result of a stated extract, inline, or map of code on the syntax.
pub(crate) const RULE_MOVED: &str = "R110.1-5";

/// [R110.6-3] The rule of a body that moves to a new method of the same self type.
pub(crate) const RULE_BODY_MOVE: &str = "R110.6-3";

impl Moved {
    /// [R110.2-2] The statement `--same 'extract BODY CALLEES'` or `--same 'inline BODY
    /// CALLEES'` (also the statements `#[extract]`, `#[inlined]`, and `moved_code` of an intent
    /// file; the callees as a list with `,`). A path that the item tree does not resolve on its
    /// side makes the statement not placed: the error names the path.
    fn of_option(resolver: &SyntaxClaims<'_>, inline: bool, body: &str, callees: &str) -> Result<Moved, String> {
        let side = usize::from(!inline);
        let missing = |path: &str, version: &str| {
            format!(
                "not placed: the item tree of the {version} has no item `{path}` ({RULE_MOVED}, R110.2-2){}",
                resolver.nearest(path)
            )
        };
        let body = resolver.scope_items(body).ok_or_else(|| missing(body, "two versions"))?;
        let callees = callees
            .split(',')
            .map(|path| Callee::of(resolver, path, side).ok_or_else(|| missing(path, if inline { "old version" } else { "new version" })))
            .collect::<Result<Vec<Callee>, String>>()?;
        Ok(Moved { body, callees, side })
    }

    /// True when the edit has an anchor in the item `item` of the side `side`.
    fn in_item(edit: &Edit, side: usize, item: Option<&str>) -> bool {
        let anchor = if side == 0 { &edit.before } else { &edit.after };
        anchor.as_ref().is_some_and(|anchor| Some(anchor.item.as_str()) == item)
    }

    /// True when a node of the callee is a part of its site: the callee is added or removed
    /// (each of its nodes), or the code of the node was in the body on the other side.
    fn callee_node(&self, trees: [&Workspace; 2], callee: &Callee, edit: &Edit) -> bool {
        if !Self::in_item(edit, self.side, callee.items[self.side].as_deref()) {
            return false;
        }
        let other = 1 - self.side;
        if callee.items[other].is_none() {
            return true;
        }
        Self::found_in(trees, edit, self.side, self.body[other].as_deref(), other)
    }

    /// True when a node of the body is a part of the site of the callee: on the side of the
    /// callee, its code calls the callee.
    fn calls_callee(&self, trees: [&Workspace; 2], callee: &Callee, edit: &Edit) -> bool {
        let anchor = if self.side == 0 { &edit.before } else { &edit.after };
        anchor
            .as_ref()
            .filter(|anchor| Some(anchor.item.as_str()) == self.body[self.side].as_deref())
            .and_then(|anchor| tokens_at(trees[self.side], anchor))
            .is_some_and(|tokens| calls(&tokens, &callee.name))
    }

    /// True when a node of the body of a map of code between bodies is a part of its site: a
    /// node of one side whose code is in each callee on the other side. A node whose code is
    /// not in each callee is a real edit inside the map (R104.4-2).
    fn moved_to_each(&self, trees: [&Workspace; 2], callees: &[&Callee], edit: &Edit) -> bool {
        let other = 1 - self.side;
        let anchors = [&edit.before, &edit.after];
        Self::in_item(edit, other, self.body[other].as_deref())
            && anchors[self.side].is_none()
            && matches!(edit.kind, EditKind::Deleted | EditKind::Inserted)
            && callees
                .iter()
                .all(|callee| Self::found_in(trees, edit, other, callee.items[self.side].as_deref(), self.side))
    }

    /// True when the code of the edit on the side `side` is a part of the code of the item
    /// `item` of the side `into` (the token text, with one space between two tokens).
    fn found_in(trees: [&Workspace; 2], edit: &Edit, side: usize, item: Option<&str>, into: usize) -> bool {
        let anchor = if side == 0 { &edit.before } else { &edit.after };
        let (Some(anchor), Some(item)) = (anchor, item) else {
            return false;
        };
        let whole = Anchor {
            item: item.to_string(),
            path: Vec::new(),
        };
        match (tokens_at(trees[side], anchor), tokens_at(trees[into], &whole)) {
            (Some(code), Some(target)) if !code.is_empty() => Tok::text(&target).contains(&Tok::text(&code)),
            _ => false,
        }
    }

    /// True when the syntax shows the moved code of a callee that one version has: its body,
    /// with each parameter as a hole, fits a run of the code of the body on the other side.
    /// Else the code of the callee is a real edit (pass B finds no moved code), and the callee
    /// has no site in pass A.
    fn code_moved(&self, trees: [&Workspace; 2], callee: &Callee) -> bool {
        let other = 1 - self.side;
        let (Some(item), Some(body)) = (callee.items[self.side].as_deref(), self.body[other].as_deref()) else {
            return false;
        };
        let Some(found) = trees[self.side].items.get(item) else {
            return false;
        };
        let holes = Self::params(&found.signature);
        let pattern = found.body.as_ref().and_then(|node| Tok::list(&node.text, &holes));
        let pattern = match pattern.as_deref() {
            Some([Tok::Group('{', inner)]) => inner.clone(),
            Some(tokens) => tokens.to_vec(),
            None => return false,
        };
        let whole = Anchor {
            item: body.to_string(),
            path: Vec::new(),
        };
        // A body of holes only fits each code: it shows no moved code.
        let shows = pattern.iter().any(|token| !matches!(token, Tok::Hole(_)));
        let short = semilla_syntax::resolve_node(trees[other], &whole).is_some_and(|node| node.text.len() <= MAX_TEXT);
        shows && short && tokens_at(trees[other], &whole).is_some_and(|code| Tok::fits_in(&pattern, &code))
    }

    /// The names of the parameters of a function signature (not `self`).
    fn params(signature: &str) -> BTreeSet<String> {
        let tokens = Tok::list(signature, &BTreeSet::new()).unwrap_or_default();
        let Some(Tok::Group(_, inner)) = tokens.iter().find(|token| matches!(token, Tok::Group('(', _))) else {
            return BTreeSet::new();
        };
        inner
            .split(Tok::separates)
            .filter_map(|param| {
                param.iter().find_map(|token| match token {
                    Tok::Word(word) if word != "mut" && word != "self" && word.starts_with(|first: char| first.is_alphabetic() || first == '_') => {
                        Some(word.clone())
                    }
                    _ => None,
                })
            })
            .collect()
    }

    /// The changed nodes of the callee (not a moved node with the same text on the two sides).
    fn own(&self, trees: [&Workspace; 2], callee: &Callee, edits: &[(usize, &Edit)]) -> BTreeSet<usize> {
        edits
            .iter()
            .filter(|(_, edit)| edit.text_before.is_none() || edit.text_before != edit.text_after)
            .filter(|(_, edit)| self.callee_node(trees, callee, edit))
            .map(|(index, _)| *index)
            .collect()
    }

    /// True when a callee has `#[track_caller]`: the caller location is a value that the call
    /// gives, so the map check cannot decide (R104.4-3), and the statement has no site.
    fn tracks_caller(trees: [&Workspace; 2], callee: &Callee) -> bool {
        (0..2).any(|side| {
            callee.items[side]
                .as_deref()
                .and_then(|item| trees[side].items.get(item))
                .is_some_and(|item| item.attrs.iter().any(|attr| attr.contains("track_caller")))
        })
    }

    /// [R110.1-5] The result of the statement by the syntax: the nodes of its site (two or more),
    /// or the cause of a false statement with the first callee whose moved code the syntax does
    /// not show.
    fn result(&self, trees: [&Workspace; 2], edits: &[(usize, &Edit)], body: &str) -> Result<BTreeSet<usize>, String> {
        let site = self.site(trees, edits);
        if site.len() >= 2 {
            return Ok(site);
        }
        let other = 1 - self.side;
        let name = |callee: &Callee| callee.items[self.side].clone().unwrap_or_default();
        let version = |side: usize| if side == 0 { "old" } else { "new" };
        let cause = if let Some(callee) = self.callees.iter().find(|callee| Self::tracks_caller(trees, callee)) {
            format!(
                "the callee `{}` has `#[track_caller]`: the caller location is a value that the call gives (R104.4-3)",
                name(callee)
            )
        } else if let Some(callee) = self
            .callees
            .iter()
            .find(|callee| callee.items[other].is_none() && !self.code_moved(trees, callee))
        {
            format!(
                "the body of `{}` (each parameter a hole) fits no run of the code of the {} `{body}`",
                name(callee),
                version(other)
            )
        } else if let Some(callee) = self.callees.iter().find(|callee| callee.items[other].is_none()) {
            format!(
                "no changed node of the {} `{body}` calls `{}`, or `{}` has no changed node",
                version(self.side),
                callee.name,
                name(callee)
            )
        } else {
            format!(
                "the code of fewer than two changed nodes of the {} `{body}` is in each of `{}`",
                version(other),
                self.callees.iter().map(name).collect::<Vec<_>>().join("`, `")
            )
        };
        Err(format!(
            "false: the syntax shows no moved code ({RULE_MOVED}): {cause}{}",
            self.nearest(trees, edits)
        ))
    }

    /// The first changed node of the body on the side of the moved code, with its code: the
    /// place that a writer reads first when the statement is false.
    fn nearest(&self, trees: [&Workspace; 2], edits: &[(usize, &Edit)]) -> String {
        let other = 1 - self.side;
        edits
            .iter()
            .filter(|(_, edit)| Self::in_item(edit, other, self.body[other].as_deref()))
            .find_map(|(_, edit)| {
                let anchor = if other == 0 { edit.before.as_ref() } else { edit.after.as_ref() }?;
                let code = Tok::text(&tokens_at(trees[other], anchor)?);
                let short: String = code.chars().take(NEAREST_TEXT).collect();
                let more = if short.len() < code.len() { " …" } else { "" };
                Some(format!("; the first changed node of the body: `{short}{more}` at `{anchor}`"))
            })
            .unwrap_or_default()
    }

    /// [R106.18-1] The site of the statement (one site: the statement is one change). A callee
    /// that one version has (an extract into a new function, an inline of a removed one) is a
    /// part of it with the nodes of the body that call it, when the syntax shows its moved code.
    /// The callees of the two versions (a map of code between bodies) are a part of it with the
    /// nodes of the body whose code is in each of them.
    fn site(&self, trees: [&Workspace; 2], edits: &[(usize, &Edit)]) -> BTreeSet<usize> {
        if self.callees.iter().any(|callee| Self::tracks_caller(trees, callee)) {
            return BTreeSet::new();
        }
        let other = 1 - self.side;
        let (kept, new): (Vec<&Callee>, Vec<&Callee>) = self.callees.iter().partition(|callee| callee.items[other].is_some());
        let mut site: BTreeSet<usize> = new
            .into_iter()
            .filter(|callee| self.code_moved(trees, callee))
            .filter_map(|callee| {
                let own = self.own(trees, callee, edits);
                let body: BTreeSet<usize> = edits
                    .iter()
                    .filter(|(index, edit)| !own.contains(index) && self.calls_callee(trees, callee, edit))
                    .map(|(index, _)| *index)
                    .collect();
                (!own.is_empty() && !body.is_empty()).then(|| own.into_iter().chain(body))
            })
            .flatten()
            .collect();
        let mut map: BTreeSet<usize> = kept.iter().flat_map(|callee| self.own(trees, callee, edits)).collect();
        map.extend(
            edits
                .iter()
                .filter(|(index, edit)| !map.contains(index) && self.moved_to_each(trees, &kept, edit))
                .map(|(index, _)| *index)
                .collect::<Vec<usize>>(),
        );
        if map.len() >= 2 {
            site.extend(map);
        }
        site
    }
}

/// [R110.6-3] A body that moves to a new method of the same self type, as pass A proposes it:
/// the old item stays, and the new item has the old body of the old item.
pub(crate) struct BodyMove {
    pub(crate) old: String,
    pub(crate) new: String,
    /// The node of the new item, and each removed node of the old body whose code is in the
    /// new body. The other edits of the old item (its new body, the call) are no nodes of it.
    pub(crate) nodes: BTreeSet<usize>,
}

impl BodyMove {
    /// The tokens of the body of a function of a tree, with no outer braces, and each parameter
    /// of the function as a hole when `holes` is true.
    fn body_tokens(tree: &Workspace, path: &str, holes: bool) -> Option<Vec<Tok>> {
        let item = tree.items.get(path)?;
        let names = if holes { Moved::params(&item.signature) } else { BTreeSet::new() };
        let node = item.body.as_ref().filter(|node| node.text.len() <= MAX_TEXT)?;
        match Tok::list(&node.text, &names)?.as_slice() {
            [Tok::Group('{', inner)] => Some(inner.clone()),
            other => Some(other.to_vec()),
        }
    }

    /// The text of the entry: the move and the rule.
    pub(crate) fn text(&self) -> String {
        format!(
            "moved code: the body of `{}` is now the body of `{}` (R110.6-3, by the syntax: a proposal; the new body of `{}` is an entry of its own)",
            self.old, self.new, self.old
        )
    }
}

/// [R110.6-3] The bodies that move to a new method of the same self type, by the syntax: a new
/// function whose body (each parameter a hole) fits the whole old body of exactly one function
/// of the same self type that the two trees have and that the step edits. A node of a statement
/// (`taken`) is in no such move.
pub(super) fn body_moves(trees: [&Workspace; 2], edits: &[Edit], indices: &[usize], taken: &BTreeSet<usize>) -> Vec<BodyMove> {
    let paths = [crate::identity::OwnPaths::new(trees[0]), crate::identity::OwnPaths::new(trees[1])];
    let open: Vec<(usize, &Edit)> = indices
        .iter()
        .filter(|index| !taken.contains(*index))
        .map(|index| (*index, &edits[*index]))
        .collect();
    let item_of = |edit: &Edit, side: usize| [&edit.before, &edit.after][side].as_ref().map(|anchor| anchor.item.clone());
    let edited: BTreeSet<String> = open
        .iter()
        .filter_map(|(_, edit)| item_of(edit, 0))
        .filter(|item| trees[1].items.contains_key(item))
        .collect();
    open.iter()
        .filter(|(_, edit)| edit.kind == EditKind::ItemAdded && edit.after.as_ref().is_some_and(|anchor| anchor.path.is_empty()))
        .filter_map(|(index, edit)| {
            let new = item_of(edit, 1)?;
            let self_type = paths[1].owner_type(&new)?;
            let pattern = BodyMove::body_tokens(trees[1], &new, true).filter(|tokens| !tokens.is_empty())?;
            let mut fits = edited.iter().filter(|old| {
                paths[0].owner_type(old).as_ref() == Some(&self_type)
                    && BodyMove::body_tokens(trees[0], old, false).is_some_and(|code| Tok::fit(&pattern, &code, BTreeMap::new()).is_some())
            });
            let (Some(old), None) = (fits.next(), fits.next()) else {
                return None;
            };
            let moved: BTreeSet<usize> = open
                .iter()
                .filter(|(_, other)| other.kind == EditKind::Deleted && Moved::found_in(trees, other, 0, Some(&new), 1))
                .filter(|(_, other)| item_of(other, 0).as_ref() == Some(old))
                .map(|(at, _)| *at)
                .chain([*index])
                .collect();
            Some(BodyMove {
                old: old.clone(),
                new,
                nodes: moved,
            })
        })
        .collect()
}

/// [R110.6-3] The kind of each node of the body moves of pass A: an extract that Semilla
/// proposes. A kind of the compiled check (R94.1-1) at the node is the judgment of pass B; with
/// no such kind the judgment is "not decided". The result: the nodes of each move, to join.
pub(super) fn propose_body_moves(
    outcome: &mut StepOutcome,
    trees: [&Workspace; 2],
    indices: &[usize],
    taken: &BTreeSet<usize>,
) -> Vec<BTreeSet<usize>> {
    let moves = body_moves(trees, &outcome.edits, indices, taken);
    for found in &moves {
        for node in &found.nodes {
            let compiled = outcome.transforms.nodes.remove(node);
            let judgment = compiled.as_ref().map_or_else(
                || "not decided: no compiled form of the fact: the compiled check finds no extract".to_string(),
                |kind| kind.check.clone(),
            );
            outcome.transforms.nodes.insert(
                *node,
                crate::diffmap::NodeKind {
                    kind: EntryKind::Extract,
                    syntax_only: false,
                    rule: RULE_BODY_MOVE,
                    check: format!("{}; the compiled check: {judgment}", found.text()),
                    order: compiled.and_then(|kind| kind.order),
                },
            );
        }
    }
    moves.into_iter().map(|found| found.nodes).collect()
}

/// [R106.18-1] [R110.1-5] The result of each stated extract, inline, and map of code by its
/// syntax (pass A), in the order of the statements: the indices of the nodes of its site in
/// `edits` of the step, or the cause of a false or a not placed statement. A node is in the site
/// of the first statement that has it. The compiled code changes no result.
pub(super) fn sites(input: &StepInput, trees: [&Workspace; 2], edits: &[Edit], indices: &[usize]) -> Vec<MovedSite> {
    let resolver = SyntaxClaims::new(trees);
    let mut taken: BTreeSet<usize> = BTreeSet::new();
    crate::transforms::statements(input)
        .into_iter()
        .map(|(inline, body, callee)| {
            let open: Vec<(usize, &Edit)> = indices
                .iter()
                .filter(|index| !taken.contains(*index))
                .map(|index| (*index, &edits[*index]))
                .collect();
            let result = Moved::of_option(&resolver, inline, &body, &callee).and_then(|moved| moved.result(trees, &open, &body));
            taken.extend(result.iter().flatten().copied());
            MovedSite {
                inline,
                body,
                callee,
                nodes: result.clone().unwrap_or_default(),
                miss: result.err(),
            }
        })
        .collect()
}
