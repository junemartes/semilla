//! The edit facts (design 24.2, rules 1 to 3): each edit that no claim and no type-level fact
//! explains gets a derived fact.
//!
//! - The shape rules of the hints and the checkers of the old ops are the machinery. The fact text
//!   uses the words of the op: "added early exit `…`", "changed literal `200` → `170`".
//! - An edit with no exact shape gets the general fact "changed NODE: `A` → `B`".
//! - Each edit is its own fact with its text and its category (design 35). The compare result
//!   comes later, from the MIR compare. An equal compare never hides the text of an edit.
//! - Only a rename of a local variable folds the edits of its body under one fact. A moved
//!   statement, an extracted variable, and an inlined variable (design 41) are one fact each.
//!   A moved statement has the category of its statement form; a variable has `move`.

use semilla_core::{Anchor, Category, Compare, Fact};
use semilla_syntax::Workspace;

/// The type change of a fact: the old type, the new type, and the text of each site. `None` for a
/// fact with another change (a new name, two different type changes, a text with a cut).
fn type_change(fact: &Fact) -> Option<(String, String, Vec<String>)> {
    let at = fact.at.as_ref()?;
    // The note of a public API change is not a part of the type change (batch 6a, A1).
    let fact = &Fact {
        description: api_note(&fact.description).0.to_string(),
        ..fact.clone()
    };
    // The two sides of "`old` → `new`". A side with a backtick is not one text; a side with a
    // cut (`…`) can hide a difference.
    let pair = |text: &str| -> Option<(String, String)> {
        let (old, new) = text.strip_prefix('`')?.strip_suffix('`')?.split_once("` → `")?;
        (!old.contains(['`', '…']) && !new.contains(['`', '…']) && old != new).then(|| (old.to_string(), new.to_string()))
    };
    match fact.part.as_str() {
        "type" => {
            let (old, new) = pair(fact.description.strip_prefix(&format!("type of `{}`: ", at.item))?)?;
            // The text of a const or a static has the name and the value.
            let plain = |text: &str| !text.starts_with("const ") && !text.starts_with("static ");
            (plain(&old) && plain(&new)).then(|| (old, new, vec![format!("`{}`", at.item)]))
        }
        "parameter" => {
            let (old, new) = pair(fact.description.strip_prefix(&format!("parameter of `{}` ", at.item))?)?;
            // The name and the type of a parameter text: `id: u32` (a `:` that is not `::`).
            let split = |text: &str| -> Option<(String, String)> {
                let bytes = text.as_bytes();
                let at = (0..bytes.len()).find(|&i| bytes[i] == b':' && bytes.get(i + 1) != Some(&b':') && (i == 0 || bytes[i - 1] != b':'))?;
                Some((text[..at].trim().to_string(), text[at + 1..].trim().to_string()))
            };
            let ((old_name, old_type), (new_name, new_type)) = (split(&old)?, split(&new)?);
            (old_name == new_name).then(|| {
                (
                    old_type.clone(),
                    new_type.clone(),
                    vec![format!("parameter `{old_name}` of `{}`", at.item)],
                )
            })
        }
        "return type" => {
            let (old, new) = pair(fact.description.strip_prefix(&format!("return type of `{}` ", at.item))?)?;
            let (old, new) = (old.strip_prefix("-> ").unwrap_or(&old), new.strip_prefix("-> ").unwrap_or(&new));
            Some((old.to_string(), new.to_string(), vec![format!("return type of `{}`", at.item)]))
        }
        "tuple fields" => {
            let (old, new) = pair(fact.description.strip_prefix(&format!("the tuple fields of `{}` changed: ", at.item))?)?;
            let types = |text: &str| -> Option<Vec<String>> {
                let inner = text.strip_prefix('(')?.strip_suffix(')')?;
                Some(split_types(inner))
            };
            let (old, new) = (types(&old)?, types(&new)?);
            if old.len() != new.len() {
                return None;
            }
            // Each changed position must have the same change.
            let changed: Vec<usize> = (0..old.len()).filter(|&index| old[index] != new[index]).collect();
            let first = *changed.first()?;
            changed
                .iter()
                .all(|&index| old[index] == old[first] && new[index] == new[first])
                .then(|| {
                    (
                        old[first].clone(),
                        new[first].clone(),
                        changed.iter().map(|index| format!("`{}.{index}`", at.item)).collect(),
                    )
                })
        }
        _ => None,
    }
}

/// The text of a fact without the note "(the public API can change: …)" at its end, and the
/// note (batch 6a, A1).
pub(crate) fn api_note(description: &str) -> (&str, Option<&str>) {
    match description.rfind(" (the public API can change: ") {
        Some(at) if description.ends_with(')') => (&description[..at], Some(&description[at..])),
        _ => (description, None),
    }
}

/// Splits a type list at the commas outside brackets (`<>`, `()`, `[]`). An arrow (`->`) is not
/// a bracket.
fn split_types(text: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let (mut depth, mut start, mut previous) = (0i32, 0, ' ');
    for (index, c) in text.char_indices() {
        match c {
            '<' | '(' | '[' => depth += 1,
            '>' if previous == '-' => {}
            '>' | ')' | ']' => depth -= 1,
            ',' if depth == 0 => {
                parts.push(text[start..index].trim().to_string());
                start = index + 1;
            }
            _ => {}
        }
        previous = c;
    }
    if !text[start..].trim().is_empty() {
        parts.push(text[start..].trim().to_string());
    }
    parts
}

/// The text with each whole word `old` replaced by `new`.
fn rename_word(text: &str, old: &str, new: &str) -> String {
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let mut out = String::new();
    let mut current = String::new();
    for c in text.chars().chain([' ']) {
        if word(c) {
            current.push(c);
            continue;
        }
        out.push_str(if current == old { new } else { &current });
        current.clear();
        out.push(c);
    }
    out.pop();
    out
}

/// A renamed `macro_rules` macro (design 37.17). The fact "removed macro `a`" and the fact
/// "added macro `b`" of one module become one `rename` fact if the two definitions are equal
/// after the name change. A call site fact that changes only the name goes under it. The
/// compare result of the rename fact is the worst result of its call sites.
/// A pair with different definitions keeps its facts. A macro with two possible partners
/// keeps its facts.
pub fn fold_macro_renames(facts: &mut Vec<Fact>, before: &Workspace, after: &Workspace) {
    let definition = |fact: &Fact, category: Category, ws: &Workspace| -> Option<(String, String)> {
        let item = ws.items.get(
            &fact
                .at
                .as_ref()
                .filter(|_| fact.category == category && fact.part == "edit" && !fact.spotlight && fact.reason.is_none() && fact.note.is_none())?
                .item,
        )?;
        let path = item.path.strip_suffix('!').filter(|_| crate::owners::is_macro_definition(item))?;
        Some((path.to_string(), item.text.clone()))
    };
    let owner = |path: &str| path.rsplit_once("::").map_or_default(|(owner, _)| owner.to_string());
    let name = |path: &str| path.rsplit("::").next().unwrap_or(path).to_string();
    let removed: Vec<(usize, String, String)> = facts
        .iter()
        .enumerate()
        .filter_map(|(index, fact)| definition(fact, Category::Removed, before).map(|(path, text)| (index, path, text)))
        .collect();
    let added: Vec<(usize, String, String)> = facts
        .iter()
        .enumerate()
        .filter_map(|(index, fact)| definition(fact, Category::Added, after).map(|(path, text)| (index, path, text)))
        .collect();
    let fits = |old: &(usize, String, String), new: &(usize, String, String)| {
        owner(&old.1) == owner(&new.1) && name(&old.1) != name(&new.1) && rename_word(&old.2, &name(&old.1), &name(&new.1)) == new.2
    };
    let mut drop = vec![false; facts.len()];
    for old in &removed {
        let partners: Vec<&(usize, String, String)> = added.iter().filter(|new| fits(old, new)).collect();
        let [new] = partners[..] else { continue };
        if removed.iter().filter(|other| fits(other, new)).count() != 1 {
            continue;
        }
        let (old_name, new_name) = (name(&old.1), name(&new.1));
        let rename = MacroRename { old_name, new_name };
        let sites: Vec<usize> = (0..facts.len()).filter(|index| !drop[*index] && rename.is_site(&facts[*index])).collect();
        rename.fold_sites(facts, old.0, &sites, (&old.1, &new.1));
        for other in sites.into_iter().chain([new.0]) {
            drop[other] = true;
        }
    }
    drop_facts(facts, &drop);
}

/// The two names of one renamed `macro_rules` macro.
struct MacroRename {
    old_name: String,
    new_name: String,
}

impl MacroRename {
    /// A call site is an edit fact of a macro call whose two sides differ only in the name.
    /// A cut of a side is only in a part that is equal on the two sides (`short_texts`).
    fn is_site(&self, fact: &Fact) -> bool {
        let (old_name, new_name) = (self.old_name.as_str(), self.new_name.as_str());
        let Some(at) = fact
            .at
            .as_ref()
            .filter(|_| fact.part == "edit" && !fact.spotlight && fact.reason.is_none() && fact.note.is_none() && fact.sites.is_empty())
        else {
            return false;
        };
        let Some(sides) = fact
            .description
            .strip_suffix(&format!(" at `{at}`"))
            .and_then(|text| text.strip_prefix("changed macro: `"))
            .and_then(|text| text.strip_suffix('`'))
        else {
            return false;
        };
        let parts: Vec<&str> = sides.split("` → `").collect();
        // Design 38.1: a cut text is not enough. The full texts must differ only in the name.
        let full = fact.content.as_deref().is_none_or(|content| {
            let lines: Vec<&str> = content.lines().collect();
            matches!(lines[..], [old, new] if old.strip_prefix("- ").zip(new.strip_prefix("+ ")).is_some_and(|(old, new)| rename_word(old, old_name, new_name) == new))
        });
        full && parts.len() == 2 && parts[0].contains(&format!("{old_name}!")) && rename_word(parts[0], old_name, new_name) == parts[1]
    }

    /// Fold the call site facts `sites` into the fact `target`, the definition of the old name.
    /// The compare result of the fold is the worst result of the sites.
    fn fold_sites(&self, facts: &mut [Fact], target: usize, sites: &[usize], (old_path, new_path): (&str, &str)) {
        let (old_name, new_name) = (self.old_name.as_str(), self.new_name.as_str());
        let anchors: Vec<Anchor> = sites.iter().filter_map(|index| facts[*index].at.clone()).collect();
        let joined = Joined::of(facts, sites);
        let fact = &mut facts[target];
        fact.description = format!("renamed macro `{old_path}` → `{new_path}`");
        fact.category = Category::Rename;
        fact.part = "macro rename".into();
        if !anchors.is_empty() {
            fact.sites = vec![semilla_core::SiteGroup {
                edit: format!("changed macro call `{old_name}!` → `{new_name}!`"),
                sites: anchors,
            }];
        }
        joined.put(fact);
    }
}

/// The compiled results of the members of a fold, joined for the fact that holds them all.
struct Joined {
    /// The worst compare result of the members.
    compare: Compare,
    affected: Vec<String>,
    equal_sites: Vec<String>,
    unsafe_code: bool,
    build_code: Option<usize>,
    other_edits: usize,
    through: std::collections::BTreeMap<String, Vec<String>>,
}

impl Joined {
    /// The joined results of the facts `members`.
    fn of(facts: &[Fact], members: &[usize]) -> Joined {
        let level = |compare: Compare| match compare {
            Compare::NoCode => 0,
            Compare::CodeEqual => 1,
            Compare::NoCompare => 2,
            Compare::CodeDifferent => 4,
            _ => 3,
        };
        let list = |field: fn(&Fact) -> &Vec<String>| {
            let mut all: Vec<String> = members.iter().flat_map(|index| field(&facts[*index]).clone()).collect();
            all.sort();
            all.dedup();
            all
        };
        let affected = list(|fact| &fact.affected);
        let mut equal_sites = list(|fact| &fact.equal_sites);
        // Each body of a site is in one of the two lists.
        equal_sites.retain(|body| !affected.contains(body));
        Joined {
            compare: members
                .iter()
                .map(|index| facts[*index].compare)
                .max_by_key(|compare| level(*compare))
                .unwrap_or(Compare::NoCode),
            affected,
            equal_sites,
            unsafe_code: members.iter().any(|index| facts[*index].unsafe_code),
            build_code: members.iter().find_map(|index| facts[*index].build_code),
            other_edits: members.iter().map(|index| facts[*index].other_edits).max().unwrap_or_default(),
            through: members.iter().fold(std::collections::BTreeMap::new(), |links, index| {
                Self::links(links, &facts[*index].through)
            }),
        }
    }

    /// The symbol links `links` with each link of `more` (design 44): each symbol with the
    /// bodies of the two maps.
    fn links(
        mut links: std::collections::BTreeMap<String, Vec<String>>,
        more: &std::collections::BTreeMap<String, Vec<String>>,
    ) -> std::collections::BTreeMap<String, Vec<String>> {
        for (symbol, bodies) in more {
            let list = links.entry(symbol.clone()).or_default();
            list.extend(bodies.iter().cloned());
            list.sort();
            list.dedup();
        }
        links
    }

    /// [R123-5] The notes of the members. A note that each member has is the note of the folded
    /// fact; else each note names the item of its member, so that a note of one body is not read
    /// as a note of the other bodies.
    fn notes(facts: &[Fact], members: &[usize]) -> Option<String> {
        let first = facts.get(*members.first()?)?.note.as_deref();
        if members.iter().all(|index| facts[*index].note.as_deref() == first) {
            return first.map(str::to_string);
        }
        let mut notes: Vec<String> = Vec::new();
        for fact in members.iter().map(|index| &facts[*index]) {
            let (Some(note), Some(at)) = (fact.note.as_deref(), fact.at.as_ref()) else {
                continue;
            };
            let text = format!("at `{}`: {note}", at.item);
            if !notes.contains(&text) {
                notes.push(text);
            }
        }
        (!notes.is_empty()).then(|| notes.join("; "))
    }

    /// Writes the joined results to the fact that holds the members.
    fn put(self, fact: &mut Fact) {
        fact.compare = self.compare;
        fact.affected = self.affected;
        fact.equal_sites = self.equal_sites;
        fact.unsafe_code |= self.unsafe_code;
        fact.build_code = fact.build_code.or(self.build_code);
        fact.other_edits = fact.other_edits.max(self.other_edits);
        fact.through = Self::links(std::mem::take(&mut fact.through), &self.through);
    }
}

/// Folds equal facts into one fact (design 24.2, the short output). Two edit facts fold when they
/// have the same text (without the place), the same category, and no spotlight. Two body facts
/// fold when they have the same text. Two type facts fold when they have the same type change
/// (trial 4, C5): "type `u32` → `u64` in 8 places: …". The places go to the `sites` of the
/// fact, and the text of a type fold names each place. A fact with a different text or a
/// different category never folds. [R123-5] The compare result of the folded fact is the worst
/// result of its members, with each note and the first branch mark of the members.
/// [R120.4-1] Two facts in the scopes of two different statements never fold: `statement`
/// gives the statement whose scope holds a fact, so an entry that a statement states has only
/// the sites in its scope, and equal code outside it is an entry of its own.
pub fn fold(facts: &mut Vec<Fact>, statement: impl Fn(&Fact) -> Option<usize>) {
    let key = |fact: &Fact| -> Option<(String, String)> {
        if fact.spotlight || fact.reason.is_some() || !fact.sites.is_empty() {
            return None;
        }
        // Design 38.1: the full texts (the content) are a part of the key. Two facts with the
        // same cut text and a different full text stay apart.
        // [R123-5] The key has only data of the syntax and of the intent file: the compare
        // result, its note, and the branch mark of the compiled code are labels of the folded
        // fact (`Joined`), so the full run and the run with no compiled code fold the same facts.
        let class = format!("{:?} {:?} {:?}", fact.category, fact.content, statement(fact));
        if let Some((old, new, _)) = type_change(fact) {
            let text = format!("type `{old}` → `{new}`");
            // Facts with different API notes stay apart (batch 6a, A1).
            return Some((format!("type {class} {text} {}", api_note(&fact.description).1.unwrap_or("")), text));
        }
        let at = fact.at.as_ref()?;
        match fact.part.as_str() {
            "edit" => {
                let text = fact.description.strip_suffix(&format!(" at `{at}`")).unwrap_or(&fact.description);
                Some((format!("edit {class} {text}"), text.to_string()))
            }
            "body" => {
                let text = fact.description.strip_prefix(&format!("`{}`: ", at.item))?;
                let text = text.rsplit_once(", ").map_or(text, |(proof, _)| proof);
                Some((format!("body {class} {text}"), text.to_string()))
            }
            _ => None,
        }
    };
    let mut groups: Vec<(String, String, Vec<usize>)> = Vec::new();
    for (index, fact) in facts.iter().enumerate() {
        let Some((k, text)) = key(fact) else { continue };
        match groups.iter_mut().find(|(g, _, _)| *g == k) {
            Some((_, _, members)) => members.push(index),
            None => groups.push((k, text, vec![index])),
        }
    }
    let mut drop = vec![false; facts.len()];
    for (k, text, members) in groups.iter().filter(|(_, _, m)| m.len() > 1) {
        let first = members[0];
        let anchors: Vec<Anchor> = members.iter().filter_map(|&i| facts[i].at.clone()).collect();
        let joined = Joined::of(facts, members);
        let notes = Joined::notes(facts, members);
        let branches = members.iter().find_map(|&i| facts[i].branches.clone());
        let what = if k.starts_with("body") { "bodies" } else { "site(s)" };
        // A type fold names each place: the fold does not hide a site.
        let places: Vec<String> = if k.starts_with("type ") {
            members
                .iter()
                .filter_map(|&i| type_change(&facts[i]))
                .flat_map(|(_, _, places)| places)
                .collect()
        } else {
            Vec::new()
        };
        let note = if places.is_empty() {
            String::new()
        } else {
            api_note(&facts[first].description).1.unwrap_or("").to_string()
        };
        let fact = &mut facts[first];
        fact.description = if places.is_empty() {
            format!("{} {what}: {text}", members.len())
        } else {
            format!("{text} in {} places: {}{note}", places.len(), places.join(", "))
        };
        fact.sites = vec![semilla_core::SiteGroup {
            edit: text.clone(),
            sites: anchors,
        }];
        joined.put(fact);
        fact.note = notes;
        fact.branches = branches;
        for &other in &members[1..] {
            drop[other] = true;
        }
    }
    drop_facts(facts, &drop);
}

/// Removes the facts with a `drop` mark. Each fact gets its new number.
fn drop_facts(facts: &mut Vec<Fact>, drop: &[bool]) {
    let mut index = 0;
    facts.retain(|_| {
        index += 1;
        !drop[index - 1]
    });
    for (index, fact) in facts.iter_mut().enumerate() {
        fact.id = format!("f{}", index + 1);
    }
}
