//! The causes of a stopped proof and the new uses of a changed body (`Opaque::apply`).

use std::collections::BTreeSet;

use semilla_syntax::Item;

use super::{Hard, Opaque, Tok, idents, last_name, leaves, plain_path, short, token_diff};

impl Opaque<'_> {
    /// The causes of a stopped proof, for the note of a fact with no spotlight.
    pub(super) fn stop_causes(&self, new: &Item, old: Option<&Item>, [old_names, new_names]: [&Hard; 2]) -> Vec<String> {
        // The cause, for the note of a fact with no spotlight (batch 5u): each hard
        // name of the two texts. A stop with no hard name has a general cause.
        let mut causes: Vec<String> = Vec::new();
        for (side, item, names) in [(1, Some(new), &new_names), (0, old, &old_names)] {
            let Some(item) = item else { continue };
            for name in names.text.keys().chain(names.expanded.keys()) {
                let text = self.cause_text(side, item, name).map(|text| format!("`{name}` ({text})"));
                causes.extend(text.filter(|text| !causes.contains(text)));
            }
        }
        // A stop with no hard name: the entries of the driver name the type or the
        // item (batch 7b, part 4.1). A cause with no name gives no note: the text
        // "code that a `cfg` attribute can change" said nothing that a reader can check.
        if causes.is_empty() {
            let stop_uses = self.stop_uses.borrow();
            for (side, item) in [(1, Some(new)), (0, old)] {
                let Some(item) = item else { continue };
                for text in stop_uses[side].get(&item.path).into_iter().flatten() {
                    if !causes.contains(text) {
                        causes.push(text.clone());
                    }
                }
            }
        }
        if causes.is_empty() {
            let module = self.module(&new.path);
            let path = plain_path(&new.path);
            if let Some(glob) = self
                .globs
                .iter()
                .find(|glob| path.starts_with(&format!("{glob}::")) || self.sees(&module, glob))
            {
                causes.push(format!(
                    "`{glob}` (a module with names that the build configuration selects, and Semilla cannot list them)"
                ));
            }
        }
        causes
    }

    /// The uses that the new text of the body `path` adds: the hard names, the soft names, the
    /// items under `cfg`, the opaque types, and the type aliases of a different crate.
    pub(super) fn new_uses(&self, path: &str, new: &Item, old: Option<&Item>, [old_names, new_names]: [&Hard; 2]) -> Vec<String> {
        let count = |item: &Item, name: &str| idents(&item.text).filter(|word| *word == name).count();
        let mut uses: Vec<String> = Vec::new();
        // The hard names in the changed tokens of the new text: a use that the edit puts
        // in the place of an old use has the same count. A token is changed if it is not
        // in a longest common sequence of the old tokens and the new tokens (batch 5p).
        let new_toks = self.toks(&new.text);
        let old_toks = old.map(|old| self.toks(&old.text));
        let same = |a: &Tok, b: &Tok| a.word == b.word && a.member == b.member && a.qual == b.qual && a.prefix == b.prefix;
        let changed: Vec<bool> = match &old_toks {
            Some(old_toks) => token_diff(old_toks, &new_toks, same).1,
            None => vec![true; new_toks.len()],
        };
        let changed_toks = || new_toks.iter().zip(&changed).filter(|(_, changed)| **changed).map(|(tok, _)| tok);
        let touched: BTreeSet<&str> = changed_toks().filter(|tok| self.reads(new, tok)).map(|tok| tok.word.as_str()).collect();
        for (name, new_count) in &new_names.text {
            if *new_count > old_names.text.get(name).copied().unwrap_or(0) || touched.contains(name.as_str()) {
                uses.extend(self.cause_text(1, new, name).map(|text| format!("`{name}` ({text})")));
            }
        }
        // The hard names of the expanded code (batch 5p). A name from an expansion is a
        // part of its macro call: it is changed code if a token of a call of that macro is
        // changed (also a token that the edit removes), or if the new expanded code has
        // the name more times. `None`: each call is changed.
        let changed_macros: Option<BTreeSet<String>> = match (old.and_then(|old| leaves(&old.text)), leaves(&new.text)) {
            (Some(old_leaves), Some(new_leaves)) => {
                let (old_changed, new_changed) = token_diff(&old_leaves, &new_leaves, |a, b| a.0 == b.0);
                let of = |leaves: &[(String, Option<String>)], changed: &[bool]| -> Vec<String> {
                    leaves
                        .iter()
                        .zip(changed)
                        .filter(|(_, changed)| **changed)
                        .filter_map(|(leaf, _)| leaf.1.clone())
                        .collect()
                };
                Some(of(&old_leaves, &old_changed).into_iter().chain(of(&new_leaves, &new_changed)).collect())
            }
            _ => None,
        };
        let changed_words: BTreeSet<&str> = changed_toks().map(|tok| tok.word.as_str()).collect();
        for (name, (new_count, macros)) in &new_names.expanded {
            if uses.iter().any(|text| text.starts_with(&format!("`{name}` ("))) {
                continue;
            }
            let more = *new_count > old_names.expanded.get(name).map_or(0, |(count, _)| *count);
            let in_change = macros.iter().any(|mac| match mac {
                Some(mac) => changed_macros.as_ref().is_none_or(|changed| mac == "?" || changed.contains(mac)),
                None => changed_words.contains(name.as_str()),
            });
            if more || in_change {
                uses.extend(self.cause_text(1, new, name).map(|text| format!("`{name}` ({text})")));
            }
        }
        let named = |name: &str| new_names.text.contains_key(name) || new_names.expanded.contains_key(name);
        for (name, text) in &self.soft {
            if !named(name) && count(new, name) > old.map_or(0, |old| count(old, name)) && short(new) != *name {
                uses.push(text.clone());
            }
        }
        // A new use of an item that the configuration selects, by the compiler.
        let cfg_uses = self.cfg_uses.borrow();
        let old_cfg = old.and_then(|old| cfg_uses[0].get(&old.path));
        for item in cfg_uses[1].get(path).into_iter().flatten() {
            let name = last_name(item);
            if !old_cfg.is_some_and(|old| old.contains(item))
                && !self.inside(1, path, item)
                && !self.covered[1].contains(item)
                && !uses.iter().any(|text| text.starts_with(&format!("`{name}` (")))
            {
                uses.push(format!("`{name}` ({})", self.node_text.get(item).map_or("under `cfg`", String::as_str)));
            }
        }
        // A new use of an opaque type, by the compiler.
        let type_uses = self.type_uses.borrow();
        let old_types = old.and_then(|old| type_uses[0].get(&old.path));
        for text in type_uses[1].get(path).into_iter().flatten() {
            let start = text.split(" (").next().unwrap_or(text);
            if !old_types.is_some_and(|old| old.contains(text)) && !uses.iter().any(|known| known.starts_with(&format!("{start} ("))) {
                uses.push(text.clone());
            }
        }
        // A new type alias of a crate outside the workspace.
        let aliases = self.aliases.borrow();
        let old_aliases = old.and_then(|old| aliases[0].get(&old.path));
        for alias in aliases[1].get(path).into_iter().flatten() {
            if !old_aliases.is_some_and(|old| old.contains(alias)) {
                uses.push(format!("`{alias}` (a type alias of a different crate)"));
            }
        }
        uses
    }
}
