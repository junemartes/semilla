//! The derived facts (design 22.5).
//!
//! A fact is the difference in one part of a paired entity: the type of a field, a new member, a
//! parameter, the return type, a visibility, an attribute. The diff determines it, so the agent
//! writes no claim. The mechanism is generic: each edit of an entity part that no claim explains
//! becomes (a part of) one fact. A body edit is never a fact.

use std::collections::BTreeMap;

use semilla_core::{Anchor, Category, Fact, SiteGroup, Step};
use semilla_syntax::rs::{AstNode, ast};
use semilla_syntax::tt::{Delimiter, TokenStream, TokenTree};
use semilla_syntax::{Edit, EditKind, ItemKind, Workspace};

use crate::checks::BodyIndex;
use crate::{BodyComparison, BodyStatus};

/// The facts of a step, and the fact that owns each edit.
pub struct Derived {
    pub facts: Vec<Fact>,
    /// The index of the fact that owns each edit, or `None`.
    pub fact_of: Vec<Option<usize>>,
    /// The items whose changed MIR a fact explains (design 22.6, F5). They are not indirect
    /// changes.
    pub attributed: std::collections::BTreeSet<String>,
}

/// The key of a fact: the entity anchor and the part.
type Key = (String, String);

/// The inputs of [`derive`].
pub struct DeriveInput<'a> {
    pub step: &'a Step,
    pub edits: &'a [Edit],
    /// The claim that explains each edit, or `None`.
    pub owners: &'a [Option<usize>],
    pub before: &'a Workspace,
    pub after: &'a Workspace,
    pub bodies: &'a [BodyComparison],
    pub body_index: &'a BodyIndex,
    pub callees: Option<&'a BTreeMap<String, crate::ItemFacts>>,
    pub renames: &'a semilla_syntax::Renames,
    pub syntax_sites: bool,
}

/// Derives the facts from the edits that no claim explains.
///
/// # Panics
/// Does not panic: each key of a site is in the part map before the site.
#[must_use]
pub fn derive(input: &DeriveInput<'_>) -> Derived {
    let DeriveInput {
        step,
        edits,
        owners,
        before,
        after,
        bodies,
        body_index,
        callees,
        renames,
        syntax_sites,
    } = *input;
    let mut keys: Vec<Key> = Vec::new();
    let mut parts: BTreeMap<Key, (Anchor, Vec<usize>, Vec<String>)> = BTreeMap::new();
    let mut fact_key: Vec<Option<Key>> = vec![None; edits.len()];
    let mut add = |key: Key, anchor: Anchor, index: usize, description: String, keys: &mut Vec<Key>| {
        let entry = parts.entry(key.clone()).or_insert_with(|| {
            keys.push(key.clone());
            (anchor, Vec::new(), Vec::new())
        });
        entry.1.push(index);
        if !description.is_empty() && !entry.2.contains(&description) {
            entry.2.push(description);
        }
    };
    let free: Vec<usize> = (0..edits.len()).filter(|&i| owners[i].is_none()).collect();

    // 1. The member items that are new or removed (fields and variants), and the trait impls.
    for &index in &free {
        let edit = &edits[index];
        let added = edit.kind == EditKind::ItemAdded;
        if !added && edit.kind != EditKind::ItemRemoved {
            continue;
        }
        let (Some(anchor), ws) = (if added {
            (edit.after.as_ref(), after)
        } else {
            (edit.before.as_ref(), before)
        }) else {
            continue;
        };
        let Some(item) = ws.items.get(&anchor.item) else { continue };
        let verb = if added { "added" } else { "removed" };
        match item.kind {
            ItemKind::Field | ItemKind::Variant => {
                let owner = owner_of(&item.path);
                // A member of a type that the same step adds or removes belongs to the fact
                // "added `T`" or "removed `T`" (trial 4, D6). It gets no fact of its own. The
                // type is the owner, or the owner of the variant for a field of a variant.
                let same_change = |path: &str| {
                    free.iter()
                        .any(|&other| other != index && edits[other].kind == edit.kind && edits[other].item() == Some(path))
                };
                let variant_owner = ws
                    .items
                    .get(&owner)
                    .filter(|parent| parent.kind == ItemKind::Variant)
                    .map(|parent| owner_of(&parent.path));
                if same_change(&owner) && variant_owner.is_none() || variant_owner.as_deref().is_some_and(same_change) {
                    continue;
                }
                // A tuple field of a new or removed variant belongs to the variant fact.
                if let Some(tuple) = tuple_owner(&item.path, item.kind).filter(|tuple| !same_change(tuple)) {
                    let key = (tuple.clone(), "tuple fields".to_string());
                    fact_key[index] = Some(key.clone());
                    add(
                        key,
                        Anchor::item(&tuple),
                        index,
                        tuple_description(&tuple, before, after, renames),
                        &mut keys,
                    );
                    continue;
                }
                // A field of a new or removed variant belongs to the variant fact.
                let parent_edit = free
                    .iter()
                    .find(|&&other| other != index && edits[other].kind == edit.kind && edits[other].item() == Some(owner.as_str()));
                let target = if parent_edit.is_some() { owner.clone() } else { item.path.clone() };
                let key = (target.clone(), format!("member {verb}"));
                fact_key[index] = Some(key.clone());
                let what = if item.kind == ItemKind::Variant { "variant" } else { "field" };
                // The signature of a tuple variant has no field types: add them.
                let fields = tuple_fields(&item.path, ws);
                let signature = if item.kind == ItemKind::Variant && fields != "()" {
                    format!("{}{fields}", item.path.rsplit("::").next().unwrap_or(&item.path))
                } else {
                    item.signature.clone()
                };
                let description = if parent_edit.is_some() {
                    String::new()
                } else {
                    format!("{what} `{}` {verb}: `{signature}`", item.path)
                };
                add(key, Anchor::item(&target), index, description, &mut keys);
            }
            ItemKind::Impl if item.path.contains(" as ") => {
                let key = (item.path.clone(), format!("trait impl {verb}"));
                fact_key[index] = Some(key.clone());
                let name = trait_impl_name(item);
                add(
                    key,
                    Anchor::item(&item.path),
                    index,
                    format!("trait impl `{name}` {verb}{}", crate::impl_members_text(item)),
                    &mut keys,
                );
            }
            _ => {}
        }
    }
    // The methods of a new or removed trait impl belong to the impl fact.
    for &index in &free {
        let edit = &edits[index];
        if fact_key[index].is_some() || !matches!(edit.kind, EditKind::ItemAdded | EditKind::ItemRemoved) {
            continue;
        }
        let Some(path) = edit.item() else { continue };
        let impl_key = keys.iter().find(|(entity, part)| {
            part.starts_with("trait impl")
                && edit.kind
                    == if part.ends_with("added") {
                        EditKind::ItemAdded
                    } else {
                        EditKind::ItemRemoved
                    }
                && entity.split_once("::impl ").is_some_and(|(module, owner)| {
                    path.strip_prefix(&format!("{module}::{owner}::"))
                        .is_some_and(|rest| !rest.contains("::"))
                })
        });
        if let Some(key) = impl_key.cloned() {
            fact_key[index] = Some(key.clone());
            let anchor = Anchor::item(&key.0);
            add(key, anchor, index, String::new(), &mut keys);
        }
    }

    // 2. The parts of paired entities.
    // The visibility facts that change the public API.
    let mut api_keys: std::collections::BTreeSet<Key> = std::collections::BTreeSet::new();
    for &index in &free {
        if fact_key[index].is_some() {
            continue;
        }
        let edit = &edits[index];
        let Some(anchor) = edit.anchor().cloned() else { continue };
        let item = after.items.get(&anchor.item).or_else(|| before.items.get(&anchor.item));
        // The display text of a side: the source text (design 39.2), else the compare text.
        let shown = |source: &Option<String>, text: &Option<String>| source.clone().or_else(|| text.clone());
        let (shown_before, shown_after) = (shown(&edit.source_before, &edit.text_before), shown(&edit.source_after, &edit.text_after));
        let old_new = || crate::edits::sides_text(shown_before.as_deref().unwrap_or(""), shown_after.as_deref().unwrap_or(""));
        let found: Option<(Key, String)> = match edit.kind {
            // The bounds with an equal set of predicates (batch 6b, part 3): one fact for the
            // item. The edit of the parameter list and the edit of the `where` clause of a
            // function have the same key.
            EditKind::Signature if bounds_form(edit, before, after).is_some() => bounds_form(edit, before, after).map(|form| {
                (
                    (anchor.item.clone(), crate::bounds::PART.to_string()),
                    format!("bounds of `{}`: {form}", anchor.item),
                )
            }),
            EditKind::Visibility => {
                // An empty visibility shows as `private` (batch 5x).
                let side = |text: &Option<String>| {
                    if text.as_deref().is_none_or(|text| text.trim().is_empty()) {
                        "private".to_string()
                    } else {
                        short(text.as_deref())
                    }
                };
                // A change of the public API is a fact to read (batch 5x, round 2).
                let api = crate::visibility_api_change(edit, before, after).map_or_default(|text| format!(" ({text})"));
                if !api.is_empty() {
                    api_keys.insert((anchor.item.clone(), "visibility".to_string()));
                }
                Some((
                    (anchor.item.clone(), "visibility".into()),
                    format!(
                        "visibility of `{}`: `{}` → `{}`{api}",
                        anchor.item,
                        side(&shown_before),
                        side(&shown_after)
                    ),
                ))
            }
            EditKind::Attrs => Some(((anchor.item.clone(), "attribute".into()), attribute_description(&anchor.item, edit))),
            EditKind::Members => members_fact(edit, &anchor, renames, &keys),
            EditKind::Signature => match edit.node_after.or(edit.node_before) {
                Some(part) => {
                    let name = match part {
                        "param" => "parameter",
                        "params" => "parameter order",
                        "ret" => "return type",
                        "generics" => "generics",
                        "where" => "where clause",
                        "qualifiers" => "qualifiers",
                        "text" => SOURCE_TEXT,
                        "body" if edit.node_before.is_none() => BODY_ADDED,
                        "body" => BODY_REMOVED,
                        _ => part,
                    };
                    // The net (batch 6a, A6): a changed text that no other fact shows.
                    let text = if part == "text" {
                        match &edit.attr_after {
                            // A part of an associated constant or type of an impl.
                            Some(label) => {
                                let side = |text: &Option<String>| text.as_deref().map(str::trim).filter(|text| !text.is_empty()).map(str::to_string);
                                let visibility = label.starts_with("visibility");
                                let change = match (side(&shown_before), side(&shown_after)) {
                                    (None, Some(new)) if !visibility => format!("added `{}`", semilla_syntax::tree::one_line(&new)),
                                    (Some(old), None) if !visibility => format!("removed `{}`", semilla_syntax::tree::one_line(&old)),
                                    (old, new) => format!(
                                        "`{}` → `{}`",
                                        old.unwrap_or_else(|| "private".into()),
                                        new.unwrap_or_else(|| "private".into())
                                    ),
                                };
                                format!("{label} in `{}`: {change}", anchor.item)
                            }
                            None => format!("changed source text with no other fact, in `{}`: {}", anchor.item, old_new()),
                        }
                    } else if part == "body" {
                        // A body on one side only (design 37.1). The text has the full body
                        // (design 54.7).
                        let body = edit.text_after.as_deref().or(edit.text_before.as_deref()).unwrap_or("");
                        let verb = if name == BODY_ADDED { "body added to" } else { "body removed from" };
                        format!("{verb} `{}`: `{}`", anchor.item, semilla_syntax::tree::full(body))
                    } else {
                        parameter_description(&anchor, name, edit)
                    };
                    // A part of an associated constant or type has the category of its
                    // change (design 36.2): the key is the member and the part.
                    match assoc_label(edit) {
                        Some((part, member)) => Some(((assoc_path(&anchor.item, member), part.to_string()), text)),
                        None => Some(((anchor.to_string(), name.to_string()), text)),
                    }
                }
                None => signature_part(edit).map(|part| {
                    let key = match tuple_owner(&anchor.item, item.map_or(ItemKind::Other, |i| i.kind)) {
                        Some(tuple) => (tuple, "tuple fields".to_string()),
                        None => (anchor.item.clone(), part.to_string()),
                    };
                    let text = match (part, const_parts(shown_before.as_deref()), const_parts(shown_after.as_deref())) {
                        ("value", Some((_, old)), Some((_, new))) => long_value_description(&anchor.item, &old, &new)
                            .unwrap_or_else(|| format!("value of `{}` changed: {old} → {new}", anchor.item)),
                        _ => format!("{part} of `{}`: {}", anchor.item, old_new()),
                    };
                    (key, text)
                }),
            },
            _ => None,
        };
        // Design 51, rule R4: no fact has two equal texts. The fact of a site of a rename
        // that the author did not change says what the old name gives after the step.
        let found = found.map(|(key, text)| match crate::edits::stale_site(renames, after, edit) {
            Some(stale) if text.contains(&old_new()) => (key, text.replace(&old_new(), &stale)),
            _ => (key, text),
        });
        if let Some((key, description)) = found {
            fact_key[index] = Some(key.clone());
            let anchor = if key.1 == "tuple fields" || key.1 == crate::bounds::PART {
                Anchor::item(&key.0)
            } else {
                anchor
            };
            let description = if key.1 == "tuple fields" {
                tuple_description(&key.0, before, after, renames)
            } else {
                description
            };
            add(key, anchor, index, description, &mut keys);
        }
    }

    // A removed and an added parameter of one function with the same type at the same position:
    // one fact "parameter `a` renamed to `b`". The body proof gives the class.
    merge_parameter_renames(edits, before, after, renames, &mut keys, &mut parts, &mut fact_key);

    // 3. The forced edits at other sites (design 22.6, F1 and F2). A site must have exactly the
    //    forced edit (F6). A call site needs the MIR callee list as the evidence that it calls the
    //    changed function; without it, the site stays uncovered.
    let mut sites: BTreeMap<Key, Vec<(String, Anchor)>> = BTreeMap::new();
    let mut side_effects: BTreeMap<Key, Vec<String>> = BTreeMap::new();
    // Phase 1 has no MIR callee list. In the new protocol (`syntax_sites`), the syntax call graph
    // groups the call sites under their fact for the display. The class stays pending, and phase 2 uses the MIR list.
    let syntax_calls: BTreeMap<String, std::collections::BTreeSet<String>> = if syntax_sites && callees.is_none() && !body_index.available {
        let graph = semilla_syntax::graph::workspace_graph(after, &BTreeMap::new(), &BTreeMap::new());
        let mut calls: BTreeMap<String, std::collections::BTreeSet<String>> = BTreeMap::new();
        for edge in graph.edges.iter().filter(|e| e.kind == semilla_core::view::GraphEdgeKind::Call) {
            calls.entry(edge.from.clone()).or_default().insert(edge.to.clone());
        }
        calls
    } else {
        BTreeMap::new()
    };
    for &index in &free {
        if fact_key[index].is_some() {
            continue;
        }
        let edit = &edits[index];
        let (Some(old_anchor), Some(new_anchor)) = (&edit.before, &edit.after) else {
            continue;
        };
        if !matches!(edit.kind, EditKind::Replaced | EditKind::Modified) {
            continue;
        }
        let old_text = renames.apply(&old_anchor.item, edit.text_before.as_deref().unwrap_or(""));
        let new_text = edit.text_after.clone().unwrap_or_default();
        let found = match (edit.node_before, edit.node_after) {
            (Some("call" | "method_call"), Some("call" | "method_call")) => call_site(&old_text, &new_text, &keys, &parts, edits, before, after)
                .filter(|(key, _, _)| {
                    // The evidence: the MIR of the site calls the changed function.
                    // A call to another crate of the workspace is in the external calls (D4).
                    let function = key.0.split('/').next().unwrap_or("");
                    callees
                        .and_then(|map| map.get(&new_anchor.item))
                        .is_some_and(|facts| facts.callees.iter().chain(&facts.externals).any(|c| c == function))
                        || syntax_calls.get(&new_anchor.item).is_some_and(|calls| calls.contains(function))
                }),
            (Some("struct"), Some("struct")) => literal_site(&old_text, &new_text, &keys, after, before),
            (Some("pattern"), Some("pattern")) => pattern_site(&old_text, &new_text, &keys).map(|(key, label)| (key, label, None)),
            _ => None,
        };
        if let Some((key, label, effect)) = found {
            fact_key[index] = Some(key.clone());
            parts.get_mut(&key).unwrap().1.push(index);
            sites.entry(key.clone()).or_default().push((label, new_anchor.clone()));
            if let Some(effect) = effect {
                side_effects.entry(key).or_default().push(format!("`{effect}` at `{new_anchor}`"));
            }
        }
    }

    // 4. The facts, in the order of their first edit, with the affected bodies (F5) and the class.
    // Since design 44, a changed body with symbol data gets its owners from the element rules and
    // the symbol links, not from F5 (a type fact owned each body that named its type).
    let changed: Vec<(String, String)> = bodies
        .iter()
        .filter(|b| !matches!(b.status, BodyStatus::Equal { .. }))
        .filter(|b| !(matches!(b.status, BodyStatus::Different { .. }) && b.elements.as_ref().is_some_and(|diff| !diff.no_symbols)))
        .map(|b| (b.name.clone(), body_index.item_of(b).unwrap_or_else(|| b.name.clone())))
        .collect();
    let mut attributed = std::collections::BTreeSet::new();
    let mut facts = Vec::new();
    let mut index_of: BTreeMap<Key, usize> = BTreeMap::new();
    for key in &keys {
        let (anchor, edit_indexes, descriptions) = &parts[key];
        let first = &edits[edit_indexes[0]];
        let mut spotlight_why = spotlight(
            &key.1,
            anchor,
            &edit_indexes.iter().map(|&i| &edits[i]).collect::<Vec<_>>(),
            before,
            after,
            body_index,
            callees,
        );
        if let Some(effects) = side_effects.get(key) {
            let text = format!("a removed argument with a possible side effect: {}", effects.join(", "));
            spotlight_why = Some(match spotlight_why {
                Some(why) => format!("{why}; {text}"),
                None => text,
            });
        }
        // The affected bodies: the changed bodies that use the entity.
        let mut affected: Vec<String> = changed
            .iter()
            .filter(|(_, item)| uses(key, item, after, before, callees))
            .map(|(_, item)| item.clone())
            .collect();
        affected.sort();
        affected.dedup();
        attributed.extend(affected.iter().cloned());
        let mut groups: Vec<SiteGroup> = Vec::new();
        for (label, site) in sites.get(key).into_iter().flatten() {
            match groups.iter_mut().find(|g| g.edit == *label) {
                Some(group) => group.sites.push(site.clone()),
                None => groups.push(SiteGroup {
                    edit: label.clone(),
                    sites: vec![site.clone()],
                }),
            }
        }
        groups.sort_by_key(|a| std::cmp::Reverse(a.sites.len()));
        // The bodies of the sites that the compare proves equal (for example after the inline
        // of the changed function). The fact names them, so that the list of the affected
        // bodies agrees with the list of the sites (trial 4, D14).
        let mut equal_sites: Vec<String> = groups
            .iter()
            .flat_map(|group| group.sites.iter().map(|site| site.item.clone()))
            .filter(|item| !affected.contains(item) && matches!(body_index.status(item), Some(crate::BodyStatus::Equal { .. })))
            .collect();
        equal_sites.sort();
        equal_sites.dedup();
        let place = anchor.to_string();
        // A declaration change and the code of a different crate (batch 6a, A1). An equal MIR
        // of the workspace proves nothing about a crate that Semilla does not compile. A new
        // or removed member changes the API of its owner type.
        let api_item = if key.1.starts_with("member ") {
            owner_of(&key.0)
        } else {
            anchor.item.clone()
        };
        let (_, declaration_note) = crate::declaration_api_change(&key.1, &api_item, before, after);
        // An associated constant or type, a trait impl, and a `derive` list (design 36.2).
        let declaration_note = match () {
            () if impl_member(first).is_some() || assoc_label(first).is_some() => {
                let name = key.0.rsplit("::").next().unwrap_or("");
                crate::assoc_api_note(&anchor.item, name, before, after)
            }
            () if key.1.starts_with("trait impl") => crate::impl_api_note(&anchor.item, before, after),
            () if key.1 == "attribute" && edit_indexes.iter().any(|&i| derive_changed(&edits[i])) => {
                crate::derive_api_note(&anchor.item, before, after)
            }
            () => declaration_note,
        };
        // A changed `must_use` or `deprecated` attribute changes the warnings of a different
        // crate that uses the item. The MIR of the workspace does not show this (batch 6a, A1).
        let warning_attribute = key.1 == "attribute"
            && (assoc_label(first).is_none() || declaration_note.is_some())
            && edit_indexes.iter().any(|&i| {
                changed_attributes(&edits[i])
                    .iter()
                    .any(|name| name == "must_use" || name == "deprecated")
            })
            && (crate::declaration_reach(before, &anchor.item) != crate::Reach::No
                || crate::declaration_reach(after, &anchor.item) != crate::Reach::No);
        index_of.insert(key.clone(), facts.len());
        facts.push(Fact {
            kind: None,
            state: None,
            template: None,
            cases: Vec::new(),
            source: Vec::new(),
            check: String::new(),
            nodes: Vec::new(),
            syntax_only: false,
            not_stated: false,
            order: None,
            comments: Vec::new(),
            positions: Vec::new(),
            build_code: None,
            build_code_change: false,
            causes: Vec::new(),
            reason_covers: 0,
            branches: None,
            through: BTreeMap::default(),
            test: false,
            unsafe_code: false,
            other_edits: 0,
            reason_key: None,
            reason_item: None,
            id: format!("f{}", facts.len() + 1),
            at: Some(anchor.clone()),
            file: first.file.clone(),
            part: key.1.clone(),
            description: {
                let text = if descriptions.is_empty() {
                    format!("{} of `{}`", key.1, key.0)
                } else {
                    descriptions.join("; ")
                };
                // The note shows for each bound change, and for each other declaration change
                // that no changed body makes a fact to read.
                match &declaration_note {
                    Some(note) => format!("{text} ({note})"),
                    _ if warning_attribute => format!("{text} (a different crate that uses the item can get a different warning)"),
                    _ => text,
                }
            },
            status: "derived".into(),
            // The category comes from the part of the declaration (design 35). The compare
            // result comes later, from the bodies of the fact.
            category: part_category(&key.1, descriptions, edit_indexes.iter().any(|&i| derive_changed(&edits[i]))),
            compare: crate::Compare::default(),
            affected,
            spotlight: spotlight_why.is_some(),
            spotlight_why,
            reason: step.reasons.get(&place).cloned(),
            sites: groups,
            // Design 54.7: the fact text has the full sides, so no content repeats them.
            content: None,
            equal_sites,
            note: None,
        });
    }
    let mut fact_of: Vec<Option<usize>> = fact_key.into_iter().map(|key| key.and_then(|key| index_of.get(&key).copied())).collect();
    // The file facts and the manifest facts (design 23).
    let unowned: Vec<usize> = free.iter().copied().filter(|&i| fact_of[i].is_none()).collect();
    let (file_facts, file_owner) = crate::files::file_facts(step, edits, &unowned, before, after);
    let offset = facts.len();
    for (index, first) in file_owner {
        fact_of[index] = Some(offset + first);
    }
    for mut fact in file_facts {
        fact.id = format!("f{}", facts.len() + 1);
        facts.push(fact);
    }
    Derived { facts, fact_of, attributed }
}

/// The fact text of changed tuple fields, with the types (D8): "the tuple fields of `E::A` changed:
/// `(u32)` → `(u64)`".
fn tuple_description(tuple: &str, before: &Workspace, after: &Workspace, renames: &semilla_syntax::Renames) -> String {
    // A renamed or moved type has a different path before the step (design 36.1).
    let old = renames
        .items
        .iter()
        .find(|(_, new)| new.as_str() == tuple)
        .map_or(tuple, |(old, _)| old.as_str());
    format!(
        "the tuple fields of `{tuple}` changed: `{}` → `{}`",
        tuple_fields(old, before),
        tuple_fields(tuple, after)
    )
}

/// The types of the tuple fields of a struct or a variant: `(u32, u64)`, or `()` for none.
fn tuple_fields(tuple: &str, ws: &Workspace) -> String {
    let mut found: Vec<(usize, String)> = ws
        .items
        .values()
        .filter(|item| item.kind == ItemKind::Field)
        .filter_map(|item| {
            let index = item.path.strip_prefix(tuple)?.strip_prefix('.')?.parse::<usize>().ok()?;
            Some((index, item.signature.clone()))
        })
        .collect();
    found.sort();
    format!("({})", found.into_iter().map(|(_, ty)| ty).collect::<Vec<_>>().join(", "))
}

/// The name and the type text of a parameter text `name : Type`.
fn param_parts(text: &str) -> Option<(&str, &str)> {
    let (name, ty) = text.split_once(':')?;
    Some((name.trim(), ty.trim()))
}

/// The doc test change of a doc edit (brief 5h, B1), or `None` for a change of the text only. A
/// doc comment with a code block is a test that `cargo test` runs: it is code, not a doc text.
pub(crate) fn doc_test_change(edit: &Edit) -> Option<semilla_syntax::doc::DocTestChange> {
    if edit.kind != EditKind::Docs {
        return None;
    }
    semilla_syntax::doc::doc_test_change(edit.text_before.as_deref().unwrap_or(""), edit.text_after.as_deref().unwrap_or(""))
}

/// The fact text and the content (a diff of the full doc lines) of a doc test change.
pub(crate) fn doc_test_fact(item: &str, edit: &Edit) -> Option<(String, String)> {
    let change = doc_test_change(edit)?;
    let attributes = if change.attributes.is_empty() {
        String::new()
    } else {
        format!(
            " (block attributes: {})",
            change.attributes.iter().map(|a| format!("`{a}`")).collect::<Vec<_>>().join(", ")
        )
    };
    let side = |text: &Option<String>| text.clone().filter(|text| !text.is_empty());
    let (old, new) = (side(&edit.text_before), side(&edit.text_after));
    Some((
        format!("doc test of `{item}` {}{attributes}", change.what),
        crate::files::content_change(old.as_deref(), new.as_deref(), None, None),
    ))
}

/// True if the edit is one side of a parameter rename (B5): a removed and an added parameter of
/// one function with the same type at the same position. A parameter name is a local in the MIR,
/// so the body proof covers its uses.
pub(crate) fn is_parameter_rename(edits: &[Edit], index: usize, before: &Workspace, after: &Workspace, renames: &semilla_syntax::Renames) -> bool {
    let is_param = |edit: &Edit| edit.kind == EditKind::Signature && edit.node_after.or(edit.node_before) == Some("param");
    let position = |ws: &Workspace, anchor: &Anchor| {
        let sig = ws.items.get(&anchor.item)?.sig.as_ref()?;
        let role = anchor.path.last()?.to_string();
        sig.children.iter().filter(|c| c.kind == "param").position(|c| c.role == role)
    };
    let side = |edit: &Edit| -> Option<(bool, Anchor, String, Option<usize>)> {
        match (&edit.text_before, &edit.text_after, &edit.before, &edit.after) {
            (Some(text), None, Some(anchor), _) => Some((false, anchor.clone(), param_parts(text)?.1.to_string(), position(before, anchor))),
            (None, Some(text), _, Some(anchor)) => Some((true, anchor.clone(), param_parts(text)?.1.to_string(), position(after, anchor))),
            _ => None,
        }
    };
    let edit = &edits[index];
    if !is_param(edit) {
        return false;
    }
    let Some((added, anchor, ty, at)) = side(edit) else { return false };
    // A function with a new name or a new module in the same step is the same function
    // (design 36.1): the compare uses the path after the step.
    let now = |added: bool, item: &str| {
        if added {
            item.to_string()
        } else {
            renames.items.get(item).cloned().unwrap_or_else(|| item.to_string())
        }
    };
    at.is_some()
        && edits.iter().enumerate().any(|(other, e)| {
            other != index
                && is_param(e)
                && side(e).is_some_and(|(a, o, t, p)| a != added && now(a, &o.item) == now(added, &anchor.item) && t == ty && p == at)
        })
}

/// Merges the facts of a removed and an added parameter into one rename fact, when the function,
/// the type, and the position are equal.
fn merge_parameter_renames(
    edits: &[Edit],
    before: &Workspace,
    after: &Workspace,
    renames: &semilla_syntax::Renames,
    keys: &mut Vec<Key>,
    parts: &mut BTreeMap<Key, (Anchor, Vec<usize>, Vec<String>)>,
    fact_key: &mut [Option<Key>],
) {
    let position = |ws: &Workspace, anchor: &Anchor| {
        let sig = ws.items.get(&anchor.item)?.sig.as_ref()?;
        let role = anchor.path.last()?.to_string();
        sig.children.iter().filter(|c| c.kind == "param").position(|c| c.role == role)
    };
    let single = |parts: &BTreeMap<Key, (Anchor, Vec<usize>, Vec<String>)>, key: &Key| {
        parts
            .get(key)
            .filter(|(_, indexes, _)| indexes.len() == 1)
            .map(|(anchor, indexes, _)| (anchor.clone(), indexes[0]))
    };
    let params: Vec<Key> = keys.iter().filter(|(_, part)| part == "parameter").cloned().collect();
    for removed in &params {
        let Some((old_anchor, old_index)) = single(parts, removed) else {
            continue;
        };
        let old_edit = &edits[old_index];
        let (Some(old_text), None) = (&old_edit.text_before, &old_edit.text_after) else {
            continue;
        };
        let Some((old_name, old_type)) = param_parts(old_text) else { continue };
        for added in &params {
            let Some((new_anchor, new_index)) = single(parts, added) else { continue };
            let new_edit = &edits[new_index];
            let (None, Some(new_text)) = (&new_edit.text_before, &new_edit.text_after) else {
                continue;
            };
            let Some((new_name, new_type)) = param_parts(new_text) else { continue };
            // A function with a new name or a new module in the same step is the same function
            // (design 36.1).
            if new_anchor.item != *renames.items.get(&old_anchor.item).unwrap_or(&old_anchor.item)
                || new_type != old_type
                || position(before, &old_anchor).is_none()
                || position(before, &old_anchor) != position(after, &new_anchor)
            {
                continue;
            }
            let key: Key = (old_anchor.to_string(), "parameter rename".to_string());
            let description = format!("parameter `{old_name}` of `{}` renamed to `{new_name}`: `{old_type}`", new_anchor.item);
            let at = keys.iter().position(|k| k == removed).unwrap_or(keys.len());
            keys.insert(at, key.clone());
            keys.retain(|k| k != removed && k != added);
            parts.remove(removed);
            parts.remove(added);
            parts.insert(key.clone(), (old_anchor.clone(), vec![old_index, new_index], vec![description]));
            fact_key[old_index] = Some(key.clone());
            fact_key[new_index] = Some(key);
            break;
        }
    }
}

/// True if a changed body uses the entity of a fact (F5). For a function part, the MIR callee
/// list is the evidence. For a type part, the body text names the type.
fn uses(key: &Key, item: &str, after: &Workspace, before: &Workspace, callees: Option<&BTreeMap<String, crate::ItemFacts>>) -> bool {
    let entity = key.0.split('/').next().unwrap_or(&key.0);
    // A visibility or an attribute does not explain a MIR change (the rule of 8.4): a body
    // that changes with them stays an indirect-change error.
    if matches!(key.1.as_str(), "visibility" | "attribute") {
        return false;
    }
    if item == entity {
        return true;
    }
    // The body of an associated constant: `m::<impl m::Op>::DEFAULT` for `m::Op::DEFAULT`.
    if !after.items.contains_key(entity)
        && !before.items.contains_key(entity)
        && let Some((owner, member)) = entity.rsplit_once("::")
    {
        let ty = owner
            .rsplit("::")
            .next()
            .unwrap_or(owner)
            .trim_start_matches('<')
            .split(['<', ' '])
            .next()
            .unwrap_or("");
        if !ty.is_empty() && item.contains('<') && item.ends_with(&format!(">::{member}")) && crate::hints::words(item).contains(&ty) {
            return true;
        }
    }
    let function = after
        .items
        .get(entity)
        .or_else(|| before.items.get(entity))
        .is_some_and(|it| it.kind == ItemKind::Fn);
    if function {
        return callees
            .and_then(|map| map.get(item))
            .is_some_and(|facts| facts.callees.iter().chain(&facts.externals).any(|c| c == entity));
    }
    // The type that the fact changes: the owner of a member, or the item itself.
    let owner = if after
        .items
        .get(entity)
        .or_else(|| before.items.get(entity))
        .is_some_and(|it| matches!(it.kind, ItemKind::Field | ItemKind::Variant))
    {
        owner_of(entity)
    } else {
        entity.to_string()
    };
    let name = owner.rsplit("::").next().unwrap_or(&owner);
    let name = name.split('#').next().unwrap_or(name);
    // A body of the type itself (the constructor of a variant: `shop::Error::Unknown`) uses it.
    if item
        .strip_prefix(owner.as_str())
        .is_some_and(|rest| rest.starts_with("::") || rest.starts_with('.'))
    {
        return true;
    }
    // A derived body of the type (`<shop::Account as Clone>::clone`) uses it (C1). For a field of
    // a variant, the type of the derived impl is the enum.
    let variant = after
        .items
        .get(&owner)
        .or_else(|| before.items.get(&owner))
        .is_some_and(|it| it.kind == ItemKind::Variant);
    let enum_path = variant.then(|| owner.rsplit_once("::").map(|(e, _)| e.to_string())).flatten();
    if let Some(inner) = item.strip_prefix('<').and_then(|rest| rest.split_once(" as ")) {
        let ty = inner.0.split('<').next().unwrap_or(inner.0);
        if ty == owner
            || ty.rsplit("::").next() == Some(name)
            || enum_path
                .as_deref()
                .is_some_and(|e| ty == e || ty.rsplit("::").next() == e.rsplit("::").next())
        {
            return true;
        }
    }
    // The MIR text depends on the layout or the discriminant values of the type (a constant of
    // the type, a cast of its discriminant), with no name of the type in the source (batch 5e).
    let facts = callees.and_then(|map| map.get(item));
    if facts.is_some_and(|facts| facts.layouts.iter().any(|ty| *ty == owner || enum_path.as_deref() == Some(ty.as_str()))) {
        return true;
    }
    let text = after
        .items
        .get(item)
        .or_else(|| before.items.get(item))
        .map_or_default(|it| it.text.clone());
    crate::hints::words(&text).contains(&name)
}

/// The arguments of a call text, and the callee (the path, or the receiver and the method).
fn call_parts(text: &str) -> Option<(String, String, Vec<ast::Expr>)> {
    use ast::HasArgList;
    match semilla_syntax::rs::parse_expr(text)? {
        ast::Expr::CallExpr(call) => {
            let callee = tokens(&call.expr()?);
            let name = callee.rsplit(' ').next().unwrap_or(&callee).to_string();
            Some((callee, name, call.arg_list()?.args().collect()))
        }
        ast::Expr::MethodCallExpr(call) => {
            let method = call.name_ref()?.text().to_string();
            Some((
                format!("{} . {method}", tokens(&call.receiver()?)),
                method,
                call.arg_list()?.args().collect(),
            ))
        }
        _ => None,
    }
}

fn tokens(value: &impl AstNode) -> String {
    semilla_syntax::rs::compare(value)
}

/// A plain path or a literal: an argument that has no side effect.
fn plain(expr: &ast::Expr) -> bool {
    match expr {
        ast::Expr::PathExpr(_) | ast::Expr::Literal(_) => true,
        ast::Expr::RefExpr(reference) => reference.expr().is_some_and(|inner| plain(&inner)),
        ast::Expr::ParenExpr(paren) => paren.expr().is_some_and(|inner| plain(&inner)),
        _ => false,
    }
}

/// The last name of a path: `Account` for `shop::Account`.
fn last_name(path: &ast::Path) -> Option<String> {
    Some(path.segment()?.name_ref()?.text().to_string())
}

/// A call site of a parameter fact (F1): the same callee, and one argument more (or less) at the
/// position of the parameter. Returns the fact key, the label, and a removed argument with a
/// possible side effect.
fn call_site(
    old: &str,
    new: &str,
    keys: &[Key],
    parts: &BTreeMap<Key, (Anchor, Vec<usize>, Vec<String>)>,
    edits: &[Edit],
    before: &Workspace,
    after: &Workspace,
) -> Option<(Key, String, Option<String>)> {
    let (old_callee, name, old_args) = call_parts(old)?;
    let (new_callee, _, new_args) = call_parts(new)?;
    if old_callee != new_callee {
        return None;
    }
    let (added, longer, shorter) = match new_args.len().checked_sub(old_args.len()) {
        Some(1) => (true, &new_args, &old_args),
        _ if old_args.len() == new_args.len() + 1 => (false, &old_args, &new_args),
        _ => return None,
    };
    for key in keys.iter().filter(|(_, part)| part == "parameter") {
        let (anchor, indexes, _) = &parts[key];
        let edit = &edits[indexes[0]];
        if added != edit.text_before.is_none() || edit.text_before.is_some() == edit.text_after.is_some() {
            continue;
        }
        let function = &anchor.item;
        let last = function.rsplit("::").next().unwrap_or(function);
        if last.split('#').next() != Some(name.as_str()) {
            continue;
        }
        let ws = if added { after } else { before };
        let Some(sig) = ws.items.get(function).and_then(|item| item.sig.as_ref()) else {
            continue;
        };
        let params: Vec<&String> = sig.children.iter().filter(|c| c.kind == "param").map(|c| &c.role).collect();
        let role = anchor.path.last().map_or_default(std::string::ToString::to_string);
        let Some(mut position) = params.iter().position(|p| **p == role) else {
            continue;
        };
        // A method call has the receiver outside the arguments.
        if params.first().is_some_and(|p| *p == "param[self]") && old_callee.contains(" . ") {
            position = position.checked_sub(1)?;
        }
        if position >= longer.len() {
            continue;
        }
        let mut rest = longer.clone();
        let moved = rest.remove(position);
        if rest.iter().map(tokens).ne(shorter.iter().map(tokens)) {
            continue;
        }
        let text = tokens(&moved);
        let label = if added {
            format!("add the argument `{text}`")
        } else {
            format!("drop the argument `{text}`")
        };
        let effect = (!added && !plain(&moved)).then(|| text.clone());
        return Some((key.clone(), label, effect));
    }
    None
}

/// The struct name of a member fact key (`shop::Account.created` gives `Account`), and the
/// field name.
fn member_names(key: &Key) -> Option<(String, String)> {
    let (owner, field) = key.0.rsplit_once('.')?;
    let name = owner.rsplit("::").next()?.split('#').next()?.to_string();
    Some((name, field.to_string()))
}

/// A struct literal site of a field fact (F2): the same path, and one field more (or less).
fn literal_site(old: &str, new: &str, keys: &[Key], after: &Workspace, before: &Workspace) -> Option<(Key, String, Option<String>)> {
    let (ast::Expr::RecordExpr(old), ast::Expr::RecordExpr(new)) = (semilla_syntax::rs::parse_expr(old)?, semilla_syntax::rs::parse_expr(new)?)
    else {
        return None;
    };
    let (old_path, new_path) = (old.path()?, new.path()?);
    let (old, new) = (old.record_expr_field_list()?, new.record_expr_field_list()?);
    if tokens(&old_path) != tokens(&new_path) || old.dotdot_token().is_some() != new.dotdot_token().is_some() {
        return None;
    }
    let path_name = last_name(&old_path)?;
    let old_fields: Vec<ast::RecordExprField> = old.fields().collect();
    let new_fields: Vec<ast::RecordExprField> = new.fields().collect();
    let _ = (after, before);
    for key in keys.iter().filter(|(_, part)| part == "member added" || part == "member removed") {
        let Some((owner, field)) = member_names(key) else { continue };
        if path_name != owner && path_name != "Self" {
            continue;
        }
        let added = key.1 == "member added";
        let (longer, shorter) = if added { (&new_fields, &old_fields) } else { (&old_fields, &new_fields) };
        let member = |f: &ast::RecordExprField| f.field_name().map_or_default(|name| name.text().to_string());
        let Some(position) = longer.iter().position(|f| member(f) == field) else {
            continue;
        };
        if shorter.iter().any(|f| member(f) == field) {
            continue;
        }
        let rest: Vec<String> = longer
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != position)
            .map(|(_, f)| tokens(f))
            .collect();
        if rest != shorter.iter().map(tokens).collect::<Vec<_>>() {
            continue;
        }
        let value = &longer[position];
        let label = if added {
            format!("add the field `{}`", tokens(value))
        } else {
            format!("drop the field `{}`", tokens(value))
        };
        let effect = (!added && !value.expr().is_some_and(|expr| plain(&expr))).then(|| tokens(value));
        return Some((key.clone(), label, effect));
    }
    None
}

/// A struct pattern site of a field fact (F2): the pattern gets the field or `..` (a new field),
/// or drops the field (a removed field).
fn pattern_site(old: &str, new: &str, keys: &[Key]) -> Option<(Key, String)> {
    struct Fields {
        list: Vec<ast::RecordPatField>,
        rest: Option<ast::RestPat>,
    }
    let parse = |text: &str| semilla_syntax::rs::parse_pat(text);
    let (Some(ast::Pat::RecordPat(old)), Some(ast::Pat::RecordPat(new))) = (parse(old), parse(new)) else {
        return None;
    };
    let (old_path, new_path) = (old.path()?, new.path()?);
    if tokens(&old_path) != tokens(&new_path) {
        return None;
    }
    let path_name = last_name(&old_path)?;
    let read = |pat: &ast::RecordPat| {
        pat.record_pat_field_list().map(|list| Fields {
            list: list.fields().collect(),
            rest: list.rest_pat(),
        })
    };
    let (old, new) = (read(&old)?, read(&new)?);
    let member = |f: &ast::RecordPatField| f.field_name().map_or_default(|name| name.to_string());
    let fields = |pat: &Fields| pat.list.iter().map(tokens).collect::<Vec<_>>();
    let names = |pat: &Fields| pat.list.iter().map(member).collect::<Vec<_>>();
    for key in keys.iter().filter(|(_, part)| part == "member added" || part == "member removed") {
        let Some((owner, field)) = member_names(key) else { continue };
        if path_name != owner && path_name != "Self" {
            continue;
        }
        if key.1 == "member added" {
            // `..` added, and the fields are the same.
            // Design 50: the text of the site tells the exact change of the pattern.
            if old.rest.is_none() && new.rest.is_some() && fields(&old) == fields(&new) {
                return Some((key.clone(), "add `..` to the pattern".into()));
            }
            // The field added, and the rest is the same.
            if old.rest.is_some() == new.rest.is_some() && !names(&old).contains(&field) {
                let kept: Vec<String> = new.list.iter().filter(|f| member(f) != field).map(tokens).collect();
                if let Some(new_field) = new.list.iter().find(|f| member(f) == field).filter(|_| kept == fields(&old)) {
                    return Some((key.clone(), format!("add the field `{}` to the pattern", tokens(new_field))));
                }
            }
        } else if old.rest.is_some() == new.rest.is_some() && names(&old).contains(&field) && !names(&new).contains(&field) {
            let kept: Vec<String> = old.list.iter().filter(|f| member(f) != field).map(tokens).collect();
            if let Some(old_field) = old.list.iter().find(|f| member(f) == field).filter(|_| kept == fields(&new)) {
                return Some((key.clone(), format!("drop the field `{}` from the pattern", tokens(old_field))));
            }
        }
    }
    None
}

fn short(text: Option<&str>) -> String {
    text.map_or_default(semilla_syntax::tree::full)
}

/// The owner of a member: `shop::Account` for `shop::Account.balance`, `shop::Event` for
/// `shop::Event::Open`.
fn owner_of(path: &str) -> String {
    match path.rsplit_once('.') {
        Some((owner, field)) if !field.contains("::") => owner.to_string(),
        _ => path.rsplit_once("::").map_or_default(|(owner, _)| owner.to_string()),
    }
}

/// The owner of a tuple field (`shop::Pair.1` gives `shop::Pair`): a position without a name.
fn tuple_owner(path: &str, kind: ItemKind) -> Option<String> {
    if kind != ItemKind::Field {
        return None;
    }
    let (owner, field) = path.rsplit_once('.')?;
    field.chars().all(|c| c.is_ascii_digit()).then(|| owner.to_string())
}

/// The fact of a member list: the order of the members, or a part of a member fact (a new or a
/// removed member changes the list). A tuple owner has one coarse fact.
fn members_fact(edit: &Edit, anchor: &Anchor, renames: &semilla_syntax::Renames, keys: &[Key]) -> Option<(Key, String)> {
    let kind = edit.attr_after.as_deref().or(edit.attr_before.as_deref()).unwrap_or("");
    if let Some((kind, name)) = impl_member(edit) {
        // An associated constant or type of an impl (design 36.2): one fact for each member.
        let path = assoc_path(&anchor.item, name);
        return Some(match (edit.source_before.as_deref(), edit.source_after.as_deref()) {
            (None, _) => ((path.clone(), "associated added".into()), format!("added `{path}`")),
            (_, None) => ((path.clone(), "associated removed".into()), format!("removed `{path}`")),
            // The compare texts decide the part; the display texts show it (design 39.2).
            (Some(old), Some(new)) if kind == "const" => match (
                const_parts(Some(old.to_string()).as_deref()),
                const_parts(Some(new.to_string()).as_deref()),
                const_parts(edit.text_before.as_deref()),
                const_parts(edit.text_after.as_deref()),
            ) {
                (Some((old_head, old_value)), Some((new_head, new_value)), Some((old_key, _)), Some((new_key, _)))
                    if old_key == new_key || old_head == new_head =>
                {
                    (
                        (path.clone(), "value".into()),
                        long_value_description(&path, &old_value, &new_value)
                            .unwrap_or_else(|| format!("value of `{path}` changed: {old_value} → {new_value}")),
                    )
                }
                (Some((old_head, _)), Some((new_head, _)), Some((_, old_key)), Some((_, new_key))) if old_key == new_key => (
                    (path.clone(), "type".into()),
                    format!("type of `{path}`: {}", crate::edits::sides_text(&old_head, &new_head)),
                ),
                _ => (
                    (path.clone(), "type and value".into()),
                    format!("type and value of `{path}`: {}", crate::edits::sides_text(old, new)),
                ),
            },
            (Some(old), Some(new)) => (
                (path.clone(), "type".into()),
                format!("associated type `{path}`: {}", crate::edits::sides_text(old, new)),
            ),
        });
    }
    if !matches!(kind, "struct" | "enum" | "variant") {
        // The member list of a trait or an impl repeats the methods, which are items with claims.
        return None;
    }
    let old: Vec<&str> = edit.text_before.as_deref().unwrap_or("").lines().collect();
    let new: Vec<&str> = edit.text_after.as_deref().unwrap_or("").lines().collect();
    if old.iter().chain(&new).all(|name| name.chars().all(|c| c.is_ascii_digit())) && kind != "enum" {
        return Some(((anchor.item.clone(), "tuple fields".into()), String::new()));
    }
    let separator = if kind == "enum" { "::" } else { "." };
    // A member with a new name in the same step is the same member (design 36.1): the order
    // compare uses the new name on the two sides.
    let rename_of = |name: &str| -> Option<&str> {
        let (_, to) = renames.items.iter().find(|(from, to)| {
            from.rsplit_once(separator).is_some_and(|(_, last)| last == name)
                && to
                    .rsplit_once(separator)
                    .is_some_and(|(owner, last)| owner == anchor.item && new.contains(&last))
        })?;
        to.rsplit_once(separator).map(|(_, last)| last)
    };
    let mapped: Vec<&str> = old
        .iter()
        .map(|name| if new.contains(name) { name } else { rename_of(name).unwrap_or(name) })
        .collect();
    let kept_old: Vec<&&str> = mapped.iter().filter(|name| new.contains(name)).collect();
    let kept_new: Vec<&&str> = new.iter().filter(|name| mapped.contains(name)).collect();
    if kept_old != kept_new {
        // The discriminant of a variant with no explicit value is its position.
        let values = if kind == "enum" {
            "; the discriminant values of the variants with no explicit value change"
        } else {
            ""
        };
        return Some((
            (anchor.item.clone(), "member order".into()),
            format!("member order of `{}`: `{}` → `{}`{values}", anchor.item, old.join(", "), new.join(", ")),
        ));
    }
    // The list changed only by new or removed members: the edit belongs to their facts.
    let changed = new
        .iter()
        .filter(|name| !mapped.contains(name))
        .map(|name| (format!("{}{separator}{name}", anchor.item), "member added"))
        .chain(
            mapped
                .iter()
                .filter(|name| !new.contains(name))
                .map(|name| (format!("{}{separator}{name}", anchor.item), "member removed")),
        );
    for (member, part) in changed {
        if let Some(key) = keys.iter().find(|(entity, p)| *entity == member && p == part) {
            return Some((key.clone(), String::new()));
        }
    }
    None
}

/// The kind (`const` or `type`) and the name of the member of an edit of one associated
/// constant or type of an impl (design 36.2). `None` for each other edit.
pub(crate) fn impl_member(edit: &Edit) -> Option<(&str, &str)> {
    if edit.kind != EditKind::Members || (edit.node_before != Some("member") && edit.node_after != Some("member")) {
        return None;
    }
    let mut words = edit.source_after.as_deref().or(edit.source_before.as_deref())?.split_whitespace();
    let kind = words.next().filter(|kind| matches!(*kind, "const" | "type"))?;
    // The source text has no space after the name: `const MAX: u8 = 1;`.
    let name = words.next()?;
    let end = name.find(|c: char| !(c.is_alphanumeric() || c == '_')).unwrap_or(name.len());
    (end > 0).then(|| (kind, &name[..end]))
}

/// The path of an associated item of an impl, in the form of a method path:
/// `m::impl Op` and `ALL` give `m::Op::ALL`.
pub(crate) fn assoc_path(impl_path: &str, name: &str) -> String {
    let last = semilla_syntax::split_path(impl_path).last().copied().unwrap_or(impl_path);
    let module = impl_path[..impl_path.len() - last.len()].trim_end_matches("::");
    let owner = last.strip_prefix("impl ").unwrap_or(last);
    let owner = match owner.rsplit_once('#') {
        Some((base, index)) if !index.is_empty() && index.chars().all(|c| c.is_ascii_digit()) => base,
        _ => owner,
    };
    format!("{module}::{owner}::{name}")
}

/// The label parts of an edit of the visibility or of the attributes of an associated
/// constant or type (`net::associated_edits`): the part name and the name of the member.
pub(crate) fn assoc_label(edit: &Edit) -> Option<(&'static str, &str)> {
    if edit.kind != EditKind::Signature || edit.node_after != Some("text") {
        return None;
    }
    let label = edit.attr_after.as_deref()?;
    let part = if label.starts_with("visibility of the associated ") {
        "visibility"
    } else if label.starts_with("attributes of the associated ") {
        "attribute"
    } else {
        return None;
    };
    Some((part, label.split('`').nth(1)?))
}

/// The part name of the net fact (batch 6a, A6): a changed source text that no other fact
/// shows. The class is `other`: Semilla does not know what the text changes.
pub(crate) const SOURCE_TEXT: &str = "source text";

/// The parts of a function that has a body on one side only (design 37.1).
pub(crate) const BODY_ADDED: &str = "body added";
pub(crate) const BODY_REMOVED: &str = "body removed";

/// For an edit of the generics, the bounds, or the `where` clause of a declaration: the text
/// of the change if the set of the predicates is equal and each other part of the declaration
/// is equal (batch 6b, part 3; the rule is in `bounds.rs`). `None` for each other edit. An
/// item with a new name in the same step has no such text.
pub(crate) fn bounds_form(edit: &Edit, before: &Workspace, after: &Workspace) -> Option<&'static str> {
    if !matches!(signature_part(edit), Some("generics" | "where clause")) {
        return None;
    }
    let path = &edit.anchor()?.item;
    crate::bounds::same_set(before.items.get(path)?, after.items.get(path)?, before, after)
}

/// The part of a signature edit that is a fact, or `None` for a change that needs a claim (a
/// const or static value, a `macro_rules!` body, a changed field kind of a struct or a variant).
#[must_use]
pub fn signature_part(edit: &Edit) -> Option<&'static str> {
    if edit.kind != EditKind::Signature {
        return None;
    }
    if let Some(part) = edit.node_after.or(edit.node_before) {
        return Some(match part {
            "param" => "parameter",
            "params" => "parameter order",
            "ret" => "return type",
            "generics" => "generics",
            "where" => "where clause",
            "qualifiers" => "qualifiers",
            "text" => SOURCE_TEXT,
            "body" if edit.node_before.is_none() => BODY_ADDED,
            "body" => BODY_REMOVED,
            _ => return None,
        });
    }
    let kind = edit.attr_after.as_deref().or(edit.attr_before.as_deref())?;
    match kind {
        "field" | "type" => Some("type"),
        "const" | "static" => {
            // The type, the value, or both (the value part of design 22.3, A6). The class of a value
            // fact comes from the MIR of the bodies that use the const.
            match (const_parts(edit.text_before.as_deref()), const_parts(edit.text_after.as_deref())) {
                (Some((old_head, old_value)), Some((new_head, new_value))) => match (old_head == new_head, old_value == new_value) {
                    (false, true) => Some("type"),
                    (true, false) => Some("value"),
                    (false, false) => Some("type and value"),
                    (true, true) => None,
                },
                _ => None,
            }
        }
        "variant" => {
            // Only the discriminant is a fact. A changed field kind is a change of the item kind.
            let head = |text: &Option<String>| text.as_deref().map(|t| t.split(" = ").next().unwrap_or(t).to_string());
            (head(&edit.text_before) == head(&edit.text_after)).then_some("discriminant")
        }
        "struct" => {
            // The generics and the bounds. A changed field kind (named, tuple, unit) is not a fact.
            let delimiter = |text: &Option<String>| text.as_deref().map(|t| (t.ends_with("{ }"), t.ends_with(';')));
            (delimiter(&edit.text_before) == delimiter(&edit.text_after)).then_some("generics")
        }
        "enum" | "trait" | "impl" => Some("generics"),
        _ => None,
    }
}

/// The head (`const X : T`) and the value of a const or static signature text.
pub(crate) fn const_parts(text: Option<&str>) -> Option<(String, String)> {
    // R68.2-2: the ` = ` of the value is at the top level. The ` = ` of an attribute
    // (`#[cfg(target_pointer_width = "32")]`) or of a string is in a group, so it is not the
    // value.
    let text = text?;
    let (mut depth, mut quote, mut escape) = (0i32, false, false);
    let mut at = None;
    for (index, c) in text.char_indices() {
        if quote {
            match (escape, c) {
                (true, _) => escape = false,
                (false, '\\') => escape = true,
                (false, '"') => quote = false,
                _ => {}
            }
            continue;
        }
        match c {
            '"' => quote = true,
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            '=' if depth == 0 && text[..index].ends_with(' ') && text[index + 1..].starts_with(' ') => {
                at = Some(index);
                break;
            }
            _ => {}
        }
    }
    let at = at?;
    let (head, value) = (&text[..at - 1], &text[at + 2..]);
    Some((head.to_string(), value.trim_end_matches(';').trim().to_string()))
}

/// The changed elements of two arrays of one length: the element form of the size rule
/// (R71.1-1; R68.6-3 before batch 11c). The rule is in `semilla_core::budget`.
pub(crate) use semilla_core::budget::array_change;

/// The text of a changed value that is long (batch 5y, C1): the two sides, cut to the changed
/// part, and the index of each changed element if the value is an array. `None` for a short
/// value: the full text of the two sides is the better output.
pub(crate) fn long_value_description(item: &str, old: &str, new: &str) -> Option<String> {
    if old.chars().count() <= 60 && new.chars().count() <= 60 {
        return None;
    }
    // Design 54.7: no cut. An array with a small count of changed elements shows each changed
    // element in full, with its index: an equal element is not a part of the difference. Each
    // other value shows the full text of its two sides.
    let place = match (array_elements(old), array_elements(new)) {
        (Some(a), Some(b)) if a.len() == b.len() => {
            let changed: Vec<usize> = (0..a.len()).filter(|index| a[*index] != b[*index]).collect();
            let indexes: Vec<String> = changed.iter().map(std::string::ToString::to_string).collect();
            let pairs: Vec<String> = changed.iter().map(|index| format!("`{}` → `{}`", a[*index], b[*index])).collect();
            match changed.len() {
                0 => String::new(),
                1 => {
                    return Some(format!(
                        "value of `{item}` changed at the index {} (of {} elements): {}",
                        indexes[0],
                        a.len(),
                        pairs[0]
                    ));
                }
                count if count <= 8 => {
                    return Some(format!(
                        "value of `{item}` changed at the indexes {} (of {} elements): {}",
                        indexes.join(", "),
                        a.len(),
                        pairs.join(", ")
                    ));
                }
                count => format!(" at {count} indexes, the first is {} (of {} elements)", indexes[0], a.len()),
            }
        }
        (Some(a), Some(b)) => format!(" ({} elements → {} elements)", a.len(), b.len()),
        _ => String::new(),
    };
    Some(format!("value of `{item}` changed{place}: `{old}` → `{new}`"))
}

use semilla_core::budget::array_elements;

/// True if an edit without a claim is (a part of) a fact. The hints and the claim suggestions skip
/// these edits.
#[must_use]
pub fn is_fact_edit(edit: &Edit) -> bool {
    let kind = edit.attr_after.as_deref().or(edit.attr_before.as_deref()).unwrap_or("");
    match edit.kind {
        EditKind::Signature => signature_part(edit).is_some(),
        EditKind::Members => matches!(kind, "struct" | "enum" | "variant") || impl_member(edit).is_some(),
        EditKind::ItemAdded | EditKind::ItemRemoved => matches!(kind, "field" | "variant"),
        EditKind::Visibility | EditKind::Attrs | EditKind::FileAdded | EditKind::FileRemoved | EditKind::FileChanged => true,
        _ => false,
    }
}

fn parameter_description(anchor: &Anchor, part: &str, edit: &Edit) -> String {
    // A side with no text is no side (batch 6a, A2): the text says "added" or "removed".
    let side = |text: &Option<String>| text.as_deref().map(str::trim).filter(|text| !text.is_empty()).map(str::to_string);
    // The display texts (design 39.2).
    let (before, after) = (
        edit.source_before.clone().or_else(|| edit.text_before.clone()),
        edit.source_after.clone().or_else(|| edit.text_after.clone()),
    );
    let what = match (side(&before), side(&after)) {
        (None, Some(new)) => format!("added: `{}`", semilla_syntax::tree::one_line(&new)),
        (Some(old), None) => format!("removed: `{}`", semilla_syntax::tree::one_line(&old)),
        (old, new) => list_change(&where_predicates(old.as_deref().unwrap_or("")), &{
            // A predicate with the same tokens on the two sides has one display text.
            let shown = where_predicates(new.as_deref().unwrap_or(""));
            let compare = |text: &Option<String>| where_predicates(text.as_deref().unwrap_or(""));
            align(
                &compare(&edit.text_before),
                &where_predicates(old.as_deref().unwrap_or("")),
                &compare(&edit.text_after),
                shown.clone(),
            )
            .unwrap_or(shown)
        })
        .filter(|_| part == "where clause")
        .unwrap_or_else(|| crate::edits::sides_text(old.as_deref().unwrap_or(""), new.as_deref().unwrap_or(""))),
    };
    format!("{part} of `{}` {what}", anchor.item)
}

/// The display texts of the new side of a list, where each entry with the same compare text as
/// an entry of the old side gets the display text of that old entry (design 39.2). `None` if the
/// lists of compare texts and of display texts do not have the same length.
fn align(old_compare: &[String], old_shown: &[String], new_compare: &[String], mut new_shown: Vec<String>) -> Option<Vec<String>> {
    if old_compare.len() != old_shown.len() || new_compare.len() != new_shown.len() {
        return None;
    }
    let mut used = vec![false; old_compare.len()];
    for (index, entry) in new_compare.iter().enumerate() {
        if let Some(at) = (0..old_compare.len()).find(|at| !used[*at] && old_compare[*at] == *entry) {
            used[at] = true;
            new_shown[index].clone_from(&old_shown[at]);
        }
    }
    Some(new_shown)
}

/// The predicates of a where clause text, one for each entry. An empty list if the text is
/// not a where clause.
fn where_predicates(text: &str) -> Vec<String> {
    let text = semilla_syntax::tree::one_line(text);
    let Some(rest) = text.trim().strip_prefix("where") else {
        return Vec::new();
    };
    let mut out = vec![String::new()];
    let mut depth = 0i32;
    let mut last = ' ';
    for ch in rest.chars() {
        match ch {
            '<' | '(' | '[' | '{' => depth += 1,
            '>' if last != '-' && last != '=' => depth -= 1,
            ')' | ']' | '}' => depth -= 1,
            ',' if depth == 0 => {
                out.push(String::new());
                last = ch;
                continue;
            }
            _ => {}
        }
        if !ch.is_whitespace() {
            last = ch;
        }
        out.last_mut().unwrap().push(ch);
    }
    out.into_iter()
        .map(|entry| entry.trim().to_string())
        .filter(|entry| !entry.is_empty())
        .collect()
}

/// The text of a change of a list (batch 6a, A2): "added `X`", "removed `Y`", and
/// "changed `A` → `B`". `None` if a list is empty or the lists are equal.
///
/// - The entries that only one side has are the change. The entries in the two sides do not show.
/// - The same count of removed entries and added entries makes pairs in the order of the text.
/// - A long entry shows cut. The cut of a pair keeps the part that differs.
fn list_change(old: &[String], new: &[String]) -> Option<String> {
    if old.is_empty() || new.is_empty() {
        return None;
    }
    let mut rest = new.to_vec();
    let mut removed = Vec::new();
    for entry in old {
        match rest.iter().position(|other| other == entry) {
            Some(at) => {
                rest.remove(at);
            }
            None => removed.push(entry.clone()),
        }
    }
    let added = rest;
    if added.is_empty() && removed.is_empty() {
        return None;
    }
    let mut parts = Vec::new();
    if added.len() == removed.len() {
        for (old, new) in removed.iter().zip(&added) {
            parts.push(format!("changed {}", crate::edits::sides_text(old, new)));
        }
    } else {
        // Design 54.7: each entry shows its full text.
        parts.extend(added.iter().map(|entry| format!("added `{}`", semilla_syntax::tree::one_line(entry))));
        parts.extend(removed.iter().map(|entry| format!("removed `{}`", semilla_syntax::tree::one_line(entry))));
    }
    Some(parts.join(", "))
}

/// Splits an attribute text into the attributes and keeps the text of each attribute. A `#`
/// or a `]` in a string literal is text.
fn attribute_texts(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let (mut depth, mut start) = (0i32, None);
    let mut index = 0;
    while index < chars.len() {
        match chars[index] {
            '"' => {
                index += 1;
                while index < chars.len() && chars[index] != '"' {
                    if chars[index] == '\\' {
                        index += 1;
                    }
                    index += 1;
                }
            }
            '#' if depth == 0 => {
                start.get_or_insert(index);
            }
            '[' => depth += 1,
            ']' => {
                depth -= 1;
                if depth == 0
                    && let Some(from) = start.take()
                {
                    let text: String = chars[from..=index.min(chars.len() - 1)].iter().collect();
                    out.push(semilla_syntax::tree::one_line(&text));
                }
            }
            _ => {}
        }
        index += 1;
    }
    out
}

/// One attribute, read from its tokens (design 55.1): the path, and the elements of its list.
struct Meta {
    path: String,
    /// The elements of `path(…)`, split at the commas of the list. `None` with no list.
    list: Option<Vec<Vec<TokenTree>>>,
}

/// Reads a path and an optional list in parentheses: `derive(Clone)`, `repr(u8)`, `inline`.
fn read_meta(trees: &[TokenTree]) -> Option<Meta> {
    let mut path = String::new();
    let mut at = 0;
    while let Some(tree) = trees.get(at) {
        match tree {
            TokenTree::Ident(word) => path.push_str(&word.to_string()),
            TokenTree::Punct(mark) if mark.as_char() == ':' => path.push(':'),
            _ => break,
        }
        at += 1;
    }
    let path = path.trim_start_matches("::").to_string();
    if path.is_empty() {
        return None;
    }
    let list = match trees.get(at) {
        Some(TokenTree::Group(group)) if group.delimiter() == Delimiter::Parenthesis => {
            let mut elements: Vec<Vec<TokenTree>> = vec![Vec::new()];
            for tree in group.stream() {
                match &tree {
                    TokenTree::Punct(mark) if mark.as_char() == ',' => elements.push(Vec::new()),
                    _ => elements.last_mut().unwrap().push(tree),
                }
            }
            elements.retain(|element| !element.is_empty());
            Some(elements)
        }
        _ => None,
    };
    Some(Meta { path, list })
}

/// Reads one attribute text (`#[…]` or `#![…]`). `None` for a text that is not one attribute.
fn attribute_meta(text: &str) -> Option<Meta> {
    let stream: TokenStream = text.parse().ok()?;
    let inner = stream.into_iter().find_map(|tree| match tree {
        TokenTree::Group(group) if group.delimiter() == Delimiter::Bracket => Some(group.stream()),
        _ => None,
    })?;
    read_meta(&inner.into_iter().collect::<Vec<_>>())
}

/// The text of some tokens with no white space.
fn compact_tokens(trees: &[TokenTree]) -> String {
    trees
        .iter()
        .map(std::string::ToString::to_string)
        .collect::<String>()
        .split_whitespace()
        .collect()
}

/// Adds the entries of each derive list of an attribute (design 55.1): the list of a `derive`
/// attribute, and each `derive(…)` in a `cfg_attr`. Each entry is the condition of its
/// `cfg_attr` (empty for a plain `derive`) and the path of the trait.
fn derive_entries(meta: &Meta, condition: &str, out: &mut Vec<(String, String)>) {
    let Some(list) = &meta.list else { return };
    if meta.path == "derive" {
        out.extend(list.iter().map(|element| (condition.to_string(), compact_tokens(element))));
    } else if meta.path == "cfg_attr" {
        let Some((first, rest)) = list.split_first() else { return };
        let inner = compact_tokens(first);
        let condition = if condition.is_empty() { inner } else { format!("{condition},{inner}") };
        for element in rest {
            if let Some(meta) = read_meta(element) {
                derive_entries(&meta, &condition, out);
            }
        }
    }
}

/// The parts of a `cfg_attr` that are not a derive list: the condition and each other element,
/// with no white space. `None` for an attribute with no list.
fn no_derive(meta: &Meta) -> Option<Vec<String>> {
    let list = meta.list.as_ref()?;
    Some(
        list.iter()
            .enumerate()
            .filter(|(index, element)| *index == 0 || read_meta(element).is_none_or(|inner| inner.path != "derive"))
            .map(|(_, element)| compact_tokens(element))
            .collect(),
    )
}

/// The entries of the derive lists of some attribute texts: see [`derive_entries`]. The source is
/// the token tree of each attribute, not a search for the word `derive` in its text.
pub(crate) fn derive_list(attrs: &[String]) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for text in attrs.iter().flat_map(|text| attribute_texts(text)) {
        if let Some(meta) = attribute_meta(&text) {
            derive_entries(&meta, "", &mut out);
        }
    }
    out
}

/// True if a derive list of the attribute texts names the trait (the last segment of a path).
pub(crate) fn derives_trait(attrs: &[String], trait_name: &str) -> bool {
    derive_list(attrs).iter().any(|(_, path)| path.rsplit("::").next() == Some(trait_name))
}

/// The entries that only `new` has and the entries that only `old` has, each with its count.
fn list_sides<T: PartialEq + Clone>(old: &[T], new: &[T]) -> (Vec<T>, Vec<T>) {
    let mut added = new.to_vec();
    let mut removed = Vec::new();
    for entry in old {
        match added.iter().position(|other| other == entry) {
            Some(at) => {
                added.remove(at);
            }
            None => removed.push(entry.clone()),
        }
    }
    (added, removed)
}

/// The change of an attribute edit (design 55.1).
pub(crate) struct AttributeChange {
    /// The text of the change: each attribute that the item gets, loses, or changes.
    pub text: String,
    /// True if a derive list (also one in a `cfg_attr`) gets or loses a trait.
    pub derive: bool,
}

/// The change of an attribute edit (design 55.1). The rule: the text shows each attribute that
/// the item gets, loses, or changes.
///
/// 1. An attribute with the same tokens on the two sides is not a change.
/// 2. The `derive` attributes that changed show in the short form (the added and the removed
///    traits), if a trait is added or removed.
/// 3. Each other pair of attributes with the same path is one "changed" entry with the two
///    full texts. Each other attribute is "added" or "removed".
pub(crate) fn attribute_change(edit: &Edit) -> AttributeChange {
    // The compare texts find the change. The display texts (design 39.2) show it.
    let compare = |text: &Option<String>| attribute_texts(text.as_deref().unwrap_or(""));
    let shown = |source: &Option<String>, compare: &[String]| {
        let shown = attribute_texts(source.as_deref().unwrap_or(""));
        if shown.len() == compare.len() { shown } else { compare.to_vec() }
    };
    let (old_compare, new_compare) = (compare(&edit.text_before), compare(&edit.text_after));
    let (old_shown, new_shown) = (shown(&edit.source_before, &old_compare), shown(&edit.source_after, &new_compare));
    // 1. The attributes that only one side has, in the order of the text.
    let (mut old_only, mut new_only) = one_side_attributes(&old_compare, &new_compare);
    let (old_metas, new_metas): (Vec<Option<Meta>>, Vec<Option<Meta>>) = (
        old_compare.iter().map(|text| attribute_meta(text)).collect(),
        new_compare.iter().map(|text| attribute_meta(text)).collect(),
    );
    let entries = |metas: &[Option<Meta>], only: &[usize], plain: bool| {
        let mut out = Vec::new();
        for meta in only
            .iter()
            .filter_map(|&index| metas[index].as_ref())
            .filter(|meta| !plain || meta.path == "derive")
        {
            derive_entries(meta, "", &mut out);
        }
        out
    };
    let (each_added, each_removed) = list_sides(&entries(&old_metas, &old_only, false), &entries(&new_metas, &new_only, false));
    let derive = !each_added.is_empty() || !each_removed.is_empty();
    let mut parts: Vec<String> = Vec::new();
    // 2. The short form of the plain `derive` attributes.
    let (added, removed) = list_sides(&entries(&old_metas, &old_only, true), &entries(&new_metas, &new_only, true));
    if !added.is_empty() || !removed.is_empty() {
        parts.push(derive_short(&added, &removed).join("; "));
        let plain = |metas: &[Option<Meta>], index: usize| metas[index].as_ref().is_some_and(|meta| meta.path == "derive");
        old_only.retain(|&index| !plain(&old_metas, index));
        new_only.retain(|&index| !plain(&new_metas, index));
    }
    // 3. The pairs with the same path, then the added and the removed attributes.
    let (mut entries, mut removed): (Vec<String>, Vec<String>) = (Vec::new(), Vec::new());
    for &index in &old_only {
        let path = old_metas[index].as_ref().map(|meta| meta.path.as_str());
        let pair = new_only
            .iter()
            .position(|&at| path.is_some() && new_metas[at].as_ref().map(|meta| meta.path.as_str()) == path);
        match pair {
            Some(at) => {
                let other = new_only.remove(at);
                // A `cfg_attr` pair that differs only in its derive lists has the short form too.
                let (added, removed) = cfg_attr_derive_sides(old_metas[index].as_ref(), new_metas[other].as_ref());
                let short = derive_short(&added, &removed);
                if short.is_empty() {
                    entries.push(format!("changed {}", crate::edits::sides_text(&old_shown[index], &new_shown[other])));
                } else {
                    entries.push(format!(
                        "{} (in `{}`)",
                        short.join("; "),
                        semilla_syntax::tree::one_line(&old_shown[index])
                    ));
                }
            }
            None => removed.push(format!("removed `{}`", semilla_syntax::tree::one_line(&old_shown[index]))),
        }
    }
    entries.extend(
        new_only
            .iter()
            .map(|&index| format!("added `{}`", semilla_syntax::tree::one_line(&new_shown[index]))),
    );
    entries.extend(removed);
    if !entries.is_empty() {
        parts.push(entries.join(", "));
    }
    if parts.is_empty() {
        // No attribute reads from one of the texts: the two full texts show.
        let side = |source: &Option<String>, text: &Option<String>| source.clone().or_else(|| text.clone()).unwrap_or_default();
        parts.push(crate::edits::sides_text(
            &side(&edit.source_before, &edit.text_before),
            &side(&edit.source_after, &edit.text_after),
        ));
    }
    AttributeChange {
        text: parts.join("; "),
        derive,
    }
}

/// The attributes that only one side has (rule 1 of [`attribute_change`]): the indexes of the old
/// side and of the new side, in the order of the text. Each old attribute takes the first equal
/// new attribute that is not used.
fn one_side_attributes(old_compare: &[String], new_compare: &[String]) -> (Vec<usize>, Vec<usize>) {
    let mut used = vec![false; new_compare.len()];
    let mut old_only: Vec<usize> = Vec::new();
    for (index, text) in old_compare.iter().enumerate() {
        match (0..new_compare.len()).find(|&at| !used[at] && new_compare[at] == *text) {
            Some(at) => used[at] = true,
            None => old_only.push(index),
        }
    }
    let new_only: Vec<usize> = (0..new_compare.len()).filter(|&at| !used[at]).collect();
    (old_only, new_only)
}

/// The short form of a derive change: the added traits, then the removed traits.
fn derive_short(added: &[(String, String)], removed: &[(String, String)]) -> Vec<String> {
    let names = |list: &[(String, String)]| list.iter().map(|(_, name)| name.as_str()).collect::<Vec<_>>().join(", ");
    let mut short = Vec::new();
    if !added.is_empty() {
        short.push(format!("derive added: {}", names(added)));
    }
    if !removed.is_empty() {
        short.push(format!("derive removed: {}", names(removed)));
    }
    short
}

/// The added and the removed derive entries: each entry is the `cfg` condition and the trait.
type DeriveSides = (Vec<(String, String)>, Vec<(String, String)>);

/// The added and the removed derive entries of a `cfg_attr` pair that differs only in its derive
/// lists. Each other pair has none.
fn cfg_attr_derive_sides(old: Option<&Meta>, new: Option<&Meta>) -> DeriveSides {
    match (old, new) {
        (Some(old), Some(new)) if old.path == "cfg_attr" && no_derive(old).is_some() && no_derive(old) == no_derive(new) => {
            let list = |meta: &Meta| {
                let mut out = Vec::new();
                derive_entries(meta, "", &mut out);
                out
            };
            list_sides(&list(old), &list(new))
        }
        _ => Default::default(),
    }
}

/// True if an attribute edit adds a trait to a derive list or removes one (design 55.1).
pub(crate) fn derive_changed(edit: &Edit) -> bool {
    edit.kind == EditKind::Attrs && attribute_change(edit).derive
}

/// The description of an attribute fact. A derive fact names the traits.
fn attribute_description(item: &str, edit: &Edit) -> String {
    format!("attributes of `{item}`: {}", attribute_change(edit).text)
}

/// The text of a trait impl for a fact and for the list of the public API changes:
/// `<AsKebabCase<&str> as PartialEq>`.
pub(crate) fn trait_impl_name(item: &semilla_syntax::Item) -> String {
    // 5y, B1: the text shows the generic arguments of the trait (`From<DecodeError>`).
    let mut name = item.path.rsplit("::impl ").next().unwrap_or(&item.path).to_string();
    if let (Some(arguments), Some(end)) = (crate::trait_arguments(item), name.rfind('>')) {
        name.insert_str(end, &format!("<{}>", arguments.replace(',', ", ")));
    }
    // Batch 6a, A5: the text shows the self type as the source has it (`AsKebabCase<&str>`).
    // The key of the item stays as it is.
    if let (Some(self_type), Some(end)) = (crate::self_type_text(item), name.find(" as ").filter(|_| name.starts_with('<'))) {
        name.replace_range(1..end, &self_type);
    }
    name
}

/// For a new trait impl `module::impl <Type as Trait>`: the type and the trait, if the type
/// derived the trait before the step and does not derive it after the step.
fn replaced_derive(impl_path: &str, before: &Workspace, after: &Workspace) -> Option<(String, String)> {
    let (module, inner) = impl_path.split_once("::impl ")?;
    let (ty, trait_path) = inner.strip_prefix('<')?.strip_suffix('>')?.split_once(" as ")?;
    let ty = ty.split('<').next().unwrap_or(ty).trim();
    let trait_name = trait_path
        .rsplit("::")
        .next()
        .unwrap_or(trait_path)
        .split('<')
        .next()
        .unwrap_or(trait_path)
        .trim();
    let path = format!("{module}::{}", ty.rsplit("::").next().unwrap_or(ty));
    let derives = |ws: &Workspace| ws.items.get(&path).is_some_and(|item| derives_trait(&item.attrs, trait_name));
    (derives(before) && !derives(after)).then(|| (path.clone(), trait_name.to_string()))
}

/// True for an attribute whose change needs no reason (the shared list of the built-in
/// attributes, R65.4-1): an attribute that cannot change a MIR body or the behavior, and
/// `derive`. A derive can change bodies, but the MIR compare shows these bodies, and the fact
/// owns them (it is not neutral then).
fn no_spotlight_attribute(name: &str) -> bool {
    semilla_core::names::attribute_no_mir(name) || name == "derive"
}

/// True for an attribute of a lint tool (`clippy::…`, `diagnostic::…`, `rustfmt::…`).
/// True for an attribute that changes no MIR (design 44): the allow list of [`harmless_attribute_edit`].
pub(crate) fn harmless_attribute_name(name: &str) -> bool {
    semilla_core::names::attribute_no_mir(name) || is_lint_tool(name)
}

pub(crate) fn is_lint_tool(name: &str) -> bool {
    ["clippy::", "diagnostic::", "rustfmt::"].iter().any(|prefix| name.starts_with(prefix))
}

/// The name of one attribute text, for example `cfg` for `# [cfg (test)]` and `rustfmt::skip`
/// for `#[rustfmt::skip]`.
pub(crate) fn attribute_name(text: &str) -> Option<String> {
    let inner = text
        .trim()
        .strip_prefix('#')?
        .trim_start()
        .strip_prefix('!')
        .unwrap_or_else(|| text.trim().strip_prefix('#').unwrap())
        .trim_start();
    let inner = inner.strip_prefix('[')?.trim_start();
    let end = inner
        .find(|c: char| !(c.is_alphanumeric() || c == '_' || c == ':' || c == ' '))
        .unwrap_or(inner.len());
    let name: String = inner[..end].split_whitespace().collect();
    let name = name.trim_start_matches("::").to_string();
    if name == "doc" {
        return Some(doc_attribute_name(inner[end..].trim()));
    }
    (!name.is_empty()).then_some(name)
}

/// The keys of `doc(…)` that change only the doc pages (batch 6a, A3; the table of design 33.3).
const DOC_PAGE_KEYS: &[&str] = &["hidden", "alias", "inline", "no_inline", "cfg"];

/// The name of a `doc` attribute from the text after the word `doc` (batch 6a, A3). Only doc
/// text is a doc comment.
///
/// - `doc = "literal"`: `doc` (doc text).
/// - `doc(hidden)` and each other key that changes only the doc pages (also `html_…`): `doc`.
/// - `doc(test(…))`: `doc(test)`. It changes each doc test of the crate.
/// - `doc = macro!(…)`: `doc = macro`. The macro can add doc tests.
/// - Each other key: `doc(KEY)`. Semilla does not know it, so it is not harmless.
fn doc_attribute_name(rest: &str) -> String {
    if let Some(value) = rest.strip_prefix('=') {
        let value = value.trim_start();
        let literal = value.starts_with('"') || value.starts_with("r\"") || value.starts_with("r#");
        return if literal { "doc".into() } else { "doc = macro".into() };
    }
    let Some(inner) = rest.strip_prefix('(') else { return "doc".into() };
    let mut keys = Vec::new();
    let (mut depth, mut word, mut start) = (0i32, String::new(), true);
    for ch in inner.chars() {
        match ch {
            '"' => break,
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            ',' if depth == 0 => start = true,
            _ => {}
        }
        if depth < 0 {
            break;
        }
        if depth == 0 && start && (ch.is_alphanumeric() || ch == '_') {
            word.push(ch);
        } else if !word.is_empty() {
            keys.push(std::mem::take(&mut word));
            start = false;
        }
    }
    if !word.is_empty() {
        keys.push(word);
    }
    if keys.iter().any(|key| key == "test") {
        return "doc(test)".into();
    }
    match keys
        .iter()
        .find(|key| !DOC_PAGE_KEYS.contains(&key.as_str()) && !key.starts_with("html_"))
    {
        Some(key) => format!("doc({key})"),
        None => "doc".into(),
    }
}

/// The spotlight of a changed `doc(test(…))` attribute (batch 6a, A3).
pub(crate) const DOC_TEST_SPOTLIGHT: &str = "a changed `doc(test(…))` attribute: it changes each doc test of the crate";

/// Splits an attribute text into the attributes, with no white space. One line can hold more than
/// one attribute: `# [test] # [ignore]`.
fn split_attributes(text: &str) -> Vec<String> {
    let compact: String = text.split_whitespace().collect();
    let mut out = Vec::new();
    let (mut depth, mut start) = (0i32, None);
    let chars: Vec<char> = compact.chars().collect();
    let mut index = 0;
    while index < chars.len() {
        let c = chars[index];
        if depth == 0 && c == '#' {
            start.get_or_insert(index);
        } else if c == '[' {
            depth += 1;
        } else if c == ']' {
            depth -= 1;
            if depth == 0
                && let Some(from) = start.take()
            {
                out.push(chars[from..=index].iter().collect());
            }
        }
        index += 1;
    }
    out
}

/// True if a signature edit changes the order of the generic parameters of an item (brief 5h,
/// B4). Generic arguments go by position. So a site with explicit arguments (`tier::<10, 2>`,
/// `Pair<u8, u16>`) keeps its text and its MIR text, and it changes its meaning.
///
/// - A function, a type, a trait, or a type alias: the parameters that the two sides have are in
///   another order.
/// - An impl: the self type or the trait of the header changed. The header gives the position of
///   each parameter of the impl in the arguments of the type.
/// - A text that does not parse: the words that the two sides have are in another order (the
///   conservative answer).
#[must_use]
pub fn generic_order_changed(edit: &Edit) -> bool {
    use ast::{HasGenericParams, HasName};
    // The common entries of two lists are in another order.
    fn reordered<T: PartialEq + Clone>(old: &[T], new: &[T]) -> bool {
        let common = |list: &[T], other: &[T]| -> Vec<T> { list.iter().filter(|name| other.contains(name)).cloned().collect() };
        common(old, new) != common(new, old)
    }
    if edit.kind != EditKind::Signature {
        return false;
    }
    let (Some(old), Some(new)) = (edit.text_before.as_deref(), edit.text_after.as_deref()) else {
        return false;
    };
    let names = |generics: Option<ast::GenericParamList>| -> Vec<String> {
        generics
            .iter()
            .flat_map(semilla_syntax::rs::ast::GenericParamList::generic_params)
            .map(|param| match param {
                ast::GenericParam::LifetimeParam(lifetime) => lifetime.lifetime().map_or_default(|lifetime| lifetime.text().to_string()),
                ast::GenericParam::TypeParam(ty) => ty.name().map_or_default(|name| name.text().to_string()),
                ast::GenericParam::ConstParam(constant) => constant.name().map_or_default(|name| name.text().to_string()),
            })
            .collect()
    };
    let by_words = || reordered(&crate::hints::words(old), &crate::hints::words(new));
    match edit.node_after.or(edit.node_before) {
        Some("generics") => match (semilla_syntax::rs::parse_generics(old), semilla_syntax::rs::parse_generics(new)) {
            (Some(old), Some(new)) => reordered(&names(old), &names(new)),
            _ => by_words(),
        },
        Some(_) => false,
        None => {
            let kind = edit.attr_after.as_deref().or(edit.attr_before.as_deref()).unwrap_or("");
            if !matches!(kind, "struct" | "enum" | "union" | "trait" | "impl" | "type") {
                return false;
            }
            let generics = |item: &ast::Item| match item {
                ast::Item::Struct(item) => Some(names(item.generic_param_list())),
                ast::Item::Enum(item) => Some(names(item.generic_param_list())),
                ast::Item::Union(item) => Some(names(item.generic_param_list())),
                ast::Item::Trait(item) => Some(names(item.generic_param_list())),
                ast::Item::TypeAlias(item) => Some(names(item.generic_param_list())),
                _ => None,
            };
            // R70.2-1 (d): the caller asks the name record if the trait and the self type of two
            // headers are the same; the text compare is the safe side.
            let text = |ty: Option<ast::Type>| ty.map(|ty| tokens(&ty).split_whitespace().collect::<String>());
            match (semilla_syntax::rs::parse_item(old), semilla_syntax::rs::parse_item(new)) {
                (Some(ast::Item::Impl(old)), Some(ast::Item::Impl(new))) => {
                    text(old.self_ty()) != text(new.self_ty()) || text(old.trait_()) != text(new.trait_())
                }
                (Some(old_item), Some(new_item)) => match (generics(&old_item), generics(&new_item)) {
                    (Some(old), Some(new)) => reordered(&old, &new),
                    _ => by_words(),
                },
                _ => by_words(),
            }
        }
    }
}

/// The sites of an item whose generic arguments go by position (brief 5h, B4): each item of the
/// "after" tree that names the item in its code, with the count of the names. A `use … as` alias
/// of the name is also a name. For a function, the MIR callee lists give more bodies (a call from a macro).
/// For an impl, the name is the name of its self type, and the MIR callee lists give the bodies
/// that call a method of the impl.
pub fn positional_sites(entity: &str, after: &Workspace, callees: Option<&BTreeMap<String, crate::ItemFacts>>) -> Vec<(String, usize)> {
    let Some(item) = after.items.get(entity) else { return Vec::new() };
    let last = |path: &str| -> String {
        let name = path.rsplit("::").next().unwrap_or(path);
        name.split('#').next().unwrap_or(name).to_string()
    };
    let mut targets: Vec<String> = vec![entity.to_string()];
    let name = if item.kind == ItemKind::Impl {
        // The methods of the impl: the function items in its lines.
        targets = after
            .items
            .values()
            .filter(|other| {
                other.kind == ItemKind::Fn && other.file == item.file && other.line_start >= item.line_start && other.line_end <= item.line_end
            })
            .map(|other| other.path.clone())
            .collect();
        match semilla_syntax::rs::parse_item(&item.signature) {
            Some(ast::Item::Impl(parsed)) => match parsed.self_ty() {
                Some(ast::Type::PathType(path)) => path.path().and_then(|path| last_name(&path)).unwrap_or_default(),
                _ => String::new(),
            },
            _ => String::new(),
        }
    } else {
        last(entity)
    };
    let mut names = vec![name.clone()];
    for import in after.items.values().filter(|other| other.kind == ItemKind::Use) {
        let words = crate::hints::words(&import.text);
        for (index, word) in words.iter().enumerate() {
            if *word == name
                && words.get(index + 1) == Some(&"as")
                && let Some(alias) = words.get(index + 2).filter(|alias| !names.iter().any(|known| known == *alias))
            {
                names.push(alias.to_string());
            }
        }
    }
    let mut sites: BTreeMap<String, usize> = BTreeMap::new();
    for (path, other) in &after.items {
        if matches!(other.kind, ItemKind::Mod | ItemKind::Use) || path == entity || name.is_empty() {
            continue;
        }
        // A type, a trait, and an impl have member items: only the header counts for the owner.
        let text = if matches!(other.kind, ItemKind::Struct | ItemKind::Enum | ItemKind::Trait | ItemKind::Impl) {
            &other.signature
        } else {
            &other.text
        };
        // D10 of batch 5k: only a name in the code is a site. The word in a comment or in a
        // literal is not a site (a comment and a literal are one token each).
        let mut count = semilla_syntax::tree::display_tokens(text)
            .iter()
            .filter(|(_, token)| names.iter().any(|name| name == token))
            .count();
        // The name in the declaration of an item with the same name is not a site.
        if last(path) == name {
            count = count.saturating_sub(1);
        }
        if count > 0 {
            sites.insert(path.clone(), count);
        }
    }
    for (body, facts) in callees.into_iter().flatten() {
        if body != entity && !targets.contains(body) && facts.callees.iter().chain(&facts.externals).any(|callee| targets.contains(callee)) {
            sites.entry(body.clone()).or_insert(1);
        }
    }
    sites.into_iter().collect()
}

/// The attributes of a new item that need a reason (brief 5h, B2): the names, in source order.
///
/// A new item follows the allow list of a changed item (`no_spotlight_attribute` and the lint tools). Two
/// more attributes are allowed on a new item: `#[test]` and exactly `#[cfg(test)]`. They only
/// add test code. Each other attribute needs a reason, also an attribute that Semilla does not
/// know (invariant I3).
#[must_use]
pub fn new_item_attributes(item: &semilla_syntax::Item) -> Vec<String> {
    new_attributes(&item.attrs)
}

/// [`new_item_attributes`] for the attribute texts of an item.
pub(crate) fn new_attributes(attrs: &[String]) -> Vec<String> {
    let mut names = Vec::new();
    for attribute in attrs.iter().flat_map(|text| split_attributes(text)) {
        if attribute == "#[test]" || attribute == "#[cfg(test)]" {
            continue;
        }
        // An attribute that does not parse is unknown, so it is not harmless.
        let name = attribute_name(&attribute).unwrap_or_else(|| "unknown".into());
        if !no_spotlight_attribute(&name) && !is_lint_tool(&name) && !names.contains(&name) {
            names.push(name);
        }
    }
    // An attribute text that the split does not read is unknown.
    if names.is_empty() && attrs.iter().any(|text| split_attributes(text).is_empty() && !text.trim().is_empty()) {
        names.push("unknown".into());
    }
    names
}

/// The names of the attributes that an attribute edit adds, removes, or changes.
#[must_use]
pub fn changed_attributes(edit: &Edit) -> Vec<String> {
    let lines = |text: &Option<String>| -> Vec<String> { split_attributes(text.as_deref().unwrap_or("")) };
    let (old, new) = (lines(&edit.text_before), lines(&edit.text_after));
    let mut names = Vec::new();
    for line in old
        .iter()
        .filter(|line| !new.contains(line))
        .chain(new.iter().filter(|line| !old.contains(line)))
    {
        // An attribute that does not parse is unknown, so it is not harmless.
        let name = attribute_name(line).unwrap_or_else(|| "unknown".into());
        if !names.contains(&name) {
            names.push(name);
        }
    }
    names
}

/// True if an attribute edit cannot change a MIR body: each changed attribute is a doc, a lint
/// level, or a compiler hint.
#[must_use]
pub fn harmless_attribute_edit(edit: &Edit) -> bool {
    edit.kind == EditKind::Attrs
        && changed_attributes(edit)
            .iter()
            .all(|name| semilla_core::names::attribute_no_mir(name) || is_lint_tool(name))
}

/// The category of a type-level fact from its part (design 35, "Decided by Claude").
///
/// `derive` is true if an edit of the fact changes the traits of a derive list. The source of
/// this is the token tree of the attributes (design 55.1), not the text of the fact.
pub(crate) fn part_category(part: &str, descriptions: &[String], derive: bool) -> Category {
    match part {
        "visibility" => Category::Visibility,
        // A `derive` list is a part of the declaration (design 35.2).
        "attribute" if derive => Category::Declaration,
        "attribute" => Category::Attribute,
        "member added" | "trait impl added" | "associated added" | BODY_ADDED => Category::Added,
        "member removed" | "trait impl removed" | "associated removed" | BODY_REMOVED => Category::Removed,
        "value" => Category::Semantics,
        "parameter" if !descriptions.is_empty() && descriptions.iter().all(|text| text.contains(" renamed to ")) => Category::Rename,
        // A new name of a parameter is a rename (design 35.2).
        "parameter rename" => Category::Rename,
        SOURCE_TEXT => Category::Text,
        _ => Category::Declaration,
    }
}

/// The spotlight of a fact in a function with no body record.
pub(crate) const INACTIVE: &str = "a fact in inactive code (no checked configuration compiles it)";

/// The start of the note of a fact whose bodies have code under a build condition that
/// Semilla did not check (design 35). The note asks for no reason.
pub(crate) const CONFIG_NOTE: &str = "this body uses";

/// The note of a fact whose bodies have equal compiled code in only some of the checked
/// configurations (batch 5u, part A), or `None`. The note is not a spotlight: the fact needs no
/// reason. The status of such a body is not `Equal`, so the compare result is `code different`.
///
/// "Equal" is the intersection: a configuration is in the list only if each body of the fact
/// that is not equal is equal in it. "Different" is the union.
pub(crate) fn config_note<'a>(items: impl Iterator<Item = &'a String>, body_index: &BodyIndex) -> Option<String> {
    let mut proved: Option<std::collections::BTreeSet<String>> = None;
    let mut not_proved: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    for item in items {
        let Some(equal) = body_index.equal_in(item) else { continue };
        proved = Some(match proved {
            Some(old) => old.intersection(equal).cloned().collect(),
            None => equal.clone(),
        });
        not_proved.extend(body_index.differs_in(item));
    }
    let proved = proved.filter(|proved| !proved.is_empty())?;
    if not_proved.is_empty() {
        return None;
    }
    let list = |names: &std::collections::BTreeSet<String>| names.iter().map(|name| format!("`{name}`")).collect::<Vec<_>>().join(", ");
    Some(format!("{EQUAL_IN} {}; different in {}", list(&proved), list(&not_proved)))
}

/// The note of a fact with a body that has code under a build condition that Semilla did not
/// check (design 35), or `None`. The data: the causes of the old rule that stopped a proof
/// (`stopped`), and the uses in the changed statements (`config`). The note changes no
/// category, no compare result, and no decision. It asks for no reason.
///
/// `carried` has the items whose `include!` file has a fact with a spotlight in this step.
pub(crate) fn stop_note<'a>(
    items: impl Iterator<Item = &'a String>,
    body_index: &BodyIndex,
    carried: &std::collections::BTreeSet<String>,
) -> Option<String> {
    let mut parts: Vec<String> = Vec::new();
    for item in items {
        let mut causes: Vec<String> = body_index.stopped(item).to_vec();
        for call in body_index.config(item) {
            // A file that the code reads at build time has its own spotlight.
            if include_text(&call, item).is_some() || (carried.contains(item) && call.strip_suffix(crate::srcconfig::UNSEEN) == Some("include!")) {
                continue;
            }
            if !causes.contains(&call) {
                causes.push(call);
            }
        }
        if causes.is_empty() {
            continue;
        }
        // A state that no checked unit has (batch 5t, part B) is its own sentence.
        let (gaps, mut causes): (Vec<String>, Vec<String>) = causes.into_iter().partition(|text| text.starts_with(crate::joint::GAP));
        // A macro or an attribute of another crate that Semilla cannot see into gives no note
        // (design 35): such a call is in most bodies, and the note names no condition.
        causes.retain(|text| !text.ends_with(crate::srcconfig::UNSEEN));
        // The rule of the rival impl gives no note (design 35.5). The rule code stays.
        causes.retain(|text| !is_rival(text));
        let show = |text: &String| match text {
            _ if text.starts_with('`') || text.starts_with("static `") || text.starts_with("code that") => text.clone(),
            _ => format!("`{text}`"),
        };
        let uses: Vec<String> = causes.iter().take(3).map(show).collect();
        let more = if causes.len() > 3 {
            format!(" and {} more", causes.len() - 3)
        } else {
            String::new()
        };
        let mut part = if causes.is_empty() {
            String::new()
        } else {
            format!("{CONFIG_NOTE} {}{more}, which Semilla did not check (`{item}`)", uses.join(", "))
        };
        if let Some(gap) = gaps.first() {
            part = if part.is_empty() {
                format!("`{item}`: {gap}")
            } else {
                format!("{part}; {gap}")
            };
        }
        if part.is_empty() {
            continue;
        }
        if !parts.contains(&part) {
            parts.push(part);
        }
    }
    if parts.is_empty() { None } else { Some(parts.join("; ")) }
}

/// True if the cause is a message of the rival rule (`semilla-mir`, `rival.rs`): "`cmp` (the call
/// means `Ord::cmp` now …)".
fn is_rival(text: &str) -> bool {
    text.contains(" (the call means `") || text.contains(" (the path means `")
}

/// The start of the note of [`config_note`].
pub(crate) const EQUAL_IN: &str = "the compiled code is equal in";

/// The spotlight text of a name with characters outside ASCII (batch 5k, D7).
pub(crate) const NON_ASCII: &str = "an identifier with characters outside ASCII";

/// The spotlight text of a changed literal with a new character outside ASCII (batch 5w, part B).
pub(crate) const NON_ASCII_LITERAL: &str = "a changed literal has a new character outside ASCII";

/// The start of the note for a new literal with a character outside ASCII (batch 5w, part B).
pub(crate) const NON_ASCII_NOTE: &str = "new literals with characters outside ASCII:";

/// A part of a text with code: a literal, or a name with a character outside ASCII.
pub(crate) struct Mark {
    pub range: std::ops::Range<usize>,
    pub text: String,
    /// True for a string, a raw string, a byte string, or a char literal.
    pub literal: bool,
}

/// The literals of a text with code, and its identifiers with a character outside ASCII
/// (batch 5k, D7, and batch 5w, part B). A literal is a string, a raw string, a byte string, or
/// a char. The text of a literal and of a line comment is not a name. A text that is not clear
/// counts as a name: the reviewer then reads it.
pub(crate) fn marks(text: &str) -> Vec<Mark> {
    marks_of(text, false)
}

/// See [`marks`]. With `cut`, the text is an output text of Semilla: a string that ends with
/// the cut mark `…` before the end of its code span ends before the mark (batch 5y, C4).
fn marks_of(text: &str, cut: bool) -> Vec<Mark> {
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let at = |index: usize| chars.get(index).map(|(_, c)| *c);
    let offset = |index: usize| chars.get(index).map_or(text.len(), |(offset, _)| *offset);
    let mut found = Vec::new();
    let mut literal = |from: usize, to: usize| {
        found.push(Mark {
            range: offset(from)..offset(to),
            text: text[offset(from)..offset(to)].to_string(),
            literal: true,
        });
    };
    // The index after the end of a string that starts after the quote mark at `from - 1`.
    let string_end = |from: usize| {
        let mut index = from;
        while let Some(c) = at(index) {
            index += 1;
            match c {
                '\\' => index += 1,
                '"' => break,
                // Batch 5y, C4: the cut mark of Semilla at the end of a code span is not text
                // of the literal. The literal ends before the mark.
                '\u{2026}' if cut && at(index) == Some('`') => return index - 1,
                _ => {}
            }
        }
        index.min(chars.len())
    };
    let mut names = Vec::new();
    let mut index = 0;
    while let Some(c) = at(index) {
        if c == '"' {
            let end = string_end(index + 1);
            literal(index, end);
            index = end;
        } else if c == '\'' {
            // A char literal: `'x'` or `'\…'`. A lifetime and an apostrophe have no end mark.
            let end = match (at(index + 1), at(index + 2)) {
                (Some('\\'), _) => (index + 3..index + 13).find(|end| at(*end) == Some('\'')).map(|end| end + 1),
                (Some(inner), Some('\'')) if inner != '\'' => Some(index + 3),
                _ => None,
            };
            match end {
                Some(end) => {
                    literal(index, end);
                    index = end;
                }
                None => index += 1,
            }
        } else if c == '/' && at(index + 1) == Some('/') {
            while at(index).is_some_and(|c| c != '\n') {
                index += 1;
            }
        } else if c.is_alphanumeric() || c == '_' {
            let mut end = index + 1;
            while at(end).is_some_and(|c| c.is_alphanumeric() || c == '_') {
                end += 1;
            }
            let word = &text[offset(index)..offset(end)];
            // A raw string: `r"…"`, `r#"…"#`, also with the prefix `b` or `c`.
            let hashes = (end..usize::MAX).take_while(|at_hash| at(*at_hash) == Some('#')).count();
            if matches!(word, "r" | "br" | "cr") && at(end + hashes) == Some('"') {
                let close: String = std::iter::once('"').chain(std::iter::repeat_n('#', hashes)).collect();
                let from = offset(end + hashes + 1);
                let to = text[from..].find(&close).map_or(text.len(), |found| from + found + close.len());
                let stop = chars.partition_point(|(offset, _)| *offset < to);
                literal(index, stop);
                index = stop;
                continue;
            }
            if !word.is_ascii() {
                names.push(Mark {
                    range: offset(index)..offset(end),
                    text: word.to_string(),
                    literal: false,
                });
            }
            index = end;
        } else {
            index += 1;
        }
    }
    found.extend(names);
    found.sort_by_key(|mark| mark.range.start);
    found
}

/// The identifiers with a character outside ASCII in a text with code (batch 5k, D7), with the
/// byte range of each one. Such a name can look the same as a different name (`charge` and
/// `сharge` with a Cyrillic first letter). The text of a literal is not a name (see [`marks`]).
pub(crate) fn non_ascii_names(text: &str) -> Vec<(std::ops::Range<usize>, String)> {
    marks(text)
        .into_iter()
        .filter(|mark| !mark.literal)
        .map(|mark| (mark.range, mark.text))
        .collect()
}

/// The text with the escape form after each name and each literal with characters outside
/// ASCII: `сharge` becomes `сharge` (`\u{441}harge`), and `"μs"` becomes `"μs"` (`"\u{3bc}s"`).
/// The form comes after the code span of the name or the literal.
pub(crate) fn with_ascii_forms(text: &str) -> String {
    let mut out = text.to_string();
    for mark in marks_of(text, true).into_iter().rev() {
        let Some(form) = semilla_core::text::ascii_form(&mark.text) else {
            continue;
        };
        // Each output shows a hidden character as its escape. A second form adds nothing.
        if mark.text.chars().all(|c| c.is_ascii() || semilla_core::text::is_hidden(c)) {
            continue;
        }
        // Inside a code span: after the backtick that closes the span.
        let inside = text[..mark.range.start].matches('`').count() % 2 == 1;
        let at = match text[mark.range.end..].find('`').filter(|_| inside) {
            Some(close) => mark.range.end + close + 1,
            None => mark.range.end,
        };
        out.insert_str(at, &format!(" (`{form}`)"));
    }
    out
}

/// A literal of a new text that is not in the old text, with a character outside ASCII.
#[derive(Debug, PartialEq)]
pub(crate) struct NewLiteral {
    pub text: String,
    /// The characters outside ASCII that the old literal does not have at that place. Empty
    /// if the old text has no literal for this one (a new literal in new code).
    pub chars: Vec<char>,
}

/// The literals of `new` with a character outside ASCII that `old` does not have (batch 5w,
/// part B). A literal of `new` that replaces a literal of `old` gets the characters outside
/// ASCII that the old literal does not have at that place: a letter that looks the same as the
/// old letter (`µ` U+00B5 and `μ` U+03BC) is such a character.
///
/// The old literal of a new literal is the literal with the longest common sequence of
/// characters, from the literals of `old` that `new` does not have.
pub(crate) fn new_literals(old: &str, new: &str) -> Vec<NewLiteral> {
    let literals = |text: &str| -> Vec<String> { marks(text).into_iter().filter(|mark| mark.literal).map(|mark| mark.text).collect() };
    let (mut old, new) = (literals(old), literals(new));
    // The literals that are equal on the two sides are not a change.
    let mut added = Vec::new();
    for literal in new {
        match old.iter().position(|other| *other == literal) {
            Some(index) => {
                old.remove(index);
            }
            None => added.push(literal),
        }
    }
    // The characters of `new` outside ASCII that are not in the longest common sequence.
    let extra = |old: &str, new: &str| -> (usize, Vec<char>) {
        let (a, b): (Vec<char>, Vec<char>) = (old.chars().collect(), new.chars().collect());
        if a.len().saturating_mul(b.len()) > 4_000_000 {
            return (0, b.into_iter().filter(|c| !c.is_ascii()).collect());
        }
        let mut table = vec![vec![0usize; b.len() + 1]; a.len() + 1];
        for i in (0..a.len()).rev() {
            for j in (0..b.len()).rev() {
                table[i][j] = if a[i] == b[j] {
                    table[i + 1][j + 1] + 1
                } else {
                    table[i + 1][j].max(table[i][j + 1])
                };
            }
        }
        let (mut i, mut j, mut found) = (0, 0, Vec::new());
        while j < b.len() {
            if i < a.len() && a[i] == b[j] {
                i += 1;
                j += 1;
            } else if i < a.len() && table[i + 1][j] >= table[i][j + 1] {
                i += 1;
            } else {
                if !b[j].is_ascii() {
                    found.push(b[j]);
                }
                j += 1;
            }
        }
        (table[0][0], found)
    };
    let mut found = Vec::new();
    for literal in added.into_iter().filter(|literal| !literal.is_ascii()) {
        // The best old literal. With two equal sequences, the one that gives more characters.
        let chars = old
            .iter()
            .map(|other| extra(other, &literal))
            .max_by(|a, b| a.0.cmp(&b.0).then(a.1.len().cmp(&b.1.len())))
            .map_or_default(|(_, chars)| chars);
        let mut unique = Vec::new();
        for c in chars {
            if !unique.contains(&c) {
                unique.push(c);
            }
        }
        if !found.iter().any(|other: &NewLiteral| other.text == literal) {
            found.push(NewLiteral {
                text: literal,
                chars: unique,
            });
        }
    }
    found
}

/// The two sides of a text with a change (`OLD → NEW`): the text before the first arrow that
/// is not in a literal, and the text after it.
pub(crate) fn change_sides(text: &str) -> Option<(&str, &str)> {
    let literals: Vec<std::ops::Range<usize>> = marks(text).into_iter().filter(|mark| mark.literal).map(|mark| mark.range).collect();
    let at = text
        .match_indices(" → ")
        .map(|(at, _)| at)
        .find(|at| !literals.iter().any(|range| range.contains(at)))?;
    Some((&text[..at], &text[at + " → ".len()..]))
}

/// The spotlight of a fact whose bodies read a file at build time (batch 6a, B4), or `None`.
/// A use of the build configuration gives a note, not a spotlight (design 35): see [`stop_note`].
pub(crate) fn file_spotlight<'a>(items: impl Iterator<Item = &'a String>, body_index: &BodyIndex) -> Option<String> {
    let mut files: Vec<String> = Vec::new();
    for item in items {
        for call in body_index.config(item) {
            // A file that the code reads at build time is not a build condition (batch 6a, B4):
            // the text names the file. Each other use is a note (design 35).
            if call.ends_with(crate::srcconfig::UNSEEN) || call.starts_with(crate::joint::GAP) {
                continue;
            }
            if let Some(file) = include_text(&call, item)
                && !files.contains(&file)
            {
                files.push(file);
            }
        }
    }
    if files.is_empty() {
        return None;
    }
    let more = if files.len() > 3 {
        format!(" and {} more", files.len() - 3)
    } else {
        String::new()
    };
    files.truncate(3);
    Some(format!("{INCLUDE_SPOTLIGHT}{}{more}", files.join(", ")))
}

/// The start of the spotlight text of a file that the code reads at build time (batch 6a, B4).
pub(crate) const INCLUDE_SPOTLIGHT: &str = "a file that the code reads at build time: ";

/// True if a use of the item is a read of a file at build time.
pub(crate) fn reads_files(body_index: &BodyIndex, item: &str) -> bool {
    body_index.config(item).iter().any(|call| include_text(call, item).is_some())
}

/// R65.3-3: why a member order change of a type needs a reason, or `None`. The code that a
/// derive or an attribute macro makes from the type reads its members in the order of the text
/// (`Debug` prints them so, `PartialOrd` compares them so, a derive of a third crate can write
/// them so), and `#[repr]` gives the layout the order. A built-in attribute that is not a
/// derive and not `#[repr]` does not read the members. No name of a derive decides it: a check
/// with no compiler data does not see the code of a derive. The compiled check compares the
/// expansion of each derive (R63.3-8, R65.2-1).
pub(crate) fn order_reader(attrs: &str) -> Option<String> {
    let mut found: Vec<String> = Vec::new();
    for attribute in split_attributes(attrs) {
        let Some(name) = attribute_name(&attribute) else { continue };
        let reader = match name.as_str() {
            "repr" | "derive" => true,
            // A `cfg_attr` with a derive or a `repr` in its content.
            "cfg_attr" => attribute
                .split(|c: char| !(c.is_alphanumeric() || c == '_'))
                .any(|word| word == "derive" || word == "repr"),
            other => {
                !semilla_core::names::attribute_no_mir(other)
                    && !semilla_core::names::attribute_no_cfg(other)
                    && !is_lint_tool(other)
                    && other != "cfg"
            }
        };
        if reader && !found.contains(&name) {
            found.push(name);
        }
    }
    if found.is_empty() {
        return None;
    }
    let names = derive_list(&[attrs.to_string()])
        .into_iter()
        .map(|(_, path)| format!("`{path}`"))
        .collect::<Vec<_>>();
    let list = if names.is_empty() {
        found.iter().map(|name| format!("`#[{name}]`")).collect::<Vec<_>>().join(", ")
    } else {
        names.join(", ")
    };
    Some(format!(
        "an order change in a type with `#[repr]`, a derive, or an attribute macro ({list}): the code that it makes reads the members in order"
    ))
}

/// True for an attribute that can be an attribute macro (R65.9-2): not a derive, not a `repr`,
/// not a `cfg` or a `cfg_attr`, not a lint tool, and not a built-in attribute of the language.
/// Such an attribute gets the item as its input and gives the item that the next attributes
/// get. A name list of the language decides the built-in attributes (R65.4-1).
fn attribute_macro(name: &str) -> bool {
    !matches!(name, "derive" | "repr" | "cfg" | "cfg_attr")
        && !semilla_core::names::attribute_no_mir(name)
        && !semilla_core::names::attribute_no_cfg(name)
        && !is_lint_tool(name)
}

/// The inputs of the order rule of a type (R65.9-1): the derives and the attribute macros of its
/// attribute text, each with its name (the last segment of the path), and `fixed`: the text has
/// a `#[repr]` (the layout reads the order) or a `cfg_attr` (a different configuration can add
/// a derive that no record of this build shows).
pub(crate) struct OrderInputs {
    pub fixed: bool,
    pub makers: Vec<String>,
}

pub(crate) fn order_inputs(attrs: &str) -> OrderInputs {
    let mut inputs = OrderInputs {
        fixed: false,
        makers: Vec::new(),
    };
    for attribute in split_attributes(attrs) {
        let Some(name) = attribute_name(&attribute) else {
            inputs.fixed = true;
            continue;
        };
        match name.as_str() {
            "repr" | "cfg_attr" => inputs.fixed = true,
            other if attribute_macro(other) => inputs.makers.push(other.rsplit("::").next().unwrap_or(other).to_string()),
            _ => {}
        }
    }
    for (_, path) in derive_list(&[attrs.to_string()]) {
        inputs.makers.push(path.rsplit("::").next().unwrap_or(&path).to_string());
    }
    inputs
}

/// R65.9-2: an attribute macro that moves across a derive in an attribute edit: the first such
/// pair (the attribute macro, the derive attribute). Each one is on the two sides; the order of
/// the two changes. The attribute macro gets the item before the derive or after it, so the
/// input of the derive can change. `None`: no such pair (a new order of the derives only).
///
/// R70.2-1 (f): `inert` has the last names of the attributes that the compiler keeps on the item with
/// no meaning of its own (the name record): a derive helper attribute (`#[serde(…)]`) and a tool
/// attribute are no macro call. With no record (`None`), only the name list of the built-in
/// attributes decides (R65.4-1).
pub(crate) fn attribute_macro_moves(old: &str, new: &str, inert: Option<&std::collections::BTreeSet<String>>) -> Option<(String, String)> {
    let (old, new) = (split_attributes(old), split_attributes(new));
    let position = |list: &[String], text: &str| list.iter().position(|other| other == text);
    let named = |list: &[String]| -> Vec<(String, String)> {
        list.iter()
            .filter_map(|text| attribute_name(text).map(|name| (name, text.clone())))
            .collect()
    };
    let is_macro = |name: &str| attribute_macro(name) && inert.is_none_or(|kept| !kept.contains(name.rsplit("::").next().unwrap_or(name).trim()));
    let olds = named(&old);
    for (macro_name, macro_text) in olds.iter().filter(|(name, _)| is_macro(name)) {
        for (_, derive_text) in olds.iter().filter(|(name, _)| name == "derive") {
            let (Some(a), Some(b), Some(c), Some(d)) = (
                position(&old, macro_text),
                position(&old, derive_text),
                position(&new, macro_text),
                position(&new, derive_text),
            ) else {
                continue;
            };
            if (a < b) != (c < d) {
                return Some((macro_name.clone(), derive_text.clone()));
            }
        }
    }
    None
}

/// The text of a use of `include_str!`, `include_bytes!`, or `include!` for the spotlight:
/// "`PATH` (`include_str!` in `ITEM`)". `None` for each other use. A path that is not one
/// literal shows as its source text.
fn include_text(call: &str, item: &str) -> Option<String> {
    let name = ["include_str!", "include_bytes!", "include!"]
        .into_iter()
        .find(|name| call.starts_with(&format!("{name}(")))?;
    let argument = call[name.len() + 1..].strip_suffix(')').unwrap_or(&call[name.len() + 1..]).trim();
    let literal = argument
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
        .filter(|path| !path.contains('"'));
    Some(format!("`{}` (`{name}` in `{item}`)", literal.unwrap_or(argument)))
}

/// Why a fact needs the reviewer's attention (design 22.5, rule 4), or `None`.
fn spotlight(
    part: &str,
    anchor: &Anchor,
    edits: &[&Edit],
    before: &Workspace,
    after: &Workspace,
    body_index: &BodyIndex,
    callees: Option<&BTreeMap<String, crate::ItemFacts>>,
) -> Option<String> {
    if part == "qualifiers" {
        let has = |text: &str, word: &str| text.split(' ').any(|t| t == word);
        let edit = edits[0];
        let (old, new) = (edit.text_before.clone().unwrap_or_default(), edit.text_after.clone().unwrap_or_default());
        if ["unsafe", "extern"].iter().any(|word| has(&old, word) != has(&new, word)) {
            return Some("a changed `unsafe` or `extern` qualifier".into());
        }
    }
    if part == "member order"
        && let Some(why) = member_order_spotlight(anchor, before, after, callees)
    {
        return Some(why);
    }
    if part == "trait impl added"
        && let Some((ty, trait_name)) = replaced_derive(&anchor.item, before, after)
    {
        return Some(format!(
            "a hand-written impl of `{trait_name}` replaces the derive on `{ty}`: the behavior can differ"
        ));
    }
    // The compiler calls these traits with no call in the text (probe 7 of batch 5a: a new `Drop`
    // runs at each scope end of the type, and the MIR of the callers does not change).
    if part.starts_with("trait impl") {
        let inner = anchor.item.split_once("::impl ").map_or("", |(_, inner)| inner);
        let trait_name = inner.split_once(" as ").map_or("", |(_, t)| {
            t.trim_end_matches('>').rsplit("::").next().unwrap_or("").split('<').next().unwrap_or("")
        });
        if semilla_core::names::is_implicit_trait(trait_name) {
            return Some(format!(
                "an implicit call: the compiler calls `{trait_name}` with no call in the text, so the MIR of the callers does not show the change ({} (the traits that the compiler calls with no call); the compiled mode: the MIR of the drop glue and of each method call)",
                semilla_core::names::NAME_LIST
            ));
        }
    }
    if part == "attribute"
        && let Some(why) = attribute_spotlight(edits, before, after)
    {
        return Some(why);
    }
    // A fact in a function that no checked configuration compiles.
    if body_index.available {
        let function = after
            .items
            .get(&anchor.item)
            .is_some_and(|item| item.kind == ItemKind::Fn && item.body.is_some());
        if function && !body_index.has_body(&anchor.item) {
            return Some(INACTIVE.into());
        }
    }
    None
}

/// The spotlight of a new order of the members of an enum: a cast or an attribute reads the order.
fn member_order_spotlight(
    anchor: &Anchor,
    before: &Workspace,
    after: &Workspace,
    callees: Option<&BTreeMap<String, crate::ItemFacts>>,
) -> Option<String> {
    // A cast (`as`) reads the discriminant value of the enum (batch 5e). The MIR facts of the
    // "after" bodies give the casts.
    let mut readers: Vec<&String> = callees
        .into_iter()
        .flatten()
        .filter(|(_, facts)| facts.casts.contains(&anchor.item))
        .map(|(item, _)| item)
        .collect();
    readers.sort();
    if let Some(first) = readers.first() {
        let more = if readers.len() > 1 {
            format!(" and {} more", readers.len() - 1)
        } else {
            String::new()
        };
        return Some(format!(
            "an order change in an enum whose discriminant value a cast (`as`) reads (in `{first}`{more})"
        ));
    }
    // R65.3-3: a derive, an attribute macro, or `#[repr]` reads the order. The cast text
    // above is more exact, so it comes first.
    let item = after.items.get(&anchor.item).or_else(|| before.items.get(&anchor.item));
    if let Some(why) = item.and_then(|item| order_reader(&item.attrs.join(" "))) {
        return Some(why);
    }
    None
}

/// The spotlight of a changed attribute: an attribute macro that moves across a derive, or a
/// changed attribute that is not known as harmless.
fn attribute_spotlight(edits: &[&Edit], before: &Workspace, after: &Workspace) -> Option<String> {
    // R65.9-2: an attribute macro that moves across a derive changes the input of the
    // derive. A new order of the derives only changes no derived impl (the decision of the
    // user, 2026-11-25), so it has no spotlight.
    // The text of the move goes before the text of each other changed attribute.
    let called = crate::records::inert_attributes(
        [before, after],
        [
            edits.first().and_then(|edit| edit.before.as_ref()),
            edits.first().and_then(|edit| edit.after.as_ref()),
        ],
    );
    let moved = edits.iter().find_map(|edit| attribute_macro_moves(edit.text_before.as_deref().unwrap_or(""), edit.text_after.as_deref().unwrap_or(""), called.as_ref())).map(|(name, derive)| {
        format!("an attribute macro moves across a derive (`#[{name}]`, `{derive}`): the macro gets the item before the derive or after it, so the input of the derive can change")
    });
    let with_move = |text: String| {
        Some(match &moved {
            Some(moved) => format!("{moved}; {text}"),
            None => text,
        })
    };
    // An allow list (invariant I3): each attribute that is not known as harmless needs a
    // reason. A deny list misses the next attribute.
    let changed: Vec<String> = edits
        .iter()
        .flat_map(|edit| changed_attributes(edit))
        .filter(|name| !no_spotlight_attribute(name) && !is_lint_tool(name))
        .collect();
    if !changed.is_empty() {
        let mut names = changed.clone();
        names.sort();
        names.dedup();
        let cfg = names.iter().any(|name| name == "cfg" || name == "cfg_attr");
        let text = names.iter().map(|name| format!("`{name}`")).collect::<Vec<_>>().join(", ");
        if names.iter().any(|name| name == "doc(test)") {
            return with_move(if names.len() == 1 {
                DOC_TEST_SPOTLIGHT.to_string()
            } else {
                format!("{DOC_TEST_SPOTLIGHT}; more changed attributes: {text}")
            });
        }
        return with_move(if cfg {
            format!("a changed `cfg` attribute ({text})")
        } else {
            format!("a changed attribute that can change the behavior: {text}")
        });
    }
    moved
}
