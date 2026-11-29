//! The site table of a rename map (design section 51): the decision of each place with an old
//! name, and the counts of the sites of each renamed item.

use std::collections::{BTreeMap, BTreeSet};

use semilla_syntax::sites::{Place, PlaceKind, places};
use semilla_syntax::{Item, ItemKind, Renames, SiteCount, Workspace};

use super::{Bound, Class, NameKind, Rule, Scope, bound, is_method, name_of, of_kind, texts};

/// The decision of a key: the new name, the indexes of the rules of the count, and true for a
/// sure site.
type Decision = (Option<String>, Vec<usize>, bool);

/// The count of each key of the places of an item, for the words `wanted`.
fn key_counts(item: &Item, wanted: &impl Fn(&str) -> bool) -> BTreeMap<String, usize> {
    let mut out = BTreeMap::new();
    for (text, _) in texts(item) {
        for place in places(text, wanted) {
            *out.entry(place.key()).or_insert(0) += 1;
        }
    }
    out
}

/// The kind and the name of a key of a place: the key with no path before the name.
fn loose_key(key: &str) -> (String, String) {
    (
        key.split(':').next().unwrap_or_default().to_string(),
        key.rsplit(':').next().unwrap_or_default().to_string(),
    )
}

/// The rules of a rename map, by old name. An impl, a use, and a rename with no new last name
/// give no rule.
fn rules_of(items: &BTreeMap<String, String>, before: &Workspace) -> BTreeMap<String, Vec<Rule>> {
    let mut rules: BTreeMap<String, Vec<Rule>> = BTreeMap::new();
    for (old_path, new_path) in items {
        let Some(item) = before.items.get(old_path) else { continue };
        let (old, new) = (name_of(old_path), name_of(new_path));
        if matches!(item.kind, ItemKind::Impl | ItemKind::Use) || old == new || old.is_empty() || new.is_empty() {
            continue;
        }
        rules.entry(old.to_string()).or_default().push(Rule {
            old_path: old_path.clone(),
            new_path: new_path.clone(),
            new: new.to_string(),
            kind: item.kind,
            method: is_method(old_path, before),
        });
    }
    rules
}

/// True if a declaration of `declared` that is not `own` has one of the two `names` and is of
/// the kind.
fn taken(declared: &[(String, String)], workspace: &Workspace, kind: NameKind, names: (&str, &str), own: impl Fn(&str) -> bool) -> bool {
    declared.iter().any(|(name, path)| {
        (name == names.0 || name == names.1) && !own(path) && workspace.items.get(path).is_some_and(|item| of_kind(kind, item, workspace))
    })
}

/// Makes the site table of a rename map (design section 51). Each rule is an entry of
/// `renames.items` with a new last name. The table has the sure sites, and the by-name sites
/// whose name is free.
pub fn resolve(renames: &mut Renames, before: &Workspace, after: &Workspace) {
    let rules = rules_of(&renames.items, before);
    if rules.is_empty() {
        renames.sites = Some(BTreeMap::new());
        return;
    }
    let resolver = Resolver::new(rules, &renames.items, before, after);
    let mut table = Table::default();
    for item in before.items.values().filter(|item| item.kind != ItemKind::Mod) {
        resolver.scan(item, &mut table);
    }
    renames.sites = Some(table.sites);
    renames.counts = table.counts;
    renames.followed = table.followed;
}

/// The rules of a rename map and the two trees.
struct Resolver<'a> {
    rules: BTreeMap<String, Vec<Rule>>,
    new_names: BTreeSet<String>,
    items: &'a BTreeMap<String, String>,
    before: &'a Workspace,
    after: &'a Workspace,
    /// The declarations of each tree with an old name or a new name (rule R2).
    declared_before: Vec<(String, String)>,
    declared_after: Vec<(String, String)>,
}

/// The result of a rename map: the sites of each item, the counts, and the followed references.
#[derive(Default)]
struct Table {
    sites: BTreeMap<String, BTreeMap<String, String>>,
    counts: BTreeMap<String, SiteCount>,
    followed: BTreeMap<String, BTreeMap<String, usize>>,
}

/// The state of the scan of one item of the "before" tree.
struct ItemScan<'a> {
    item: &'a Item,
    scope: Scope<'a>,
    after_item: Option<&'a Item>,
    /// The keys of the new item with an old name, and of the old item with a new name: a
    /// by-name place with such a key did not follow the rename.
    stays: Option<(BTreeMap<String, usize>, BTreeMap<String, usize>)>,
    after_bound: Option<Bound>,
    /// The decision of each key.
    decided: BTreeMap<String, Decision>,
    /// The by-name places that are not sites: the count, and the old paths of the rules.
    open: BTreeMap<String, (usize, Vec<String>)>,
    /// The kind and the name of each place of the new item with a new name (design 54.17).
    new_places: Option<BTreeSet<(String, String)>>,
}

impl<'a> Resolver<'a> {
    fn new(rules: BTreeMap<String, Vec<Rule>>, items: &'a BTreeMap<String, String>, before: &'a Workspace, after: &'a Workspace) -> Self {
        let new_names: BTreeSet<String> = rules.values().flatten().map(|rule| rule.new.clone()).collect();
        let declared = |workspace: &Workspace| -> Vec<(String, String)> {
            workspace
                .items
                .values()
                .filter(|item| !matches!(item.kind, ItemKind::Use | ItemKind::Impl))
                .map(|item| (name_of(&item.path).to_string(), item.path.clone()))
                .filter(|(name, _)| rules.contains_key(name) || new_names.contains(name.as_str()))
                .collect()
        };
        let (declared_before, declared_after) = (declared(before), declared(after));
        Self {
            rules,
            new_names,
            items,
            before,
            after,
            declared_before,
            declared_after,
        }
    }

    fn wanted_old(&self, word: &str) -> bool {
        self.rules.contains_key(word)
    }

    fn wanted_new(&self, word: &str) -> bool {
        self.new_names.contains(word)
    }

    /// True if no other declaration of the kind has the old name or the new name.
    fn is_free(&self, kind: NameKind, old: &str, rules: &[&Rule]) -> bool {
        let Some(new) = rules.first().map(|rule| rule.new.as_str()) else {
            return false;
        };
        if rules.iter().any(|rule| rule.new != new) {
            return false;
        }
        !taken(&self.declared_before, self.before, kind, (old, new), |path| {
            rules.iter().any(|rule| rule.old_path == path)
        }) && !taken(&self.declared_after, self.after, kind, (old, new), |path| {
            rules.iter().any(|rule| rule.new_path == path)
        })
    }

    /// Adds the sites and the counts of the places of an item to the table.
    fn scan(&self, item: &'a Item, table: &mut Table) {
        let item_texts = texts(item);
        if !self
            .rules
            .keys()
            .any(|name| item_texts.iter().any(|(text, _)| text.contains(name.as_str())))
        {
            return;
        }
        let mut scan = ItemScan {
            item,
            scope: Scope::new(item, self.before),
            after_item: self.after.items.get(self.items.get(&item.path).unwrap_or(&item.path)),
            stays: None,
            after_bound: None,
            decided: BTreeMap::new(),
            open: BTreeMap::new(),
            new_places: None,
        };
        for (text, member) in item_texts {
            for place in places(text, &|word| self.wanted_old(word)) {
                let Some(list) = self.rules.get(&place.name) else { continue };
                let key = place.key();
                if !scan.decided.contains_key(&key) {
                    let decision = match scan.scope.classify(&place, list) {
                        Class::Never | Class::Other => (None, Vec::new(), false),
                        Class::Sure(index) => (Some(list[index].new.clone()), vec![index], true),
                        Class::ByName(kind) => self.by_name(&mut scan, &place, &key, list, kind),
                    };
                    scan.decided.insert(key.clone(), decision);
                }
                self.record(&mut scan, table, &place, &key, member, list);
            }
        }
        self.count_open(scan, table);
    }

    /// The decision of a by-name place: a site only if the name is free.
    fn by_name(&self, scan: &mut ItemScan<'a>, place: &Place, key: &str, list: &[Rule], kind: NameKind) -> Decision {
        let candidates: Vec<usize> = (0..list.len())
            .filter(|&index| match kind {
                NameKind::Method => list[index].method,
                NameKind::Field => list[index].kind == ItemKind::Field,
                NameKind::Path => !matches!(list[index].kind, ItemKind::Field | ItemKind::Macro),
                NameKind::Macro => list[index].kind == ItemKind::Macro,
                NameKind::Any => true,
            })
            .collect();
        let chosen: Vec<&Rule> = candidates.iter().map(|&index| &list[index]).collect();
        let mut is_free = self.is_free(kind, &place.name, &chosen);
        let new = chosen.first().map_or_default(|rule| rule.new.clone());
        // A local of the body with the old name or the new name counts.
        let bare = matches!(&place.kind, PlaceKind::Path { qualifier: Some(qualifier), .. } if qualifier.is_empty());
        if is_free && (place.opaque || bare) {
            let after_item = scan.after_item;
            let after_bound = scan.after_bound.get_or_insert_with(|| after_item.map_or_default(bound));
            let old_bound = scan.scope.bound();
            is_free = !((place.opaque && old_bound.names.contains(&place.name))
                || old_bound.names.contains(&new)
                || after_bound.names.contains(&new)
                || after_bound.names.contains(&place.name));
        }
        // A by-name place that keeps its name is not a site (rule R4).
        if is_free {
            let (after_item, item) = (scan.after_item, scan.item);
            let (kept, early) = scan.stays.get_or_insert_with(|| {
                (
                    after_item.map_or_default(|item| key_counts(item, &|word| self.wanted_old(word))),
                    key_counts(item, &|word| self.wanted_new(word)),
                )
            });
            let new_key = format!("{}{new}", &key[..key.len() - place.name.len()]);
            is_free = !kept.contains_key(key) && !early.contains_key(&new_key);
        }
        if is_free {
            (Some(new), candidates, false)
        } else {
            (None, candidates, false)
        }
    }

    /// Adds the decision of a place to the table: a site with its counts, or an open place.
    fn record(&self, scan: &mut ItemScan<'a>, table: &mut Table, place: &Place, key: &str, member: bool, list: &[Rule]) {
        let (new, indexes, is_sure) = scan.decided[key].clone();
        // The member list of an impl or a trait names each method again: no count.
        let counted = !(member && place.kind == PlaceKind::Decl);
        match new {
            Some(new) => {
                table
                    .sites
                    .entry(scan.item.path.clone())
                    .or_default()
                    .insert(key.to_string(), new.clone());
                for &index in indexes.iter().filter(|_| counted) {
                    let count = table.counts.entry(list[index].old_path.clone()).or_default();
                    if is_sure {
                        count.sure += 1;
                    } else {
                        count.by_name += 1;
                    }
                    if place.kind != PlaceKind::Decl && self.follows(scan, key, &new) {
                        *table
                            .followed
                            .entry(list[index].old_path.clone())
                            .or_default()
                            .entry(scan.item.path.clone())
                            .or_default() += 1;
                    }
                }
            }
            None if !indexes.is_empty() => {
                let entry = scan
                    .open
                    .entry(key.to_string())
                    .or_insert_with(|| (0, indexes.iter().map(|&index| list[index].old_path.clone()).collect()));
                entry.0 += 1;
            }
            None => {}
        }
    }

    /// True if a reference follows the rename: the new item has the new name at a place of the
    /// same kind. The path before the name can have a new name too, so the compare does not use
    /// it.
    fn follows(&self, scan: &mut ItemScan<'a>, key: &str, new: &str) -> bool {
        let after_item = scan.after_item;
        let found = scan.new_places.get_or_insert_with(|| {
            after_item
                .map_or_default(|item| key_counts(item, &|word| self.wanted_new(word)))
                .keys()
                .map(|key| loose_key(key))
                .collect()
        });
        found.contains(&(loose_key(key).0, new.to_string()))
    }

    /// Adds the count of the changed by-name places that the rename does not have.
    fn count_open(&self, scan: ItemScan<'a>, table: &mut Table) {
        if scan.open.is_empty() {
            return;
        }
        let kept = scan.after_item.map_or_default(|item| key_counts(item, &|word| self.wanted_old(word)));
        for (key, (old_count, paths)) in scan.open {
            let changed = old_count.saturating_sub(kept.get(&key).copied().unwrap_or(0));
            for path in paths {
                table.counts.entry(path).or_default().own += changed;
            }
        }
    }
}
