//! The place of an item of the syntax tree in the name record of the compiler (design 70), and
//! the answers of the record for the item (design 114).

use crate::{Item, Workspace};
use semilla_core::namerec::{Def, NameIndex};

/// The last name of the path of an item, with no twin suffix (`m::T.f#1` → `f`).
#[must_use]
pub fn own_name(path: &str) -> &str {
    let last = path.rsplit(['.', ':']).next().unwrap_or(path);
    last.split('#').next().unwrap_or(last)
}

impl Workspace {
    /// The file and the byte range of an item of the syntax tree.
    #[must_use]
    pub fn item_place(&self, item: &Item) -> Option<(String, usize, usize)> {
        let text = self.rust_files.get(&item.file)?;
        let start = semilla_core::namerec::offset(text, item.line_start, item.col_start)?;
        let end = semilla_core::namerec::offset(text, item.line_end, item.col_end)?;
        Some((item.file.clone(), start, end))
    }

    /// The definition of the record for an item of the syntax tree (R70.1-1): the definition
    /// with the name of the item whose name is in the place of the item. An impl and each item
    /// with no name of its own: the outermost impl whose place starts in the place of the item.
    #[must_use]
    pub fn item_def(&self, names: &NameIndex, path: &str) -> Option<Def> {
        let item = self.items.get(path)?;
        let (file, start, end) = self.item_place(item)?;
        let impl_item = item.kind == crate::ItemKind::Impl;
        names.def_of(&file, start, end, own_name(path), impl_item).cloned()
    }

    /// [R114-1] True if an item is test code: each unit that builds it is a test build. `None`:
    /// the tree has no record (the answer waits for the build), or no checked unit builds the
    /// item.
    #[must_use]
    pub fn test_code(&self, path: &str) -> Option<bool> {
        self.item_def(&*self.names.get()?, path).map(|def| !def.outside_test)
    }

    /// [R114-9] True if an item is the entry function of a crate (the `main` of a binary), by
    /// the compiler. `None` as for [`Workspace::test_code`].
    #[must_use]
    pub fn entry_fn(&self, path: &str) -> Option<bool> {
        self.item_def(&*self.names.get()?, path).map(|def| def.entry)
    }

    /// [R120.7-1] [R123-9] The type of a declaration by the compiler (a `const`, a `static`, a
    /// type alias, a field, a function). `None` as for [`Workspace::test_code`], and for an item
    /// of a different kind.
    #[must_use]
    pub fn value_type(&self, path: &str) -> Option<String> {
        self.item_def(&*self.names.get()?, path)?.value_type
    }

    /// [R114-3] True if a different crate can name an item: its effective visibility by the
    /// compiler. `None` as for [`Workspace::test_code`].
    #[must_use]
    pub fn public_api(&self, path: &str) -> Option<bool> {
        self.item_def(&*self.names.get()?, path).map(|def| def.public)
    }
}
