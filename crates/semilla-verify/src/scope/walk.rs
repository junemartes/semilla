//! The walk of the scope of a property claim over the facts of the items.

use std::collections::{BTreeMap, BTreeSet};

use semilla_syntax::Workspace;

use super::{Scope, is_plain, is_std, local_crates, origin};
use crate::ItemFacts;

/// Computes the scope of a property claim on `root`. `reached` is the function and its callees
/// by the syntax.
pub fn scope(root: &str, reached: &BTreeSet<String>, facts: &BTreeMap<String, ItemFacts>, after: &Workspace) -> Scope {
    let mut walk = ScopeWalk {
        facts,
        after,
        local: local_crates(after),
        scope: Scope {
            items: reached.clone(),
            ..Scope::default()
        },
        types: BTreeSet::new(),
        drops: BTreeSet::new(),
        gaps: BTreeSet::new(),
        indirect: BTreeMap::new(),
        type_from: BTreeMap::new(),
        drop_from: BTreeMap::new(),
        todo: reached.iter().cloned().collect(),
        done: BTreeSet::new(),
    };
    loop {
        while let Some(current) = walk.todo.pop() {
            walk.visit(&current);
        }
        // The trait impls of the reached types, and the `Drop` impls of the dropped types.
        for (name, found) in facts {
            walk.impl_body(name, found);
        }
        if walk.todo.is_empty() {
            break;
        }
    }
    walk.drop_gaps();
    walk.param_gaps(root);
    walk.attribute_gaps();
    walk.finish()
}

/// The state of the walk: the scope, the reached types, and the gaps.
struct ScopeWalk<'a> {
    facts: &'a BTreeMap<String, ItemFacts>,
    after: &'a Workspace,
    /// The crates of the workspace.
    local: BTreeSet<String>,
    scope: Scope,
    /// The workspace types that go to the code of another crate.
    types: BTreeSet<String>,
    /// The dropped workspace types.
    drops: BTreeSet<String>,
    gaps: BTreeSet<String>,
    /// The count of each kind of indirect call.
    indirect: BTreeMap<String, usize>,
    /// The first body that sends a type to the code of another crate.
    type_from: BTreeMap<String, String>,
    /// The first body that drops a type.
    drop_from: BTreeMap<String, String>,
    todo: Vec<String>,
    done: BTreeSet<String>,
}

impl ScopeWalk<'_> {
    /// Adds an item to the scope with the item before it on the route.
    fn reach(&mut self, item: &str, current: &str) {
        if self.scope.items.insert(item.to_string()) {
            self.scope.from.insert(item.to_string(), (current.to_string(), String::new()));
            self.todo.push(item.to_string());
        }
    }

    /// Reads the facts of one item: its calls, its types, its drops, its constants, and its
    /// indirect calls.
    fn visit(&mut self, current: &str) {
        if !self.done.insert(current.to_string()) {
            return;
        }
        let facts = self.facts;
        let Some(found) = facts.get(current) else {
            if self.after.items.get(current).is_some_and(|item| item.body.is_some()) {
                self.gaps.insert(format!("`{current}` has no MIR"));
            }
            return;
        };
        for callee in &found.callees {
            self.reach(callee, current);
        }
        for call in &found.externals {
            self.external(call, found, current);
        }
        for (path, krate) in &found.reach_types {
            self.reach_type(path, krate, current);
        }
        for (path, krate) in &found.drop_types {
            self.drop_type((path, krate), found, current);
        }
        for (path, krate) in &found.const_types {
            self.const_gap(path, krate, current);
        }
        for call in &found.indirect {
            let kind = call.split(" (in `").next().unwrap_or(call).to_string();
            *self.indirect.entry(kind).or_default() += 1;
        }
    }

    /// A call to a function outside the crate of the item.
    fn external(&mut self, call: &String, found: &ItemFacts, current: &str) {
        let (krate, def) = origin(call, &found.origins);
        if self.after.items.contains_key(call.as_str()) || self.facts.contains_key(call.as_str()) {
            // A function of another crate of the workspace.
            self.reach(call, current);
        } else if self.local.contains(&krate) && !is_std(&krate) {
            self.gaps.insert(format!("`{call}` (a function of the workspace) has no MIR"));
        } else {
            self.scope.externals.entry(call.clone()).or_insert((krate, def, current.to_string()));
        }
    }

    /// A type whose value goes to the code of another crate.
    fn reach_type(&mut self, path: &String, krate: &String, current: &str) {
        if self.local.contains(krate) && !is_std(krate) {
            self.types.insert(path.clone());
            self.type_from.entry(path.clone()).or_insert_with(|| current.to_string());
        } else if is_std(krate) {
            if !is_plain(path) {
                self.gaps.insert(format!(
                    "a value of `{path}` goes to the code of another crate, and it can hold code that Semilla does not see"
                ));
            }
        } else {
            self.gaps.insert(format!("the trait impls of `{path}` (the crate `{krate}`)"));
        }
    }

    /// A type that the item drops.
    fn drop_type(&mut self, (path, krate): (&String, &String), found: &ItemFacts, current: &str) {
        if self.local.contains(krate) && !is_std(krate) {
            self.drops.insert(path.clone());
            self.drop_from.entry(path.clone()).or_insert_with(|| current.to_string());
        } else if krate == "std" {
            let scope = &mut self.scope;
            scope.std_drops.entry(path.clone()).or_insert(current.to_string());
            match found.drop_calls.get(path).filter(|_| !found.drop_real.contains(path)) {
                Some(call) => {
                    scope.std_drop_calls.entry(path.clone()).or_insert((call.clone(), current.to_string()));
                }
                None => {
                    scope.std_drop_real.insert(path.clone());
                }
            }
        } else {
            self.gaps.insert(format!("the destructor of `{path}` (the crate `{krate}`)"));
        }
    }

    /// A type of a static or a constant that can hold code.
    fn const_gap(&mut self, path: &str, krate: &str, current: &str) {
        match (path, is_std(krate)) {
            ("dyn", _) if krate.is_empty() => {
                self.gaps.insert(format!("a static or a constant in `{current}` holds a trait object"));
            }
            ("fn", _) if krate.is_empty() => {
                self.gaps
                    .insert(format!("a static or a constant in `{current}` holds a function pointer"));
            }
            (_, true) if !is_plain(path) => {
                self.gaps.insert(format!(
                    "a static or a constant in `{current}` holds a value of `{path}`, and it can hold code that Semilla does not see"
                ));
            }
            _ => {}
        }
    }

    /// The `Drop` impl of a dropped type, or a trait impl of a reached type, joins the scope.
    fn impl_body(&mut self, name: &String, found: &ItemFacts) {
        let scope = &mut self.scope;
        if scope.items.contains(name) {
            return;
        }
        if let Some(ty) = found.drop_of.iter().find(|ty| self.drops.contains(*ty)) {
            scope.items.insert(name.clone());
            scope.drop_bodies.insert(name.clone());
            scope.why.insert(name.clone(), format!("the code can drop a value of `{ty}`"));
            scope.from.insert(
                name.clone(),
                (
                    self.drop_from.get(ty).cloned().unwrap_or_default(),
                    format!("the drop of a value of `{ty}`"),
                ),
            );
            self.todo.push(name.clone());
        } else if let Some(ty) = found.impl_of.iter().find(|ty| self.types.contains(*ty)) {
            scope.items.insert(name.clone());
            scope.through_impls.insert(name.clone());
            scope
                .why
                .insert(name.clone(), format!("a trait impl of `{ty}`, which goes to the code of another crate"));
            scope.from.insert(
                name.clone(),
                (
                    self.type_from.get(ty).cloned().unwrap_or_default(),
                    format!("a generic function of a different crate → each trait impl of `{ty}`"),
                ),
            );
            self.todo.push(name.clone());
        }
    }

    /// A dropped workspace type must have its `Drop` body in the facts.
    fn drop_gaps(&mut self) {
        let facts = self.facts;
        for ty in &self.drops {
            if !facts.values().any(|found| found.drop_of.contains(ty)) {
                self.gaps.insert(format!("the `Drop` impl of `{ty}` has no MIR"));
            }
        }
    }

    /// The values that come from the outside: the parameters of the function.
    fn param_gaps(&mut self, root: &str) {
        let Some(found) = self.facts.get(root) else { return };
        for (path, krate) in &found.param_types {
            match (path.as_str(), is_std(krate)) {
                ("dyn", _) if krate.is_empty() => {
                    self.gaps
                        .insert(format!("a parameter of `{root}` is or holds a trait object: the caller gives its code"));
                }
                ("fn", _) if krate.is_empty() => {
                    self.gaps.insert(format!(
                        "a parameter of `{root}` is or holds a function pointer: the caller gives its code"
                    ));
                }
                (_, true) if !is_plain(path) => {
                    self.gaps.insert(format!(
                        "a parameter of `{root}` holds a value of `{path}`, and it can hold code that Semilla does not see"
                    ));
                }
                _ => {}
            }
        }
    }

    /// A global allocator or a panic handler in the workspace runs with no call in the MIR.
    fn attribute_gaps(&mut self) {
        let attributes = [
            ("global_allocator", "each allocation runs its code"),
            ("panic_handler", "each panic runs its code"),
        ];
        let after = self.after;
        let found = after
            .items
            .values()
            .flat_map(|item| attributes.iter().map(move |(attr, what)| (item, attr, what)))
            // `#[global_allocator]`, and the same attribute in `#[cfg_attr(…)]` or `#[unsafe(…)]`.
            .filter(|(item, attr, _)| {
                item.attrs
                    .iter()
                    .any(|a| a.split(|c: char| !(c.is_alphanumeric() || c == '_')).any(|word| word == **attr))
            });
        for (item, attr, what) in found {
            self.gaps.insert(format!(
                "the workspace has a `#[{attr}]` (`{}`): {what}, and Semilla does not follow it",
                item.path
            ));
        }
    }

    /// The scope with its gaps: the kinds of indirect calls first, then the other gaps.
    fn finish(self) -> Scope {
        let mut scope = self.scope;
        scope.gaps = self
            .indirect
            .into_iter()
            .map(|(kind, count)| if count == 1 { kind } else { format!("{kind} ({count} places)") })
            .chain(self.gaps)
            .collect();
        scope
    }
}
