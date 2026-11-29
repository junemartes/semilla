//! [R106.18-1] The sites of a stated extract, inline, or map of code in pass A (design 106):
//! the statement names the body and each callee, and the syntax relates the changed nodes to
//! them. Pass A needs no compiled code. Pass B compares the moved code of each site; it changes
//! no site.

use std::collections::BTreeSet;

use semilla_core::{Anchor, IntentFile};
use semilla_syntax::{Edit, EditKind, Workspace};

use super::fit::{Tok, heads};
use super::syntax::SyntaxClaims;
use crate::StepInput;

/// The longest text of a body that the search of moved code reads: a longer body gives no
/// site (the search tries each run of its tokens).
const MAX_TEXT: usize = 8000;

/// The version of a path of a statement: `before::` is the old tree, `after::` the new tree.
fn side_of(path: &str) -> Option<usize> {
    let path = path.trim();
    ["before::", "after::"].iter().position(|facade| path.starts_with(facade))
}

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

impl Moved {
    /// The statements `#[extract]` and `#[inlined]` of the files (also `moved_code` of the
    /// method form), in their order. A statement whose paths the item tree does not resolve
    /// waits for pass B (R106.15-1): it has no site in pass A.
    fn of_files(files: &[IntentFile], resolver: &SyntaxClaims<'_>) -> Vec<Moved> {
        heads(files)
            .into_iter()
            .filter(|head| matches!(head.kind.as_str(), "extract" | "inlined") && head.first == 1 && head.scope.len() >= 2)
            .filter_map(|head| {
                // A path with no version is a callee of the default side: the new tree for an
                // extract, the old tree for an inline.
                let side = side_of(&head.scope[1]).unwrap_or(usize::from(head.kind == "extract"));
                let body = resolver.scope_items(&head.scope[0])?;
                let callees = head.scope[1..]
                    .iter()
                    .map(|path| Callee::of(resolver, path, side))
                    .collect::<Option<Vec<Callee>>>()?;
                Some(Moved { body, callees, side })
            })
            .collect()
    }

    /// The statements `--same 'extract BODY CALLEES'` and `--same 'inline BODY CALLEES'` (the
    /// short forms, R94.6-1; the callees as a list with `,`), in their order.
    fn of_options(input: &StepInput, resolver: &SyntaxClaims<'_>) -> Vec<Moved> {
        crate::transforms::statements(input)
            .into_iter()
            .filter_map(|(inline, body, callees)| {
                let side = usize::from(!inline);
                let callees = callees
                    .split(',')
                    .map(|path| Callee::of(resolver, path, side))
                    .collect::<Option<Vec<Callee>>>()?;
                Some(Moved {
                    body: resolver.scope_items(&body)?,
                    callees,
                    side,
                })
            })
            .collect()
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

/// [R106.18-1] The sites of the stated extracts, inlines, and maps of code of the intent files
/// and of the options by their syntax (pass A): each site is a set of the indices of its nodes in `edits` of the
/// step. A node is in the site of the first statement that has it.
pub(super) fn sites(input: &StepInput, trees: [&Workspace; 2], edits: &[Edit], indices: &[usize]) -> Vec<BTreeSet<usize>> {
    let resolver = SyntaxClaims::new(trees);
    let mut taken: BTreeSet<usize> = BTreeSet::new();
    let mut statements = Moved::of_files(&input.step.agent.intent, &resolver);
    statements.extend(Moved::of_options(input, &resolver));
    statements
        .iter()
        .filter_map(|moved| {
            let open: Vec<(usize, &Edit)> = indices
                .iter()
                .filter(|index| !taken.contains(*index))
                .map(|index| (*index, &edits[*index]))
                .collect();
            let found = moved.site(trees, &open);
            taken.extend(found.iter().copied());
            (found.len() >= 2).then_some(found)
        })
        .collect()
}
