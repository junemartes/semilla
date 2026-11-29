//! The rules of a root under `cfg` by its kind (`Opaque::new`): a field or a variant, a `use`,
//! an item of a kind with no rule, and each other item. Then the counts of the definitions and
//! the loop that closes the hard names.

use std::collections::BTreeSet;

use semilla_syntax::{Item, ItemKind, Workspace};

use super::build::all_items;
use super::roots::{Build, SideRoots};
use super::{
    Attr, Form, Opaque, PRELUDE_FNS, Place, STD_TYPES, WORDS, attr_of, compact, header, idents, last_name, members, plain, plain_attrs, plain_path,
    segments, short, trait_names, use_leaves, use_sources,
};

impl<'a> Build<'a> {
    /// Applies the rule of a root by its kind.
    pub(super) fn root_item(&mut self, roots: &SideRoots<'a>, item: &'a Item, name: &str, exempt: Option<&String>) {
        let by_cfg_attr = !item.attrs.iter().any(|attr| compact(attr).replace(' ', "").starts_with("#[cfg("));
        // The text names the attribute with its condition: the first attribute that selects
        // code and that the checked configurations do not cover.
        let attr = item
            .attrs
            .iter()
            .find(|attr| matches!(attr_of(attr), Some(Attr::Select | Attr::Derive(_))))
            .or_else(|| item.attrs.iter().find(|attr| matches!(attr_of(attr), Some(Attr::Free))))
            .map_or_else(
                || if by_cfg_attr { "`cfg_attr`".to_string() } else { "`cfg`".to_string() },
                |attr| format!("`{}`", compact(attr).replace('`', "").chars().take(80).collect::<String>()),
            );
        let attr = attr.as_str();
        match item.kind {
            ItemKind::Field | ItemKind::Variant => self.field_root(roots.ws, item, name, attr, exempt),
            ItemKind::Use => self.use_root(item, attr, exempt),
            ItemKind::Other => {
                self.opaque.facts.some = true;
                self.opaque.facts.any = true;
                // An item of a kind with no rule: each word of its signature.
                for word in idents(&item.signature).filter(|word| !WORDS.contains(word)) {
                    self.opaque.add(word, &format!("under {attr}"), None, (Place::Any, Form::Any));
                    self.alias.insert(word.to_string());
                }
            }
            // A macro: the source rule reads its definition at each call.
            ItemKind::Macro => {}
            _ => self.cfg_root(roots.side, item, name, [attr, &format!("under {attr}")], exempt, by_cfg_attr),
        }
    }

    /// A field or a variant under `cfg`.
    fn field_root(&mut self, ws: &Workspace, item: &Item, name: &str, attr: &str, exempt: Option<&String>) {
        self.opaque.facts.fields = true;
        let what = if item.kind == ItemKind::Field { "field" } else { "variant" };
        // The owner: the struct, or the enum of the variant.
        let owner = item
            .path
            .rsplit_once(if item.kind == ItemKind::Field { "." } else { "::" })
            .map_or("", |(owner, _)| owner);
        let is_type = |found: &&Item| matches!(found.kind, ItemKind::Struct | ItemKind::Enum);
        let found = ws
            .items
            .get(owner)
            .filter(is_type)
            .or_else(|| owner.rsplit_once("::").and_then(|(parent, _)| ws.items.get(parent)).filter(is_type));
        // The name selects the field or the variant only with a value of the type. The loop of
        // `Opaque::close` decides between the hold set and the opaque types.
        if let Some(found) = found {
            self.opaque.add(
                name,
                &format!("a {what} under {attr}"),
                exempt.cloned(),
                (Place::Type(short(found)), Form::Any),
            );
            self.owners.insert(plain_path(&found.path));
        } else {
            self.opaque
                .add(name, &format!("a {what} under {attr}"), exempt.cloned(), (Place::Any, Form::Any));
            for part in segments(owner).iter().rev().take(2) {
                let part = plain(part).to_string();
                self.opaque.opaque_name(&part);
                self.opaque.add(&part, &format!("a {what} under {attr}"), None, (Place::Any, Form::Any));
            }
        }
    }

    /// The members of the local traits and the known members of a trait with the name `leaf`,
    /// as names of the bodies of the module.
    fn trait_members(&mut self, leaf: &str, attr: &str, exempt: Option<&String>, module: &str) {
        let local: Vec<String> = all_items(self.opaque.sides)
            .filter(|other| other.kind == ItemKind::Trait && short(other) == leaf)
            .flat_map(members)
            .map(|(_, member)| member)
            .collect();
        let known = trait_names(leaf).into_iter().flatten().map(std::string::ToString::to_string);
        for member in local.into_iter().chain(known) {
            self.opaque.add(
                &member,
                &format!("a `use` of a trait under {attr}"),
                exempt.cloned(),
                (Place::Module(module.to_string()), Form::Member),
            );
        }
    }

    /// A `use` under `cfg`.
    fn use_root(&mut self, item: &Item, attr: &str, exempt: Option<&String>) {
        let module = self.opaque.module(&item.path);
        let (mut leaves, mut glob) = use_leaves(&item.text);
        self.opaque.facts.some = true;
        self.opaque.facts.any |= glob;
        // A trait with a new name (`use tr::Sup as S`, `use tr::Sup as _`) gives its methods
        // too.
        let sources = use_sources(&item.text);
        leaves.extend(sources.iter().filter(|source| !leaves.contains(source)).cloned().collect::<Vec<_>>());
        for leaf in leaves {
            if sources.contains(&leaf) {
                self.trait_members(&leaf, attr, exempt, &module);
                glob |= leaf.starts_with(char::is_uppercase)
                    && !all_items(self.opaque.sides).any(|other| other.kind == ItemKind::Trait && short(other) == leaf)
                    && trait_names(&leaf).is_none()
                    && !STD_TYPES.contains(&leaf.as_str());
                continue;
            }
            self.opaque.add(
                &leaf,
                &format!("a `use` under {attr}"),
                exempt.cloned(),
                (Place::Module(module.clone()), Form::Path),
            );
            // A trait gives its methods to each body of the module.
            self.trait_members(&leaf, attr, exempt, &module);
            // A name that can be a trait with methods that Semilla cannot list.
            glob |= leaf.starts_with(char::is_uppercase)
                && !self.names.all.contains(&leaf)
                && trait_names(&leaf).is_none()
                && !STD_TYPES.contains(&leaf.as_str());
            self.alias.insert(leaf);
        }
        if glob {
            self.opaque.add(
                last_name(&module),
                &format!("a glob `use` under {attr}"),
                None,
                (Place::Any, Form::Prefix),
            );
            self.opaque.globs.insert(module);
        }
    }

    /// Each other item under `cfg`: a function, a type, a trait, a constant. `texts` is the
    /// attribute and the cause text (`under` and the attribute).
    fn cfg_root(&mut self, side: usize, item: &'a Item, name: &str, texts: [&str; 2], exempt: Option<&String>, by_cfg_attr: bool) {
        let [attr, under] = texts;
        *self.counts.entry(name.to_string()).or_default() += usize::from(side == 1 || !self.opaque.sides[1].items.contains_key(&item.path));
        let scope = self.opaque.scope(item);
        // A call of a function under `cfg` can stay a node if each definition of the path has
        // the same header, and if the name can mean no other item: no import of the name, no
        // glob import, and no function of the prelude. Each definition has only attributes of
        // the allow list: an attribute macro can change the signature.
        let path = plain_path(&item.path);
        let module = self.opaque.module(&item.path);
        let node = item.kind == ItemKind::Fn
            && matches!(scope, (Place::Module(_), Form::Path))
            && !PRELUDE_FNS.contains(&name)
            && !idents(&item.signature).any(|word| word == "const")
            && !self.opaque.glob_from.contains_key(&module)
            && !self.names.leaves_in.get(&module).is_some_and(|leaves| leaves.contains(name))
            && all_items(self.opaque.sides)
                .filter(|other| plain_path(&other.path) == path)
                .all(|other| other.kind == ItemKind::Fn && header(other) == header(item) && plain_attrs(other));
        if node {
            self.candidates.push((item, under.to_string(), exempt.cloned()));
            self.opaque.exempt.insert(path);
        } else {
            self.opaque.add(name, under, exempt.cloned(), scope);
        }
        if matches!(item.kind, ItemKind::Type | ItemKind::Mod) {
            self.alias.insert(name.to_string());
        }
        if matches!(item.kind, ItemKind::Type | ItemKind::Struct | ItemKind::Enum | ItemKind::Trait) {
            self.opaque.opaque_item(item);
        }
        // A `cfg_attr` with a content that Semilla does not know: it can add an `impl` of each
        // trait.
        if matches!(item.kind, ItemKind::Struct | ItemKind::Enum | ItemKind::Type) && by_cfg_attr {
            self.opaque.facts.some = true;
            self.opaque.facts.any = true;
        }
        if item.kind == ItemKind::Trait {
            self.opaque.facts.of_trait(name, "*");
            // A type that has the trait gives the members with no trait name.
            for (kind, member) in members(item) {
                self.opaque
                    .add(&member, &format!("a trait under {attr}"), exempt.cloned(), (Place::Any, Form::Any));
                if kind == "type" {
                    self.alias.insert(member);
                }
            }
        }
    }

    /// The counts of the definitions, then the loop that closes the hard names and the call
    /// nodes.
    pub(super) fn finish(mut self, calm: &BTreeSet<String>) -> Opaque<'a> {
        // "2 definitions under `cfg`" for a name with more than one root.
        for (item, text, _) in &mut self.candidates {
            if let Some(count) = self.counts.get(&short(item)).filter(|count| **count > 1) {
                *text = format!("{count} definitions, one {text}");
            }
            self.opaque.node_text.insert(plain_path(&item.path), text.clone());
        }
        for (name, count) in std::mem::take(&mut self.counts) {
            if count > 1 {
                for cause in self
                    .opaque
                    .hard
                    .get_mut(&name)
                    .into_iter()
                    .flatten()
                    .filter(|cause| cause.text.starts_with("under "))
                {
                    cause.text = format!("{count} definitions, one {}", cause.text);
                }
            }
        }
        let Build {
            mut opaque,
            names,
            shadow,
            mut alias,
            owners,
            candidates,
            ..
        } = self;
        opaque.close(&mut alias, &owners, calm, &shadow, &names.droppers);
        // A call node is not sound if the header of the function can have a different meaning
        // in a different configuration, or if its module has names that Semilla cannot list.
        // Then the name is hard.
        loop {
            let failed: Vec<usize> = candidates
                .iter()
                .enumerate()
                .filter(|(_, (item, _, _))| {
                    let module = opaque.module(&item.path);
                    opaque.exempt.contains(&plain_path(&item.path))
                        && (opaque.globs.iter().any(|glob| opaque.sees(&module, glob))
                            || opaque.wide(&item.signature).iter().any(|tok| {
                                tok.word != short(item) && (alias.contains(&tok.word) || opaque.reads(item, tok) || opaque.type_hit(item, tok, true))
                            }))
                })
                .map(|(index, _)| index)
                .collect();
            if failed.is_empty() {
                break;
            }
            for index in failed {
                let (item, text, exempt) = &candidates[index];
                opaque.exempt.remove(&plain_path(&item.path));
                let scope = opaque.scope(item);
                opaque.add(&short(item), text, exempt.clone(), scope);
            }
            opaque.close(&mut alias, &owners, calm, &shadow, &names.droppers);
        }
        opaque
    }
}
