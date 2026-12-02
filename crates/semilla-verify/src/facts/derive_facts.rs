//! The derivation of the facts from the edits that no claim explains: the member items, the
//! parts of paired entities, the forced edits at other sites, and the facts in the order of
//! their first edit.

use std::collections::{BTreeMap, BTreeSet};

use semilla_core::{Anchor, Fact};
use semilla_syntax::{Edit, EditKind, Item, ItemKind, Workspace};

use super::fact_texts::{Shown, fact_text, signature_node_fact, site_groups};
use super::{
    DeriveInput, Derived, HEAD_SPELLING, Key, assoc_label, attribute_description, bounds_form, call_site, changed_attributes, const_parts,
    derive_changed, impl_head_spelling, impl_member, literal_site, long_value_description, members_fact, merge_parameter_renames, owner_of,
    part_category, pattern_site, short, signature_part, spotlight, trait_impl_name, tuple_description, tuple_fields, tuple_owner, uses,
};
use crate::BodyStatus;

/// The parts of the facts: the keys in the order of their first edit, the anchor, the edits,
/// and the texts of each key, and the key of each edit.
struct Parts {
    keys: Vec<Key>,
    entries: BTreeMap<Key, (Anchor, Vec<usize>, Vec<String>)>,
    fact_key: Vec<Option<Key>>,
}

impl Parts {
    /// Gives the edit `index` to the fact of `key`, with a text for the fact.
    fn own(&mut self, index: usize, key: Key, anchor: Anchor, description: String) {
        let keys = &mut self.keys;
        let entry = self.entries.entry(key.clone()).or_insert_with(|| {
            keys.push(key.clone());
            (anchor, Vec::new(), Vec::new())
        });
        entry.1.push(index);
        if !description.is_empty() && !entry.2.contains(&description) {
            entry.2.push(description);
        }
        self.fact_key[index] = Some(key);
    }
}

/// The forced edits at other sites of each fact: the label and the anchor of each site, and the
/// texts of the removed arguments with a possible side effect.
#[derive(Default)]
struct Sites {
    sites: BTreeMap<Key, Vec<(String, Anchor)>>,
    side_effects: BTreeMap<Key, Vec<String>>,
}

/// Derives the facts from the edits that no claim explains.
///
/// # Panics
/// Does not panic: each key of a site is in the part map before the site.
#[must_use]
pub fn derive(input: &DeriveInput<'_>) -> Derived {
    let edits = input.edits;
    let derive = Derive {
        input,
        free: (0..edits.len()).filter(|&i| input.owners[i].is_none()).collect(),
    };
    let mut parts = Parts {
        keys: Vec::new(),
        entries: BTreeMap::new(),
        fact_key: vec![None; edits.len()],
    };
    // 1. The member items that are new or removed (fields and variants), and the trait impls.
    derive.member_items(&mut parts);
    derive.impl_methods(&mut parts);
    // 2. The parts of paired entities.
    derive.entity_parts(&mut parts);
    // A removed and an added parameter of one function with the same type at the same position:
    // one fact "parameter `a` renamed to `b`". The body proof gives the class.
    merge_parameter_renames(
        edits,
        input.before,
        input.after,
        input.renames,
        &mut parts.keys,
        &mut parts.entries,
        &mut parts.fact_key,
    );
    // 3. The forced edits at other sites.
    let sites = derive.forced_sites(&mut parts);
    // 4. The facts, in the order of their first edit.
    derive.facts(parts, &sites)
}

/// The inputs of the derivation, and the edits that no claim explains.
struct Derive<'d, 'a> {
    input: &'d DeriveInput<'a>,
    free: Vec<usize>,
}

impl Derive<'_, '_> {
    /// The member items that are new or removed (fields and variants), and the trait impls.
    fn member_items(&self, parts: &mut Parts) {
        let DeriveInput { edits, before, after, .. } = *self.input;
        for &index in &self.free {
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
                ItemKind::Field | ItemKind::Variant => self.member_fact(index, item, ws, verb, parts),
                ItemKind::Impl if item.path.contains(" as ") => {
                    let key = (item.path.clone(), format!("trait impl {verb}"));
                    let name = trait_impl_name(item);
                    parts.own(
                        index,
                        key,
                        Anchor::item(&item.path),
                        format!("trait impl `{name}` {verb}{}", crate::impl_members_text(item)),
                    );
                }
                _ => {}
            }
        }
    }

    /// The fact of a new or removed field or variant.
    fn member_fact(&self, index: usize, item: &Item, ws: &Workspace, verb: &str, parts: &mut Parts) {
        let DeriveInput {
            edits,
            before,
            after,
            renames,
            ..
        } = *self.input;
        let edit = &edits[index];
        let free = &self.free;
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
            return;
        }
        // A tuple field of a new or removed variant belongs to the variant fact.
        if let Some(tuple) = tuple_owner(&item.path, item.kind).filter(|tuple| !same_change(tuple)) {
            let key = (tuple.clone(), "tuple fields".to_string());
            parts.own(index, key, Anchor::item(&tuple), tuple_description(&tuple, before, after, renames));
            return;
        }
        // A field of a new or removed variant belongs to the variant fact.
        let parent_edit = free
            .iter()
            .find(|&&other| other != index && edits[other].kind == edit.kind && edits[other].item() == Some(owner.as_str()));
        let target = if parent_edit.is_some() { owner.clone() } else { item.path.clone() };
        let key = (target.clone(), format!("member {verb}"));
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
        parts.own(index, key, Anchor::item(&target), description);
    }

    /// The methods of a new or removed trait impl belong to the impl fact.
    fn impl_methods(&self, parts: &mut Parts) {
        let edits = self.input.edits;
        for &index in &self.free {
            let edit = &edits[index];
            if parts.fact_key[index].is_some() || !matches!(edit.kind, EditKind::ItemAdded | EditKind::ItemRemoved) {
                continue;
            }
            let Some(path) = edit.item() else { continue };
            let impl_key = parts.keys.iter().find(|(entity, part)| {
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
                let anchor = Anchor::item(&key.0);
                parts.own(index, key, anchor, String::new());
            }
        }
    }

    /// The parts of paired entities: each edit with no fact yet that changes a part.
    fn entity_parts(&self, parts: &mut Parts) {
        let DeriveInput {
            edits,
            before,
            after,
            renames,
            ..
        } = *self.input;
        for &index in &self.free {
            if parts.fact_key[index].is_some() {
                continue;
            }
            let edit = &edits[index];
            let Some(anchor) = edit.anchor().cloned() else { continue };
            let shown = Shown::of(edit);
            let found = self.part_fact(edit, &anchor, &shown, &parts.keys);
            // Design 51, rule R4: no fact has two equal texts. The fact of a site of a rename
            // that the author did not change says what the old name gives after the step.
            let found = found.map(|(key, text)| match crate::edits::stale_site(renames, after, edit) {
                Some(stale) if text.contains(&shown.old_new()) => (key, text.replace(&shown.old_new(), &stale)),
                _ => (key, text),
            });
            if let Some((key, description)) = found {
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
                parts.own(index, key, anchor, description);
            }
        }
    }

    /// The key and the text of the fact of a part edit, or `None` for an edit of no part.
    fn part_fact(&self, edit: &Edit, anchor: &Anchor, shown: &Shown, keys: &[Key]) -> Option<(Key, String)> {
        let DeriveInput { before, after, renames, .. } = *self.input;
        match edit.kind {
            // [R122-1] An impl header with one head by the compiler: the spelling changes.
            EditKind::Signature if let Some(head) = impl_head_spelling(edit, before, after) => Some((
                (anchor.item.clone(), HEAD_SPELLING.to_string()),
                format!(
                    "{HEAD_SPELLING} of `{}`: {}; one head by the record of the compiler: `{head}` (R122-1)",
                    anchor.item,
                    shown.old_new()
                ),
            )),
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
                Some((
                    (anchor.item.clone(), "visibility".into()),
                    format!(
                        "visibility of `{}`: `{}` → `{}`{api}",
                        anchor.item,
                        side(&shown.before),
                        side(&shown.after)
                    ),
                ))
            }
            // [R123-20] An attribute edit that changes a doc test of the item by the record of
            // rustdoc gets the fact of a doc test (the general pass).
            EditKind::Attrs if crate::facts::doc_test_change(edit).is_some() => None,
            EditKind::Attrs => Some(((anchor.item.clone(), "attribute".into()), attribute_description(&anchor.item, edit))),
            EditKind::Members => members_fact(edit, anchor, renames, keys),
            EditKind::Signature => {
                if let Some(part) = edit.node_after.or(edit.node_before) {
                    return Some(signature_node_fact(edit, anchor, part, shown));
                }
                let item = after.items.get(&anchor.item).or_else(|| before.items.get(&anchor.item));
                signature_part(edit).map(|part| {
                    let key = match tuple_owner(&anchor.item, item.map_or(ItemKind::Other, |i| i.kind)) {
                        Some(tuple) => (tuple, "tuple fields".to_string()),
                        None => (anchor.item.clone(), part.to_string()),
                    };
                    let attributes = matches!(part, "type" | "type and value")
                        .then(|| shown.attribute_words([before.items.get(&anchor.item), after.items.get(&anchor.item)]))
                        .flatten();
                    let text = match (part, const_parts(shown.before.as_deref()), const_parts(shown.after.as_deref())) {
                        ("value", Some((_, old)), Some((_, new))) => long_value_description(&anchor.item, &old, &new)
                            .unwrap_or_else(|| format!("value of `{}` changed: {old} → {new}", anchor.item)),
                        _ => format!("{} of `{}`: {}", attributes.unwrap_or(part), anchor.item, shown.old_new()),
                    };
                    (key, text)
                })
            }
            _ => None,
        }
    }

    /// The forced edits at other sites (design 22.6, F1 and F2). A site must have exactly the
    /// forced edit (F6). A call site needs the MIR callee list as the evidence that it calls the
    /// changed function; without it, the site stays uncovered.
    fn forced_sites(&self, parts: &mut Parts) -> Sites {
        let DeriveInput {
            edits,
            before,
            after,
            callees,
            renames,
            ..
        } = *self.input;
        let mut sites = Sites::default();
        let syntax_calls = self.syntax_calls();
        for &index in &self.free {
            if parts.fact_key[index].is_some() {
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
            let (keys, part_map) = (&parts.keys, &parts.entries);
            let found = match (edit.node_before, edit.node_after) {
                (Some("call" | "method_call"), Some("call" | "method_call")) => call_site(&old_text, &new_text, keys, part_map, edits, before, after)
                    .filter(|(key, _, _)| {
                        // The evidence: the MIR of the site calls the changed function.
                        // A call to another crate of the workspace is in the external calls (D4).
                        let function = key.0.split('/').next().unwrap_or("");
                        callees
                            .and_then(|map| map.get(&new_anchor.item))
                            .is_some_and(|facts| facts.callees.iter().chain(&facts.externals).any(|c| c == function))
                            || syntax_calls.get(&new_anchor.item).is_some_and(|calls| calls.contains(function))
                    }),
                (Some("struct"), Some("struct")) => literal_site(&old_text, &new_text, keys, after, before),
                (Some("pattern"), Some("pattern")) => pattern_site(&old_text, &new_text, keys).map(|(key, label)| (key, label, None)),
                _ => None,
            };
            if let Some((key, label, effect)) = found {
                parts.fact_key[index] = Some(key.clone());
                parts.entries.get_mut(&key).unwrap().1.push(index);
                sites.sites.entry(key.clone()).or_default().push((label, new_anchor.clone()));
                if let Some(effect) = effect {
                    sites.side_effects.entry(key).or_default().push(format!("`{effect}` at `{new_anchor}`"));
                }
            }
        }
        sites
    }

    /// Phase 1 has no MIR callee list. In the new protocol (`syntax_sites`), the syntax call graph
    /// groups the call sites under their fact for the display. The class stays pending, and phase 2 uses the MIR list.
    fn syntax_calls(&self) -> BTreeMap<String, BTreeSet<String>> {
        let DeriveInput {
            after,
            body_index,
            callees,
            syntax_sites,
            ..
        } = *self.input;
        if !(syntax_sites && callees.is_none() && !body_index.available) {
            return BTreeMap::new();
        }
        let graph = semilla_syntax::graph::workspace_graph(after, &BTreeMap::new(), &BTreeMap::new());
        let mut calls: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for edge in graph.edges.iter().filter(|e| e.kind == semilla_core::view::GraphEdgeKind::Call) {
            calls.entry(edge.from.clone()).or_default().insert(edge.to.clone());
        }
        calls
    }

    /// The facts, in the order of their first edit, with the affected bodies (F5) and the class,
    /// then the file facts and the manifest facts (design 23).
    /// Since design 44, a changed body with symbol data gets its owners from the element rules and
    /// the symbol links, not from F5 (a type fact owned each body that named its type).
    fn facts(&self, parts: Parts, sites: &Sites) -> Derived {
        let DeriveInput {
            step,
            edits,
            before,
            after,
            bodies,
            body_index,
            ..
        } = *self.input;
        let changed: Vec<(String, String)> = bodies
            .iter()
            .filter(|b| !matches!(b.status, BodyStatus::Equal { .. }))
            .filter(|b| !(matches!(b.status, BodyStatus::Different { .. }) && b.elements.as_ref().is_some_and(|diff| !diff.no_symbols)))
            .map(|b| (b.name.clone(), body_index.item_of(b).unwrap_or_else(|| b.name.clone())))
            .collect();
        let mut attributed = BTreeSet::new();
        let mut facts = Vec::new();
        let mut index_of: BTreeMap<Key, usize> = BTreeMap::new();
        for key in &parts.keys {
            let fact = self.fact_of_key(key, &parts.entries[key], &changed, sites, facts.len());
            attributed.extend(fact.affected.iter().cloned());
            index_of.insert(key.clone(), facts.len());
            facts.push(fact);
        }
        let mut fact_of: Vec<Option<usize>> = parts
            .fact_key
            .into_iter()
            .map(|key| key.and_then(|key| index_of.get(&key).copied()))
            .collect();
        // The file facts and the manifest facts (design 23).
        let unowned: Vec<usize> = self.free.iter().copied().filter(|&i| fact_of[i].is_none()).collect();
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

    /// The fact of one key: its text, its category, its spotlight, its affected bodies, and its
    /// sites. `number` is the count of the facts before it.
    fn fact_of_key(&self, key: &Key, part: &(Anchor, Vec<usize>, Vec<String>), changed: &[(String, String)], sites: &Sites, number: usize) -> Fact {
        let DeriveInput {
            step,
            edits,
            before,
            after,
            body_index,
            callees,
            ..
        } = *self.input;
        let (anchor, edit_indexes, descriptions) = part;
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
        if let Some(effects) = sites.side_effects.get(key) {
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
        let groups = site_groups(sites.sites.get(key));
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
        let declaration_note = self.declaration_note(key, anchor, first, edit_indexes);
        let warning_attribute = self.warning_attribute(key, part, declaration_note.is_some());
        Fact {
            expanded: Vec::new(),
            kind: None,
            state: None,
            template: None,
            cases: Vec::new(),
            source: Vec::new(),
            check: String::new(),
            check_head: 0,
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
            id: format!("f{}", number + 1),
            at: Some(anchor.clone()),
            file: first.file.clone(),
            part: key.1.clone(),
            description: fact_text(key, descriptions, declaration_note.as_deref(), warning_attribute),
            status: "derived".into(),
            // The category comes from the part of the declaration (design 35). The compare
            // result comes later, from the bodies of the fact.
            category: part_category(&key.1, descriptions, edit_indexes.iter().any(|&i| derive_changed(&edits[i]))),
            compare: crate::Compare::default(),
            pair_bodies: None,
            affected,
            spotlight: spotlight_why.is_some(),
            rust_code: false,
            file_cause: false,
            spotlight_why,
            reason: step.reasons.get(&place).cloned(),
            sites: groups,
            // Design 54.7: the fact text has the full sides, so no content repeats them.
            content: None,
            equal_sites,
            note: None,
        }
    }

    /// A changed `must_use` or `deprecated` attribute changes the warnings of a different
    /// crate that uses the item. The MIR of the workspace does not show this (batch 6a, A1).
    fn warning_attribute(&self, key: &Key, part: &(Anchor, Vec<usize>, Vec<String>), has_note: bool) -> bool {
        let DeriveInput { edits, before, after, .. } = *self.input;
        let (anchor, edit_indexes, _) = part;
        let first = &edits[edit_indexes[0]];
        key.1 == "attribute"
            && (assoc_label(first).is_none() || has_note)
            && edit_indexes.iter().any(|&i| {
                changed_attributes(&edits[i])
                    .iter()
                    .any(|name| name == "must_use" || name == "deprecated")
            })
            && [before, after]
                .into_iter()
                .any(|tree| matches!(crate::declaration_reach(tree, &anchor.item), crate::Reach::Yes | crate::Reach::Unseen(_)))
    }

    /// The public API note of a declaration change.
    /// A declaration change and the code of a different crate (batch 6a, A1). An equal MIR
    /// of the workspace proves nothing about a crate that Semilla does not compile. A new
    /// or removed member changes the API of its owner type.
    fn declaration_note(&self, key: &Key, anchor: &Anchor, first: &Edit, edit_indexes: &[usize]) -> Option<String> {
        let DeriveInput { edits, before, after, .. } = *self.input;
        let api_item = if key.1.starts_with("member ") {
            owner_of(&key.0)
        } else {
            anchor.item.clone()
        };
        let (_, declaration_note) = crate::declaration_api_change(&key.1, &api_item, before, after);
        // An associated constant or type, a trait impl, and a `derive` list (design 36.2).
        match () {
            () if impl_member(first).is_some() || assoc_label(first).is_some() => {
                let name = key.0.rsplit("::").next().unwrap_or("");
                crate::assoc_api_note(&anchor.item, name, before, after)
            }
            () if key.1.starts_with("trait impl") => crate::impl_api_note(&anchor.item, before, after),
            () if key.1 == "attribute" && edit_indexes.iter().any(|&i| derive_changed(&edits[i])) => {
                crate::derive_api_note(&anchor.item, before, after)
            }
            () => declaration_note,
        }
    }
}
