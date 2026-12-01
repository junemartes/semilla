//! [R106.17-1] The sites of a pair of code in pass A (design 106): the two closures of a
//! statement `#[rewrite]` fit the old code and the new code of a site by their syntax, with
//! each parameter as a hole. Pass A needs no compiled code. [R110.1-1] The fit gives the result
//! of the statement too: pass B translates the statement to its compiled form, and it changes
//! no site and no result.

use std::collections::{BTreeMap, BTreeSet};

use semilla_core::{Anchor, IntentFile};

use semilla_syntax::rs::{AstNode, SyntaxNode, ast};
use semilla_syntax::{Edit, Workspace};

use super::syntax::SyntaxClaims;

/// [R110.1-1] The result of a pair of code comes from the syntax fit.
pub(crate) const RULE_SYNTAX: &str = "R110.1-1";
/// [R110.2-2] A scope that the item tree does not resolve: the statement is not placed.
pub(crate) const RULE_NOT_PLACED: &str = "R110.2-2";

/// The text that each hole binds to, by the name of its parameter; a local of a closure has the
/// key `'NAME` (R110.3-3).
type Binds = BTreeMap<String, String>;

/// The place of a site on one side: the item and the path of the node in the item.
type Key = (String, String);

mod context;
mod expanded;
mod miss;
mod near;
mod node;
mod tok;
pub(super) use node::{Code, Matcher, Named, Pattern};
pub(super) use tok::Tok;

/// One pair of code of a statement `#[rewrite]`: the pattern of each closure with its holes,
/// and the items of its scope in each version (`None`: no scope, each changed body).
#[derive(Clone)]
struct Pair {
    /// The intent file and the function of the statement.
    name: (String, String),
    patterns: [Pattern; 2],
    scope: Option<[Option<String>; 2]>,
    /// [R110.3-7] The type of each hole whose type names an item of its version, as the path of
    /// the item (with no facade, no reference, and no generic arguments).
    types: [BTreeMap<String, String>; 2],
}

/// The fit of one node: the key of its site on each side that it has, and the bindings.
struct Fit {
    keys: [Option<Key>; 2],
    binds: Binds,
}

/// The two versions of a step for the fit: the trees, their parsed files and records, and the
/// resolver of the paths of the intent files.
pub(super) struct Versions<'a> {
    trees: [&'a Workspace; 2],
    codes: [Code<'a>; 2],
    resolver: SyntaxClaims<'a>,
    /// [R119-5] The compare of the expanded code of the step, when the step has the records.
    expanded: Option<&'a crate::macros::Outcome>,
}

impl<'a> Versions<'a> {
    pub(super) fn new(trees: [&'a Workspace; 2]) -> Versions<'a> {
        Versions {
            trees,
            codes: [Code::new(trees[0], 0), Code::new(trees[1], 1)],
            resolver: SyntaxClaims::new(trees),
            expanded: None,
        }
    }

    /// The matcher of a pattern in an item of a side.
    pub(super) fn matcher<'b>(&'b self, pattern: &'b Pattern, side: usize, item: &'b str, lenient: bool) -> Matcher<'b> {
        Matcher {
            pattern,
            code: &self.codes[side],
            item,
            lenient,
        }
    }

    pub(super) fn trees(&self) -> [&'a Workspace; 2] {
        self.trees
    }

    pub(super) fn code(&self, side: usize) -> &Code<'a> {
        &self.codes[side]
    }
}

/// The heads of the statements of one intent file, in their order.
pub(super) fn file_heads(file: &IntentFile) -> Vec<semilla_intent::heads::Head> {
    let text = if semilla_intent::methods::is_method_form(&file.text) {
        semilla_intent::methods::full_text(&file.path, &file.text)
    } else {
        file.text.clone()
    };
    semilla_intent::heads::check(&file.path, &text).0
}

impl Pair {
    /// The pairs of code of the files, in the order of the statements. [R110.2-2] A pair whose
    /// scope the item tree does not resolve is not placed: it has no site, and its cause names
    /// the scope.
    fn of_files(files: &[IntentFile], resolver: &SyntaxClaims<'_>) -> Vec<Result<Pair, Placed>> {
        files
            .iter()
            .flat_map(|file| file_heads(file).into_iter().map(|head| (file.path.clone(), head)))
            .filter(|(_, head)| head.kind == "rewrite" && head.closure && head.closures.len() == 2 && head.scope.len() <= 1)
            .map(|(file, head)| {
                let name = (file, head.function.clone());
                let miss = |cause: String| Placed {
                    name: name.clone(),
                    sites: Vec::new(),
                    places: Vec::new(),
                    miss: Some(cause),
                };
                let (Some(old), Some(new)) = (
                    Pattern::closure(&head.closures[0].0, &head.closures[0].1),
                    Pattern::closure(&head.closures[1].0, &head.closures[1].1),
                ) else {
                    return Err(miss(format!("false: a closure body is no expression of the parser ({RULE_SYNTAX})")));
                };
                let scope = match head.scope.first() {
                    Some(path) => Some(resolver.scope_items_of_each_configuration(path).ok_or_else(|| {
                        miss(format!(
                            "not placed: the item tree of the two versions has no single item for the scope `{}` ({RULE_NOT_PLACED}){}",
                            path.trim(),
                            resolver.nearest(path)
                        ))
                    })?),
                    None => None,
                };
                let types = [0, 1].map(|side| {
                    head.closures[side]
                        .0
                        .iter()
                        .zip(head.closure_types.get(side).into_iter().flatten())
                        .filter_map(|(pattern, ty)| {
                            let own = type_path(ty);
                            let path = own.strip_prefix(super::facade(side))?;
                            // A path through a re-export names the item of its definition.
                            let item = resolver.found(side, path).unwrap_or_else(|| path.to_string());
                            Some((Pattern::param_name(pattern)?, item))
                        })
                        .collect()
                });
                Ok(Pair {
                    name: name.clone(),
                    patterns: [old, new],
                    scope,
                    types,
                })
            })
            .collect()
    }

    /// True when a node of the item `item` of a side is in the scope.
    fn in_scope(&self, side: usize, item: &str) -> bool {
        self.scope.as_ref().is_none_or(|items| items[side].as_deref() == Some(item))
    }

    /// [R116-1] The fits of one pattern of a side at the node of `anchor` and at each node that
    /// holds it (the lowest node first), each with its key and its bindings. [R110.3-2] A
    /// pattern with statements fits each run of the block of a statement node that holds the
    /// node; the key of a run is the block and the first statement of the run.
    fn pattern_fits(
        &self,
        versions: &Versions<'_>,
        pattern: &Pattern,
        side: usize,
        anchor: &Anchor,
        binds: &Binds,
        lenient: bool,
    ) -> Vec<(Key, Binds)> {
        let start: Binds = binds
            .iter()
            .filter(|(name, _)| pattern.holes().contains(*name))
            .map(|(name, text)| (name.clone(), text.clone()))
            .collect();
        let matcher = versions.matcher(pattern, side, &anchor.item, lenient);
        prefixes(anchor)
            .filter_map(|part| {
                let node = semilla_syntax::resolve_node(versions.trees[side], &part)?;
                let parent = Anchor {
                    item: part.item.clone(),
                    path: part.path[..part.path.len() - 1].to_vec(),
                };
                let key = (part.item.clone(), part.to_string());
                let found = Self::inside_parentheses(versions.code(side).at(&part.item, node).nodes());
                let own = found
                    .iter()
                    .find_map(|code| {
                        let block = || pattern.run_length().and_then(|_| matcher.fit_block(code, &start));
                        matcher.fit_node(code, &start).or_else(block)
                    })
                    .map(|found| (key.clone(), found));
                let runs = found.iter().flat_map(|code| matcher.fit_runs(code, &start)).map(|(first, found)| {
                    let count = pattern.run_length().unwrap_or_default();
                    ((part.item.clone(), format!("{parent}#{first}+{count}")), found)
                });
                Some(own.into_iter().chain(runs).collect::<Vec<_>>())
            })
            .flatten()
            .filter_map(|(key, mut binds)| {
                self.types_agree(versions, side, &anchor.item, &mut binds, lenient)
                    .then_some((key, binds))
            })
            .collect()
    }

    /// [R116-2] The nodes of a site, with the node inside the parentheses of a node in
    /// parentheses (the typed node `ParenExpr` gives it): the parentheses around a whole node
    /// are no part of its code.
    fn inside_parentheses(nodes: Vec<SyntaxNode>) -> Vec<SyntaxNode> {
        let inner: Vec<SyntaxNode> = nodes
            .iter()
            .filter_map(|node| ast::ParenExpr::cast(node.clone())?.expr())
            .map(|expr| expr.syntax().clone())
            .collect();
        nodes.into_iter().chain(inner).collect()
    }

    /// [R110.3-7] True unless a hole whose type names an item of its version binds a parameter
    /// of the item whose type names another item of the tree: the syntax gives the type of a
    /// parameter, so a hole of one type never fits a value of another type there.
    /// [R112.2-1] A hole of such a type names an item, so before the record of the compiler
    /// of the version the fit waits: the diagnosis gives the note, and no site fits.
    fn types_agree(&self, versions: &Versions<'_>, side: usize, item: &str, binds: &mut Binds, lenient: bool) -> bool {
        let tree = versions.trees[side];
        if self.types[side].keys().any(|hole| binds.contains_key(hole))
            && let Some(cause) = versions.code(side).waits()
        {
            if lenient {
                binds
                    .entry(node::WAITING.to_string())
                    .or_insert(format!("the fit needs the definition of the type of a hole{cause}"));
            }
            return lenient;
        }
        let Some(signature) = tree.items.get(item).map(|found| found.signature.as_str()) else {
            return true;
        };
        self.types[side].iter().all(|(hole, want)| {
            let Some(have) = binds.get(hole).and_then(|name| param_type(signature, name)) else {
                return true;
            };
            let have = type_path(&have);
            let segments: Vec<&str> = have.split("::").collect();
            // A `use` item is no definition: the last names decide then.
            let definition = crate::sites::path_item(tree, item, &segments)
                .filter(|found| tree.items.get(found).is_some_and(|known| known.kind != semilla_syntax::ItemKind::Use));
            match definition {
                // The path of the hole type names the same definition from the item (through a
                // re-export that the resolver of pass A does not follow from the crate root).
                Some(found) => {
                    let own: Vec<&str> = std::iter::once("crate").chain(want.split("::").skip(1)).collect();
                    found == *want || crate::sites::path_item(tree, item, &own).is_some_and(|other| other == found)
                }
                None => want.rsplit("::").next() == segments.last().copied(),
            }
        })
    }

    /// The fit of one node: a changed node fits on the two sides with one binding of each hole
    /// of the two closures; a node of one side fits on its side.
    fn node_fit(&self, versions: &Versions<'_>, edit: &Edit) -> Option<Fit> {
        // A moved node with the same text on the two sides has no edit of its own: it is the old
        // side of a site only when a node of the new side pairs with it (R110.3-5: the old code
        // moves into the new code of the site).
        if edit.text_before.is_some() && edit.text_before == edit.text_after {
            let (key, binds) = self
                .side_fits(versions, 0, edit.before.as_ref()?, &Binds::new(), false)
                .into_iter()
                .next()?;
            return Some(Fit {
                keys: [Some(key), None],
                binds,
            });
        }
        match (&edit.before, &edit.after) {
            (Some(old), Some(new)) => self
                .side_fits(versions, 0, old, &Binds::new(), false)
                .into_iter()
                .find_map(|(old_key, binds)| {
                    let (new_key, more) = self.side_fits(versions, 1, new, &binds, false).into_iter().next()?;
                    Some(Fit {
                        keys: [Some(old_key), Some(new_key)],
                        binds: binds.into_iter().chain(more).collect(),
                    })
                }),
            (Some(anchor), None) | (None, Some(anchor)) => {
                let side = usize::from(edit.before.is_none());
                let fits = self.side_fits(versions, side, anchor, &Binds::new(), false);
                // [R110.3-5] A node of one side (an added arm, a removed call) is a part of a site
                // when the node that holds it fits on its side and the node at the same place of
                // the other tree fits the other closure.
                let both = fits.iter().find_map(|(key, binds)| {
                    let (other_key, more) = self
                        .side_fits(versions, 1 - side, &holder(anchor, key), binds, false)
                        .into_iter()
                        .next()?;
                    let mut keys = [None, None];
                    keys[side] = Some(key.clone());
                    keys[1 - side] = Some(other_key);
                    Some(Fit {
                        keys,
                        binds: binds.clone().into_iter().chain(more).collect(),
                    })
                });
                both.or_else(|| {
                    let (key, binds) = fits.into_iter().next()?;
                    let mut keys = [None, None];
                    keys[side] = Some(key);
                    Some(Fit { keys, binds })
                })
            }
            (None, None) => None,
        }
    }

    /// True when the bindings of an old fit and of a new fit agree on each hole of the two
    /// closures.
    fn agree(&self, old: &Binds, new: &Binds) -> bool {
        self.patterns[0]
            .holes()
            .intersection(self.patterns[1].holes())
            .all(|name| old.get(name).is_none_or(|text| new.get(name).is_none_or(|other| other == text)))
    }

    /// [R106.17-1] The sites of the pair (`edits`: the index of each node and its edit): the
    /// nodes that fit at one key of a side are one site; a node of the old side and a node of
    /// the new side with no shared key are one site when their items are one item and their
    /// bindings agree (in the order of the nodes).
    fn sites(&self, versions: &Versions<'_>, edits: &[(usize, &Edit)]) -> Placed {
        let fits: Vec<(usize, Fit)> = edits
            .iter()
            .filter_map(|(index, edit)| self.node_fit(versions, edit).map(|fit| (*index, fit)))
            .collect();
        let mut sites: Vec<(BTreeSet<usize>, [BTreeSet<Key>; 2], Binds)> = Vec::new();
        for (index, fit) in fits {
            let shared = sites
                .iter()
                .position(|(_, keys, _)| (0..2).any(|side| fit.keys[side].as_ref().is_some_and(|key| keys[side].contains(key))));
            let paired = || {
                sites.iter().position(|(_, keys, binds)| {
                    let side = usize::from(fit.keys[0].is_none());
                    let other = 1 - side;
                    fit.keys[other].is_none()
                        && keys[side].is_empty()
                        && keys[other].iter().all(|key| fit.keys[side].as_ref().is_some_and(|own| own.0 == key.0))
                        && if side == 0 {
                            self.agree(&fit.binds, binds)
                        } else {
                            self.agree(binds, &fit.binds)
                        }
                })
            };
            let at = shared.or_else(paired);
            let Some(at) = at else {
                let keys = fit.keys.clone().map(|key| key.into_iter().collect());
                sites.push((BTreeSet::from([index]), keys, fit.binds));
                continue;
            };
            let (nodes, keys, binds) = &mut sites[at];
            nodes.insert(index);
            keys.iter_mut().zip(fit.keys).for_each(|(known, key)| known.extend(key));
            binds.extend(fit.binds);
        }
        // A site has code on the two sides: a fit of one side alone is no site.
        let (sites, notes): (Vec<BTreeSet<usize>>, Vec<String>) = sites
            .into_iter()
            .filter(|(_, keys, _)| keys.iter().all(|side| !side.is_empty()))
            .map(|(nodes, _, binds)| (nodes, Self::context_note(&binds)))
            .unzip();
        let found = |index: &usize| edits.iter().find(|(known, _)| known == index).map(|(_, edit)| *edit);
        let places = sites
            .iter()
            .zip(&notes)
            .filter_map(|(site, note)| {
                let edit = site
                    .iter()
                    .filter_map(found)
                    .find(|edit| edit.before.is_some())
                    .or_else(|| site.iter().find_map(found))?;
                let side = usize::from(edit.before.is_none());
                Some(place(versions.trees[side], side, [&edit.before, &edit.after][side].as_ref()?) + note)
            })
            .collect();
        let (sites, places, wrong) = self.expanded_sites(versions, edits, sites, places);
        let miss = wrong.or_else(|| sites.is_empty().then(|| self.miss(versions, edits)));
        Placed {
            name: self.name.clone(),
            sites,
            places,
            miss,
        }
    }
}

/// The anchor and each anchor that holds it, the lowest first (no anchor of the item itself).
fn prefixes(anchor: &Anchor) -> impl Iterator<Item = Anchor> + '_ {
    (1..=anchor.path.len()).rev().map(|length| Anchor {
        item: anchor.item.clone(),
        path: anchor.path[..length].to_vec(),
    })
}

/// The path of a type text: no reference, no `mut`, no lifetime, no `dyn` or `impl`, and no
/// generic arguments (`&'a mut after::shop::Cart<T>` is `after::shop::Cart`).
fn type_path(text: &str) -> String {
    let words: Vec<&str> = text
        .split_whitespace()
        .flat_map(|word| word.split('&'))
        .filter(|word| !word.is_empty() && !word.starts_with('\'') && !matches!(*word, "mut" | "dyn" | "impl"))
        .collect();
    // The token text of a signature has spaces around `::`.
    let joined = words.join(" ").replace(" ::", "::").replace(":: ", "::");
    joined.split('<').next().unwrap_or_default().trim().to_string()
}

/// The type text of the parameter `name` in the signature of a function (`fn f(a: u32, mut b:
/// Cart)`), if the signature has one.
fn param_type(signature: &str, name: &str) -> Option<String> {
    let (_, rest) = signature.split_once('(')?;
    let mut depth = 0usize;
    let end = rest.char_indices().find_map(|(at, character)| {
        match character {
            '(' | '<' | '[' => depth += 1,
            ')' | '>' | ']' if depth == 0 => return Some(at),
            ')' | '>' | ']' => depth -= 1,
            _ => {}
        }
        None
    })?;
    let params = &rest[..end];
    let mut level = 0usize;
    let parts: Vec<&str> = params
        .split(|character: char| {
            match character {
                '(' | '<' | '[' => level += 1,
                ')' | '>' | ']' if level > 0 => level -= 1,
                _ => {}
            }
            character == ',' && level == 0
        })
        .collect();
    parts.iter().find_map(|part| {
        let (pattern, ty) = part.split_once(':')?;
        (Pattern::param_name(pattern.trim()).as_deref() == Some(name)).then(|| ty.trim().to_string())
    })
}

/// The anchor of the node of a key of `anchor` (the node itself or a node that holds it; for a
/// run of statements, the block of the run).
fn holder(anchor: &Anchor, key: &Key) -> Anchor {
    let own = key.1.split('#').next().unwrap_or_default();
    let length = (0..=anchor.path.len())
        .rev()
        .find(|length| {
            Anchor {
                item: anchor.item.clone(),
                path: anchor.path[..*length].to_vec(),
            }
            .to_string()
                == own
        })
        .unwrap_or(anchor.path.len());
    Anchor {
        item: anchor.item.clone(),
        path: anchor.path[..length].to_vec(),
    }
}

/// The place of a node in an output: its item, its file, and its line (`-` for the old tree).
fn place(tree: &Workspace, side: usize, anchor: &Anchor) -> String {
    let line = semilla_syntax::resolve_node(tree, anchor).map_or(0, |node| node.start.0);
    let file = tree.items.get(&anchor.item).map_or("", |item| item.file.as_str());
    format!("`{}` ({file}:{}{line})", anchor.item, if side == 0 { "-" } else { "" })
}

/// [R110.1-1] The result of the syntax fit of one pair of code: its name (the intent file and
/// the function), its sites (the indices of their nodes in `edits` of the step) with the place
/// of each site, and the cause of a statement with no site (`false: …` or `not placed: …`).
#[derive(Clone, Debug, Default)]
pub(crate) struct Placed {
    pub(crate) name: (String, String),
    pub(crate) sites: Vec<BTreeSet<usize>>,
    pub(crate) places: Vec<String>,
    pub(crate) miss: Option<String>,
}

/// [R106.17-1] [R110.1-1] The sites of the pairs of code of the intent files by their syntax
/// (pass A), and the result of each statement: each site is a set of the indices of its nodes in
/// `edits` of the step. A node is in the site of the first statement that fits it.
pub(super) fn sites(
    files: &[IntentFile],
    trees: [&Workspace; 2],
    edits: &[Edit],
    indices: &[usize],
    expanded: Option<&crate::macros::Outcome>,
) -> Vec<Placed> {
    let versions = Versions {
        expanded,
        ..Versions::new(trees)
    };
    // Each node of a site, with the order, the scope, and the function of its statement.
    let mut taken: BTreeMap<usize, Owner> = BTreeMap::new();
    let mut clashes: Vec<(usize, String)> = Vec::new();
    // A statement with a scope fits before a statement with no scope: the narrower scope owns
    // its sites, as in the compiled check.
    let mut pairs: Vec<(usize, Result<Pair, Placed>)> = Pair::of_files(files, &versions.resolver).into_iter().enumerate().collect();
    pairs.sort_by_key(|(at, pair)| (pair.as_ref().is_ok_and(|pair| pair.scope.is_none()), *at));
    let all: Vec<(usize, &Edit)> = indices.iter().map(|index| (*index, &edits[*index])).collect();
    let mut found: Vec<(usize, Placed)> = pairs
        .into_iter()
        .map(|(at, pair)| {
            let pair = match pair {
                Ok(pair) => pair,
                Err(placed) => return (at, placed),
            };
            // [R106.2-4] Two statements with the same scope at one site: an error of the two.
            let clash = pair.sites(&versions, &all).sites.iter().flatten().find_map(|node| {
                let (other, scope, function) = taken.get(node)?;
                (*scope == pair.scope).then(|| {
                    (
                        *other,
                        function.clone(),
                        place_of(trees, edits[*node].before.as_ref(), edits[*node].after.as_ref()),
                    )
                })
            });
            if let Some((other, function, place)) = clash {
                let text = format!(
                    "false: the site {place} is a site of `fn {function}` and `fn {}`, with the same scope: one place has one statement (R106.2-4)",
                    pair.name.1
                );
                clashes.push((other, text.clone()));
                return (
                    at,
                    Placed {
                        name: pair.name.clone(),
                        miss: Some(text),
                        ..Placed::default()
                    },
                );
            }
            let open: Vec<(usize, &Edit)> = all.iter().filter(|(index, _)| !taken.contains_key(index)).copied().collect();
            let placed = pair.sites(&versions, &open);
            taken.extend(
                placed
                    .sites
                    .iter()
                    .flatten()
                    .map(|node| (*node, (at, pair.scope.clone(), pair.name.1.clone()))),
            );
            (at, placed)
        })
        .collect();
    found
        .iter_mut()
        .filter_map(|(at, placed)| Some((clashes.iter().find(|(other, _)| other == at)?, placed)))
        .for_each(|((_, text), placed)| {
            placed.sites.clear();
            placed.places.clear();
            placed.miss = Some(text.clone());
        });
    found.sort_by_key(|(at, _)| *at);
    found.into_iter().map(|(_, placed)| placed).collect()
}

/// The statement of a node of a site: its order, its scope, and its function.
type Owner = (usize, Option<[Option<String>; 2]>, String);

/// The place of a node of an edit in an output: the old place, else the new place.
fn place_of(trees: [&Workspace; 2], old: Option<&Anchor>, new: Option<&Anchor>) -> String {
    match (old, new) {
        (Some(anchor), _) => place(trees[0], 0, anchor),
        (None, Some(anchor)) => place(trees[1], 1, anchor),
        (None, None) => String::new(),
    }
}
