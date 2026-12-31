//! [R110.6-1] The path of an item by its definition (design 110): an item with the same path in
//! the old tree and in the new tree is one item. [R122-1] The path of an inherent method is the
//! path of its self type and its name, by the record of the compiler: the def path of the method
//! names its impl block, and the record gives the self type and the bounds of the block. The
//! module of the block and its file are no part of the path.

use semilla_core::namerec::Def;
use semilla_syntax::{ItemKind, Workspace};

/// [R122-1] The head of an impl block by the name record of the compiler.
struct Head {
    /// The def path of the method as the compiler prints it: the name of its compiled body.
    compiled: String,
    /// The self type with its generic arguments (`k::w::W<T>`).
    self_type: String,
    /// The trait of a trait impl with its generic arguments (`k::Roots<u8>`); `None` for an
    /// inherent impl.
    of_trait: Option<String>,
}

impl Head {
    /// The head of the impl block `block` of the name record, with the compiled name `compiled`.
    /// `None` for a block with no self type.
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
        })
    }

    /// The def path of the self type, with no generic arguments.
    fn type_path(&self) -> &str {
        self.self_type.split('<').next().unwrap_or(&self.self_type)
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

    /// [R110.6-2] The name of the compiled body of the item `path`. [R122-1] The compiler names
    /// a method of an inherent block that is not in the module of its self type by the module of
    /// the block (`MODULE::<impl TYPE>::NAME`): such a method has the def path of the name
    /// record. Each other item has its path as its name.
    pub(crate) fn compiled(&self, path: &str) -> String {
        self.head(path)
            .filter(|head| head.of_trait.is_none() && head.compiled.contains("::<impl "))
            .map_or_else(|| path.to_string(), |head| head.compiled)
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
}
