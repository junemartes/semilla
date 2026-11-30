//! [R110.6-1] The path of an item by its definition (design 110): an item with the same path in
//! the old tree and in the new tree is one item. The path of an inherent method is the path of
//! its self type and its name, not the module of its `impl` block or its file.

use semilla_syntax::{ItemKind, Workspace};

use super::{Candidate, module_of, name, owner, target_in};

/// The depth of the `use` lines that the resolve of a self type follows.
const USE_DEPTH: usize = 4;

/// One version of the step: its item tree.
pub(crate) struct OwnPaths<'a> {
    tree: &'a Workspace,
}

impl<'a> OwnPaths<'a> {
    pub(crate) fn new(tree: &'a Workspace) -> OwnPaths<'a> {
        OwnPaths { tree }
    }

    /// The path of the item `path` by its definition. An inherent method whose self type is no
    /// item of the module of its `impl` block (the block is in a child module, with a `use` line
    /// of the type) gets the path of the type that the module resolves; each other item keeps
    /// its path.
    pub(crate) fn of(&self, path: &str) -> String {
        self.method_path(path).unwrap_or_else(|| path.to_string())
    }

    /// [R110.6-2] The name of the compiled body of the item `path`. The compiler names a method
    /// of an inherent `impl` block that is not in the module of its self type by the module of
    /// the block: `MODULE::<impl TYPE>::NAME`. Each other item has its path as its name.
    pub(crate) fn compiled(&self, path: &str) -> String {
        let Some(own) = self.method_path(path) else {
            return path.to_string();
        };
        let module = module_of(path, self.tree).unwrap_or_else(|| owner(path));
        format!("{module}::<impl {}>::{}", owner(&own), name(path))
    }

    /// [R110.6-3] The self type of a method of an inherent impl or of a trait impl
    /// (`m::<Cart as Total>::total` gives `m::Cart`): the type that the module of the block
    /// resolves. `None` for an item that is no method of a struct or an enum of the tree.
    pub(crate) fn owner_type(&self, path: &str) -> Option<String> {
        if self.tree.items.get(path).is_none_or(|item| item.kind != ItemKind::Fn) {
            return None;
        }
        let own = self.of(path);
        let module = module_of(&own, self.tree)?;
        let rest = owner(&own).strip_prefix(module)?.strip_prefix("::")?;
        let type_name = rest
            .strip_prefix('<')
            .and_then(|inner| inner.split_once(" as "))
            .map_or(rest, |(type_name, _)| type_name);
        if !type_name.chars().all(|c| c.is_alphanumeric() || c == '_') {
            return None;
        }
        let found = target_in(module, type_name, self.tree, USE_DEPTH)?;
        self.tree
            .items
            .get(&found)
            .is_some_and(|item| matches!(item.kind, ItemKind::Struct | ItemKind::Enum))
            .then_some(found)
    }

    /// The self type of a method by its definition: the type of its `impl` block that the
    /// module of the block resolves. `None` for an item that is no method of a type.
    fn self_type(&self, path: &str) -> Option<String> {
        let own = self.of(path);
        let self_type = owner(&own);
        self.tree
            .items
            .get(self_type)
            .is_some_and(|item| matches!(item.kind, ItemKind::Struct | ItemKind::Enum))
            .then(|| self_type.to_string())
    }

    fn method_path(&self, path: &str) -> Option<String> {
        let item = self.tree.items.get(path).filter(|item| item.kind == ItemKind::Fn)?;
        let self_type = owner(&item.path);
        let module = module_of(&item.path, self.tree)?;
        if self_type == module || path.contains('<') || self.tree.items.contains_key(self_type) {
            return None;
        }
        let type_name = self_type.strip_prefix(module)?.strip_prefix("::")?;
        if type_name.contains("::") {
            return None;
        }
        let found = target_in(module, type_name, self.tree, USE_DEPTH)?;
        let is_type = self
            .tree
            .items
            .get(&found)
            .is_some_and(|item| matches!(item.kind, ItemKind::Struct | ItemKind::Enum));
        is_type.then(|| format!("{found}::{}", name(path)))
    }
}

/// [R110.6-1] The pairs by path of the removed and the added items: a removed function and an
/// added function with one path by their definition are one item (a move of the item). A pair
/// by path needs no similar text: the body can change too.
pub(crate) fn path_pairs(before: &Workspace, after: &Workspace, removed: &[(&str, ItemKind)], added: &[(&str, ItemKind)]) -> Vec<Candidate> {
    let (old_paths, new_paths) = (OwnPaths::new(before), OwnPaths::new(after));
    let new_own: Vec<(String, &str)> = added
        .iter()
        .filter(|(_, kind)| *kind == ItemKind::Fn)
        .map(|(path, _)| (new_paths.of(path), *path))
        .collect();
    removed
        .iter()
        .filter(|(_, kind)| *kind == ItemKind::Fn)
        .filter_map(|(old, _)| {
            let own = old_paths.of(old);
            let mut same = new_own.iter().filter(|(path, _)| *path == own);
            match (same.next(), same.next()) {
                (Some((_, new)), None) => Some(Candidate {
                    old: (*old).to_string(),
                    new: (*new).to_string(),
                    op: "move-item",
                }),
                _ => None,
            }
        })
        .collect()
}

/// [R110.6-1] True when a removed method and an added method are methods of two different types
/// that each version has: the method goes to another type, so the two are no pair of one item
/// (a negative case of the pair by path).
pub(crate) fn other_types(old: &str, new: &str, before: &Workspace, after: &Workspace) -> bool {
    let (old_type, new_type) = (OwnPaths::new(before).self_type(old), OwnPaths::new(after).self_type(new));
    match (old_type, new_type) {
        (Some(a), Some(b)) => a != b && after.items.contains_key(&a) && before.items.contains_key(&b),
        _ => false,
    }
}

/// [R110.6-1] True when a pair is one item by its path, with equal visibility and an equal
/// signature: the pair is no change of the public API.
pub(crate) fn one_item(old: &str, new: &str, before: &Workspace, after: &Workspace) -> bool {
    let (Some(a), Some(b)) = (before.items.get(old), after.items.get(new)) else {
        return false;
    };
    OwnPaths::new(before).of(old) == OwnPaths::new(after).of(new) && a.vis == b.vis && a.signature == b.signature
}
