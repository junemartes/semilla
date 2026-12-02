//! [R110.6-1] The path of an item by its definition (design 110): an item with the same path in
//! the old tree and in the new tree is one item. [R122-1] The path of an inherent method is the
//! path of its self type and its name, by the record of the compiler: the def path of the method
//! names its impl block, and the record gives the self type and the bounds of the block. The
//! module of the block and its file are no part of the path.

use semilla_core::namerec::Def;
use semilla_syntax::{ItemKind, Workspace};

use super::{Candidate, name};

/// [R122-1] The head of an impl block by the name record of the compiler.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Head {
    /// The def path of the method as the compiler prints it: the name of its compiled body.
    compiled: String,
    /// The self type with its generic arguments (`k::w::W<T>`).
    self_type: String,
    /// The trait of a trait impl with its generic arguments (`k::Roots<u8>`); `None` for an
    /// inherent impl.
    of_trait: Option<String>,
    /// The bounds of the head of the impl block.
    bounds: String,
}

impl Head {
    /// The head of the impl block `block` of the name record, with the compiled name `compiled`.
    /// `None` for a record of a driver with no bounds of an impl, and for a block with no self
    /// type.
    fn of_block(block: &Def, compiled: String) -> Option<Head> {
        let inner = block.trait_ref.as_deref()?.strip_prefix('<')?.strip_suffix('>')?;
        let (self_type, of_trait) = match inner.split_once(" as ") {
            Some((self_type, of_trait)) => (self_type, Some(of_trait.to_string())),
            None => (inner, None),
        };
        Some(Head {
            compiled,
            self_type: self_type.to_string(),
            of_trait,
            bounds: block.bounds.clone()?,
        })
    }

    /// The def path of the self type, with no generic arguments.
    fn type_path(&self) -> &str {
        self.self_type.split('<').next().unwrap_or(&self.self_type)
    }

    /// The text of the head: `impl TYPE`, with ` where BOUNDS` when the head has bounds.
    fn text(&self) -> String {
        let head = match &self.of_trait {
            Some(of_trait) => format!("impl {of_trait} for {}", self.self_type),
            None => format!("impl {}", self.self_type),
        };
        match self.bounds.as_str() {
            "" => head,
            bounds => format!("{head} where {bounds}"),
        }
    }
}

/// [R136-1] True for the kind of an item that an impl block can hold with a value: a function or
/// a constant. Its identity in an inherent impl is its self type and its name.
fn associated(kind: ItemKind) -> bool {
    matches!(kind, ItemKind::Fn | ItemKind::Const)
}

/// One version of the step: its item tree.
pub(crate) struct OwnPaths<'a> {
    tree: &'a Workspace,
}

impl<'a> OwnPaths<'a> {
    pub(crate) fn new(tree: &'a Workspace) -> OwnPaths<'a> {
        OwnPaths { tree }
    }

    /// The path of the item `path` by its definition. [R122-1] An inherent method gets the path
    /// of its self type by the record of the compiler and its name; each other item keeps its
    /// path. With no record of the tree, each item keeps its path: the answer waits for the
    /// build.
    pub(crate) fn of(&self, path: &str) -> String {
        self.method_path(path).unwrap_or_else(|| path.to_string())
    }

    /// [R110.6-2] The name of the compiled body of the item `path`. [R122-1] The compiler names
    /// a method of an inherent block that is not in the module of its self type by the module of
    /// the block (`MODULE::<impl TYPE>::NAME`): such a method has the def path of the name
    /// record. Each other item has its path as its name.
    pub(crate) fn compiled(&self, path: &str) -> String {
        self.head(path)
            .filter(|head| head.of_trait.is_none() && head.compiled.contains("::<impl "))
            .map_or_else(|| path.to_string(), |head| head.compiled)
    }

    /// [R110.6-3] The self type of a method of an inherent impl or of a trait impl
    /// (`m::<Cart as Total>::total` gives `m::Cart`), by the record of the compiler. `None` for
    /// an item that is no method of a struct or an enum of the tree.
    pub(crate) fn owner_type(&self, path: &str) -> Option<String> {
        let head = self.head(path)?;
        self.tree
            .items
            .get(head.type_path())
            .is_some_and(|item| matches!(item.kind, ItemKind::Struct | ItemKind::Enum))
            .then(|| head.type_path().to_string())
    }

    /// The self type of an inherent method by its definition. `None` for an item that is no
    /// inherent method of a type.
    fn self_type(&self, path: &str) -> Option<String> {
        self.head(path).filter(|head| head.of_trait.is_none())?;
        self.owner_type(path)
    }

    /// [R122-1] The head of the impl block of the method `path`, by the name record: the
    /// innermost impl block of the record whose place holds the definition of the method gives
    /// its self type and its trait (`t`) and its bounds (`b`), and the def path of the method is
    /// its compiled name. `None` with no record, for an item that is no method of an impl block,
    /// and for a self type that is no path (a slice, a reference).
    fn head(&self, path: &str) -> Option<Head> {
        self.tree.items.get(path).filter(|item| associated(item.kind))?;
        let names = self.tree.names.get()?;
        let def = self.tree.item_def(&names, path)?;
        let (start, end) = def.span?;
        let found = names
            .defs_in(def.file.as_deref()?)
            .filter(|other| other.kind == "implementation" && other.span.is_some_and(|(s, e)| s <= start && end <= e))
            .min_by_key(|other| other.span.map_or(usize::MAX, |(s, e)| e - s))?;
        let head = Head::of_block(found, def.path.clone())?;
        head.type_path()
            .chars()
            .all(|c| c.is_alphanumeric() || c == '_' || c == ':')
            .then_some(head)
    }

    fn method_path(&self, path: &str) -> Option<String> {
        let head = self.head(path).filter(|head| head.of_trait.is_none())?;
        Some(format!("{}::{}", head.type_path(), name(path)))
    }
}

/// [R110.6-1] The pairs by path of the removed and the added items: a removed function and an
/// added function with one path by their definition are one item (a move of the item). A pair
/// by path needs no similar text: the body can change too.
pub(crate) fn path_pairs(before: &Workspace, after: &Workspace, removed: &[(&str, ItemKind)], added: &[(&str, ItemKind)]) -> Vec<Candidate> {
    let (old_paths, new_paths) = (OwnPaths::new(before), OwnPaths::new(after));
    let new_own: Vec<(String, &str, ItemKind)> = added
        .iter()
        .filter(|(_, kind)| associated(*kind))
        .map(|(path, kind)| (new_paths.of(path), *path, *kind))
        .collect();
    removed
        .iter()
        .filter(|(_, kind)| associated(*kind))
        .filter_map(|(old, old_kind)| {
            let own = old_paths.of(old);
            let mut same = new_own
                .iter()
                .filter(|(path, _, kind)| *path == own && kind == old_kind)
                .map(|(path, new, _)| (path, new));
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

/// [R136-2] The items of the version `other` with the identity of the item `path` of the version
/// `tree`: the item with the same path, or an inherent method with the same self type and the
/// same name by the record of the compiler (the module of its impl block is no part of it).
pub(crate) fn same_identity<'b>(path: &str, tree: &Workspace, other: &'b Workspace) -> Vec<&'b str> {
    if let Some((found, _)) = other.items.get_key_value(path) {
        return vec![found.as_str()];
    }
    let Some(own) = OwnPaths::new(tree).method_path(path) else {
        return Vec::new();
    };
    let other_paths = OwnPaths::new(other);
    other
        .items
        .values()
        .filter(|item| tree.items.get(path).is_some_and(|own_item| own_item.kind == item.kind) && name(&item.path) == name(path))
        .filter(|item| other_paths.method_path(&item.path).as_deref() == Some(own.as_str()))
        .map(|item| item.path.as_str())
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

/// [R110.6-1] True when a pair is one item by its path, with equal visibility, an equal
/// signature, and (R122-1) an equal head of its impl block: the pair is no change of the public
/// API.
pub(crate) fn one_item(old: &str, new: &str, before: &Workspace, after: &Workspace) -> bool {
    same_path(old, new, before, after) && head_change(old, new, before, after).is_none()
}

/// True when a pair has one path by its definition, an equal visibility, and an equal signature.
fn same_path(old: &str, new: &str, before: &Workspace, after: &Workspace) -> bool {
    let (Some(a), Some(b)) = (before.items.get(old), after.items.get(new)) else {
        return false;
    };
    // [R136-1] The value of a constant is no part of its signature: its type by the compiler is.
    let same_type =
        a.kind == ItemKind::Const && b.kind == ItemKind::Const && before.value_type(old).is_some_and(|ty| after.value_type(new) == Some(ty));
    OwnPaths::new(before).of(old) == OwnPaths::new(after).of(new) && a.vis == b.vis && (a.signature == b.signature || same_type)
}

/// [R122-1] The public API words of a pair with one path whose impl blocks have different heads
/// by the record of the compiler: a different crate names the method by the same path, under the
/// bounds of the new head. `None` for each other pair.
pub(crate) fn head_change(old: &str, new: &str, before: &Workspace, after: &Workspace) -> Option<String> {
    same_path(old, new, before, after).then_some(())?;
    let (old_head, new_head) = (OwnPaths::new(before).head(old)?.text(), OwnPaths::new(after).head(new)?.text());
    (old_head != new_head).then(|| {
        format!(
            "public API: `{}` keeps its path; the head of its impl block changes (R122-1): `{old_head}` → `{new_head}`",
            OwnPaths::new(before).of(old)
        )
    })
}

/// [R122-1] The words of a pair by identity: the self type and the name of an inherent method
/// are the same by the record of the compiler, and the words say if the heads of the two impl
/// blocks are equal or name the two heads. `None` for a pair that is no such pair.
pub(crate) fn identity_words(old: &str, new: &str, before: &Workspace, after: &Workspace) -> Option<String> {
    if let Some(words) = identity_waits(old, new, before, after) {
        return Some(words);
    }
    let (old_paths, new_paths) = (OwnPaths::new(before), OwnPaths::new(after));
    let own = old_paths.method_path(old)?;
    (new_paths.method_path(new)? == own).then_some(())?;
    let (old_head, new_head) = (old_paths.head(old)?.text(), new_paths.head(new)?.text());
    Some(if old_head == new_head {
        format!("by identity (R122-1): one self type and one name `{own}`, and an equal head `{old_head}` by the record of the compiler")
    } else {
        format!(
            "by identity (R122-1): one self type and one name `{own}`; the heads of the impl blocks differ by the record of the compiler: `{old_head}` → `{new_head}`"
        )
    })
}

/// [R122-1] The head of the impl block `old` of the old version and of the impl block `new` of
/// the new version by the name record, when the two heads are equal: the text of the head
/// (`impl k::T for k::A where …`). `None` with no record of a version, for an item that is no
/// impl block, and for two different heads.
pub(crate) fn same_impl_head(old: &str, new: &str, before: &Workspace, after: &Workspace) -> Option<String> {
    let head = |tree: &Workspace, path: &str| {
        tree.items.get(path).filter(|item| item.kind == ItemKind::Impl)?;
        let names = tree.names.get()?;
        let block = tree.item_def(&names, path)?;
        Head::of_block(&block, block.path.clone()).map(|head| head.text())
    };
    let old_head = head(before, old)?;
    (head(after, new)? == old_head).then_some(old_head)
}

/// [R122-1] The words of a pair of two associated functions when a version has no name record:
/// the pair by identity waits for the front end, so the pair stays a pair by similarity, and the
/// words name the record that it needs. `None` when the two versions have the record, and for a
/// pair that is no pair of associated functions.
fn identity_waits(old: &str, new: &str, before: &Workspace, after: &Workspace) -> Option<String> {
    let associated = |path: &str, tree: &Workspace| {
        tree.items.get(path).is_some_and(|item| item.kind == ItemKind::Fn)
            && super::module_of(path, tree).is_some_and(|module| module != super::owner(path))
    };
    (associated(old, before) && associated(new, after)).then_some(())?;
    let version = match (before.names.get().is_none(), after.names.get().is_none()) {
        (true, true) => "the two versions",
        (true, false) => "the old version",
        (false, true) => "the new version",
        (false, false) => return None,
    };
    Some(format!(
        "by similarity; the pair by identity (R122-1) waits for the front end: it needs the name record of the compiler for {version}"
    ))
}

#[cfg(test)]
mod tests {
    use super::identity_words;
    use crate::tests::load;

    #[test]
    fn a_pair_of_two_methods_with_no_name_record_waits_for_the_front_end() {
        let (_d1, before) =
            load("pub struct Big;\n\nimpl Big {\n    pub fn cbrt(&self) -> u32 {\n        1\n    }\n}\n\npub fn free() -> u32 {\n    1\n}\n");
        let (_d2, after) = load(
            "pub struct Big;\n\nmod roots {\n    impl super::Big {\n        pub fn cbrt(&self) -> u32 {\n            1\n        }\n    }\n\n    pub fn free() -> u32 {\n        1\n    }\n}\n",
        );
        let words = identity_words("demo::Big::cbrt", "demo::roots::super::Big::cbrt", &before, &after);
        assert_eq!(
            words.as_deref(),
            Some(
                "by similarity; the pair by identity (R122-1) waits for the front end: it needs the name record of the compiler for the two versions"
            )
        );
        // Negative: a pair of two free functions is no pair by identity.
        assert_eq!(identity_words("demo::free", "demo::roots::free", &before, &after), None);
    }
}
