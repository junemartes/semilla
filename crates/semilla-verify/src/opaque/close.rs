//! The names that get their meaning from a hard name (`Opaque::close`): an import of it, an
//! item with an alias of it in the signature, a type with a field of an opaque type.

use std::collections::{BTreeSet, HashMap};

use semilla_syntax::{Item, ItemKind};

use super::{
    Form, Opaque, Place, Tok, direct_words, holdable, idents, impl_parts, last_name, member_values, members, module_of, own_cfg, plain, plain_path,
    segments, short, tokens, use_leaves,
};

/// The values of the associated constants and the associated types of each `impl` and each
/// trait, with their tokens, by the address of the item.
type MemberValues = HashMap<usize, Vec<(String, bool, Vec<Tok>)>>;

/// The type sets that decide if a type with a dependent field is held or opaque.
struct HoldSets<'s> {
    owners: &'s BTreeSet<String>,
    calm: &'s BTreeSet<String>,
    shadow: &'s BTreeSet<String>,
    droppers: &'s BTreeSet<String>,
}

/// The new names of one round of the loop of `Opaque::close`.
#[derive(Default)]
struct Round<'a> {
    /// The name, the text of the cause, true for an alias item, and the scope.
    new: Vec<(String, String, bool, (Place, Form))>,
    new_types: Vec<&'a Item>,
    new_names: Vec<String>,
    new_hold: Vec<&'a Item>,
    new_globs: Vec<String>,
}

impl Round<'_> {
    fn is_empty(&self) -> bool {
        self.new.is_empty() && self.new_hold.is_empty() && self.new_types.is_empty() && self.new_names.is_empty() && self.new_globs.is_empty()
    }
}

impl<'a> Opaque<'a> {
    /// Adds the names that get their meaning from a hard name: an import of it, an item with
    /// an alias of it in the signature, a type with a field of an opaque type. The loop
    /// stops when no name is new.
    pub(super) fn close(
        &mut self,
        alias: &mut BTreeSet<String>,
        owners: &BTreeSet<String>,
        calm: &BTreeSet<String>,
        shadow: &BTreeSet<String>,
        droppers: &BTreeSet<String>,
    ) {
        let sets = HoldSets {
            owners,
            calm,
            shadow,
            droppers,
        };
        let values = self.member_values();
        loop {
            let round = self.close_round(&values, alias, &sets);
            if round.is_empty() {
                break;
            }
            self.add_round(round, alias);
        }
        // A type in the two sets is opaque.
        let both: Vec<String> = self.hold.intersection(&self.types).cloned().collect();
        for path in both {
            self.hold.remove(&path);
        }
        self.hold_names = self.hold.iter().map(|path| last_name(path).to_string()).collect();
    }

    /// The values of the associated constants and the associated types, with their tokens.
    fn member_values(&self) -> MemberValues {
        let [before, after] = self.sides;
        let mut values = MemberValues::new();
        for item in [before, after].into_iter().flat_map(|ws| ws.items.values()) {
            let under_cfg = self.roots.iter().any(|side| side.contains_key(&item.path));
            if matches!(item.kind, ItemKind::Impl | ItemKind::Trait) && !under_cfg {
                let found: Vec<(String, bool, Vec<Tok>)> = member_values(item)
                    .into_iter()
                    .map(|(name, is_type, text)| (name, is_type, self.widen(&tokens(&text, &self.macros), &text)))
                    .collect();
                if !found.is_empty() {
                    values.insert(std::ptr::from_ref::<Item>(item) as usize, found);
                }
            }
        }
        values
    }

    /// The new names of one round: each item of the two sides, in order.
    fn close_round(&self, values: &MemberValues, alias: &BTreeSet<String>, sets: &HoldSets) -> Round<'a> {
        let [before, after] = self.sides;
        let mut round = Round::default();
        for item in [before, after].into_iter().flat_map(|ws| ws.items.values()) {
            if let Some(found) = values.get(&(std::ptr::from_ref::<Item>(item) as usize)) {
                self.round_member_values(item, found, &mut round);
            }
            match item.kind {
                ItemKind::Use if !own_cfg(item, &self.shadow) => self.round_use(item, &mut round),
                ItemKind::Fn | ItemKind::Const | ItemKind::Static | ItemKind::Type | ItemKind::Trait => {
                    self.round_signature(item, alias, &mut round);
                }
                ItemKind::Struct | ItemKind::Enum => self.round_type(item, alias, sets, &mut round),
                // An `impl` under `cfg` has the rule of its kind: its members, or the
                // coarse rule. Its header adds no input.
                ItemKind::Impl if self.roots.iter().any(|side| side.contains_key(&item.path)) => {}
                ItemKind::Impl => self.round_impl(item, alias, &mut round),
                _ => {}
            }
        }
        round
    }

    /// The scope of the members of an `impl` or a trait item.
    fn owner_scope(&self, item: &Item) -> (Place, Form) {
        let last = segments(&item.path).last().copied().unwrap_or("");
        let owner = format!("{}::{}", plain_path(&module_of(item)), plain(last).trim_start_matches("impl ").trim());
        self.member_scope.get(&owner).cloned().unwrap_or((Place::Any, Form::Any))
    }

    /// The value of an associated constant or an associated type: a hard name in the value
    /// makes the member hard. A body that reads the member has no token of the value.
    fn round_member_values(&self, item: &Item, found: &[(String, bool, Vec<Tok>)], round: &mut Round<'a>) {
        let scope = if item.kind == ItemKind::Trait {
            (Place::Any, Form::Member)
        } else {
            self.owner_scope(item)
        };
        for (member, is_type, toks) in found {
            if self.known(member, &scope) {
                continue;
            }
            // For a type, only a name that a macro call can give counts here: the
            // compiler gives the type to each body that uses it.
            if let Some(source) = toks
                .iter()
                .find(|tok| tok.word != *member && (!*is_type || tok.via) && self.reads(item, tok))
                .map(|tok| tok.word.clone())
            {
                round
                    .new
                    .push((member.clone(), format!("its value uses `{source}`"), *is_type, scope.clone()));
            }
        }
    }

    /// A `use` of a hard name: each leaf of the import, and the module of a glob import.
    fn round_use(&self, item: &Item, round: &mut Round<'a>) {
        let Some(source) = self.first_hit(item, &item.text, &|_| true) else {
            return;
        };
        let module = self.module(&item.path);
        let scope = (Place::Module(module.clone()), Form::Path);
        let (leaves, glob) = use_leaves(&item.text);
        round.new.extend(
            leaves
                .into_iter()
                .filter(|leaf| !self.known(leaf, &scope))
                .map(|leaf| (leaf, format!("a `use` of `{source}`"), true, scope.clone())),
        );
        if glob && !self.globs.contains(&module) {
            // A path `module::name` can mean a name of the glob import.
            round.new.push((
                last_name(&module).to_string(),
                format!("a glob `use` of `{source}`"),
                false,
                (Place::Any, Form::Prefix),
            ));
            round.new_globs.push(module);
        }
    }

    /// A function, a constant, a static, a type alias, or a trait with a hard name in its
    /// signature, or a constant or a static with a hard name in its value.
    fn round_signature(&self, item: &Item, alias: &BTreeSet<String>, round: &mut Round<'a>) {
        let name = short(item);
        let in_alias = |word: &str| alias.contains(word);
        let scope = self.scope(item);
        if self.known(&name, &scope) {
            return;
        }
        let source = self.first_hit(item, &item.signature, &in_alias).or_else(|| {
            // A type that the signature hides (`impl Trait`): the text of the
            // item gives the type. An alias with one definition: only a hard
            // name in its target makes it hard. The compiler gives the target
            // type to each body that uses the alias, so a target with a part
            // under `cfg` gets the type rule in that body.
            let alias_item = item.kind == ItemKind::Type;
            let hidden = alias_item || idents(&item.signature).any(|word| word == "impl");
            // The body of a function has the list of the driver for its macro
            // calls: a macro with no known expansion does not count here.
            let is_fn = item.kind == ItemKind::Fn;
            hidden
                .then(|| {
                    self.wide(&item.text)
                        .iter()
                        .find(|tok| {
                            !(is_fn && tok.wild()) && (self.reads(item, tok) || (!alias_item && tok.word != name && self.type_hit(item, tok, true)))
                        })
                        .map(|tok| tok.word.clone())
                })
                .flatten()
        });
        if let Some(source) = source {
            round
                .new
                .push((name.clone(), format!("its signature uses `{source}`"), item.kind == ItemKind::Type, scope));
            return;
        }
        // The value of a constant or a static. A body that reads the constant gets its value,
        // and the body has no token of the initializer. A hard name in the initializer makes
        // the constant hard. The names that a macro call can give count.
        if matches!(item.kind, ItemKind::Const | ItemKind::Static) {
            let found = self
                .wide(&item.text)
                .iter()
                .find(|tok| tok.word != name && self.reads(item, tok))
                .map(|tok| tok.word.clone());
            if let Some(source) = found {
                round.new.push((name.clone(), format!("its value uses `{source}`"), false, scope));
            }
        }
    }

    /// A struct or an enum with a field of a type that the configuration selects: a held
    /// type, or an opaque type.
    fn round_type(&self, item: &'a Item, alias: &BTreeSet<String>, sets: &HoldSets, round: &mut Round<'a>) {
        let name = short(item);
        let in_alias = |word: &str| alias.contains(word);
        let path = plain_path(&item.path);
        if self.types.contains(&path) {
            return;
        }
        // A field of a type that the configuration selects: the layout and
        // the drop code are opaque. A name behind a pointer does not count.
        let direct = direct_words(item);
        // A name that a macro call can give has no known place in the
        // declaration: the type is then opaque.
        let wide = self.wide(&item.text);
        let through: Option<String> = wide
            .iter()
            .find(|tok| tok.via && (self.reads(item, tok) || self.type_hit(item, tok, true)))
            .map(|tok| tok.word.clone());
        let mut dependent: BTreeSet<String> = wide
            .iter()
            .filter(|tok| !tok.via && tok.word != name && direct.as_ref().is_none_or(|direct| direct.contains(&tok.word)))
            .filter(|tok| (in_alias(&tok.word) && self.reads(item, tok)) || self.type_hit(item, tok, true))
            .map(|tok| tok.word.clone())
            .collect();
        dependent.extend(through.clone());
        if dependent.is_empty() && !sets.owners.contains(&path) {
            return;
        }
        if through.is_none() && holdable(item, &dependent, sets.calm, sets.shadow, sets.droppers) {
            if !self.hold.contains(&path) {
                round.new_hold.push(item);
            }
        } else {
            let source = dependent.iter().next().cloned().unwrap_or_else(|| "cfg".to_string());
            round.new_types.push(item);
            round
                .new
                .push((name.clone(), format!("its declaration uses `{source}`"), false, self.scope(item)));
        }
    }

    /// An `impl` with a hard name in its header: the type of the workspace that it is for, or
    /// else its members.
    fn round_impl(&self, item: &Item, alias: &BTreeSet<String>, round: &mut Round<'a>) {
        let [before, after] = self.sides;
        let in_alias = |word: &str| alias.contains(word);
        let Some(source) = self.first_hit(item, &item.signature, &in_alias).or_else(|| self.unpinned(item)) else {
            return;
        };
        let scope = self.owner_scope(item);
        let parts = impl_parts(item);
        let local = parts
            .head
            .clone()
            .filter(|head| scope.0 == Place::Type(head.clone()) && self.defined.iter().any(|path| last_name(path) == head));
        match local {
            // An `impl` for a type of the workspace: the type is opaque.
            Some(head) => {
                if !self.type_names.contains(&head) || self.defined.iter().any(|path| last_name(path) == head && !self.types.contains(path)) {
                    round.new_names.push(head.clone());
                    for other in [before, after]
                        .into_iter()
                        .flat_map(|ws| ws.items.values())
                        .filter(|other| matches!(other.kind, ItemKind::Struct | ItemKind::Enum) && short(other) == head)
                    {
                        round
                            .new
                            .push((head.clone(), format!("an `impl` uses `{source}`"), false, self.scope(other)));
                    }
                }
            }
            None => round.new.extend(
                members(item)
                    .into_iter()
                    .filter(|(_, member)| !self.known(member, &scope))
                    .map(|(kind, member)| (member, format!("an `impl` uses `{source}`"), kind == "type", scope.clone())),
            ),
        }
    }

    /// Adds the new names of a round, in the order of their kinds.
    fn add_round(&mut self, round: Round<'a>, alias: &mut BTreeSet<String>) {
        for item in round.new_hold {
            self.hold.insert(plain_path(&item.path));
            self.hold_names.insert(short(item));
        }
        for item in round.new_types {
            self.opaque_item(item);
        }
        for name in round.new_names {
            self.opaque_name(&name);
        }
        self.globs.extend(round.new_globs);
        for (name, text, alias_item, scope) in round.new {
            self.add(&name, &text, None, scope);
            if alias_item {
                alias.insert(name);
            }
        }
    }
}
