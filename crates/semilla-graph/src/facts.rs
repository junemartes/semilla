//! The names and the types of a project, as the language servers give them.
//!
//! A path of the project is relative to its root. A path of a library is absolute. A line
//! counts from 1. A column is a count of bytes from the start of the line.
//!
//! [`FactSource::collect`] makes the facts of the files that one program reads (see [`Analyzer`]).
//! It starts the processes of the program in the sandbox of a check build. [`Facts::add`] joins the
//! facts of two programs.
//!
//! For Rust, one process of rust-analyzer for each tree writes the index of the tree, in the SCIP
//! format: the names with their symbols. The old tree has an index only when a file has a removed
//! line. One more process is a server that has the two trees. It answers the questions that the
//! index does not answer: the types of values, and the definitions in the libraries.
//!
//! For a different language ([`LanguageServer`]), the collector asks a server for the definition of
//! each name, and it makes the index from the answers and from the syntax trees.

mod asked;
mod clang;
mod collect;
mod described;
mod go;
mod hover;
mod items;
mod java;
mod key;
mod library;
mod locals;
mod npm;
mod old;
mod outline;
mod outside;
mod packages;
mod program;
mod python;
mod scip;
mod server;
mod setup;
mod sources;
mod standard;
mod text;
mod tool;
mod trees;
mod typescript;
mod values;
mod wanted;
mod wire;

#[cfg(test)]
mod tests;

use std::collections::BTreeMap;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

pub use clang::Clang;
pub use collect::{Analyzer, FactSource};
pub use described::LanguageServer;
pub use go::Go;
pub use java::Java;
pub use key::FactKey;
pub use program::Program;
pub use python::Python;
pub use typescript::TypeScript;

/// All facts of one pair of trees. The default value has no fact.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Facts {
    /// The items and the parts of items that a name can mean. [`Meaning::Item`] is an index of
    /// this list.
    pub symbols: Vec<Symbol>,
    /// The names of each file of the new tree.
    pub files: BTreeMap<String, FileNames>,
    /// The names of each file of the old tree that has a removed line. The two trees have one
    /// symbol for the items with the same symbol text. A variable has its text and no types: the
    /// place of a type can be in the old tree, and no fact has the items of that tree.
    #[serde(default)]
    pub old_files: BTreeMap<String, FileNames>,
    pub library: Library,
    /// The types of the values in the new tree, by file.
    pub new_values: BTreeMap<String, Vec<ValueType>>,
    /// The types of the values in each file of the old tree that has a removed line.
    pub old_values: BTreeMap<String, Vec<ValueType>>,
    /// What the facts do not have and why, as one text for the reviewer. `None`: the programs
    /// loaded the full project.
    #[serde(default)]
    pub limit: Option<String>,
    /// True when a part of the work failed, so a later run can have more facts.
    #[serde(skip)]
    pub is_partial: bool,
}

impl Facts {
    /// Adds the facts of a different program. Two programs read different files.
    ///
    /// # Errors
    /// Returns an error when the two parts have too many symbols.
    pub fn add(&mut self, mut other: Facts) -> Result<()> {
        let first = u32::try_from(self.symbols.len()).context("the facts have too many symbols")?;
        u32::try_from(other.symbols.len())
            .ok()
            .and_then(|count| first.checked_add(count))
            .context("the facts have too many symbols")?;
        let library = other.library.files.values_mut().map(|file| &mut file.names);
        let files = other.files.values_mut().chain(other.old_files.values_mut()).chain(library);
        files.flat_map(|file| &mut file.names).for_each(|name| {
            if let Meaning::Item(number) = &mut name.meaning {
                *number += first;
            }
        });
        self.symbols.append(&mut other.symbols);
        self.files.append(&mut other.files);
        self.old_files.append(&mut other.old_files);
        self.library.items.append(&mut other.library.items);
        self.library.files.append(&mut other.library.files);
        self.new_values.append(&mut other.new_values);
        self.old_values.append(&mut other.old_values);
        let limits: Vec<String> = self.limit.take().into_iter().chain(other.limit).collect();
        self.limit = (!limits.is_empty()).then(|| limits.join("\n"));
        self.is_partial |= other.is_partial;
        Ok(())
    }
}

/// An item, a field, a variant, a module, or a macro.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Symbol {
    /// The symbol text of the SCIP format. Its last character gives the kind: `#` a type, `.` a
    /// term, `!` a macro, `/` a module, `().` a function.
    pub id: String,
    /// The signature, for example `fn len(&self) -> usize`. It is empty when it is not known.
    pub signature: String,
    pub docs: Option<String>,
    /// The definition of a symbol that the index of the project does not define.
    pub home: Home,
}

/// The place of the definition of a symbol that is not in the index of the project.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Home {
    /// The index of the project has the definition, or the symbol is a module.
    #[default]
    Index,
    /// A place in a library, or in a crate that a test compiles again.
    At { place: Place, name: String },
    /// The new tree and the libraries have no text of the definition: a method that a `derive`
    /// makes, for example, or an item that only the old tree has.
    Nowhere { name: String },
}

/// The first byte of a name.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Place {
    pub path: String,
    pub line: u32,
    pub column: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileNames {
    /// In the order of the index.
    pub names: Vec<Name>,
    /// The variables and the type parameters of the file, by number.
    pub locals: BTreeMap<u32, Local>,
}

/// One use or one definition of a name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Name {
    pub line: u32,
    pub first: u32,
    pub last: u32,
    pub meaning: Meaning,
    pub definition: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Meaning {
    /// A key of [`FileNames::locals`] of the same file.
    Local(u32),
    /// An index of [`Facts::symbols`].
    Item(u32),
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Local {
    /// The name with its type, for example `let place: &Place`.
    pub text: String,
    /// The definition of each type in the text.
    pub types: Vec<TypeHome>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TypeHome {
    pub name: String,
    pub place: Place,
}

/// The library items that the project uses, one level deep.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Library {
    pub items: Vec<LibraryItem>,
    /// Each file that has an item, by its absolute path.
    pub files: BTreeMap<String, LibraryFile>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LibraryFile {
    pub text: String,
    /// The names in the text of the items.
    pub names: FileNames,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LibraryItem {
    pub path: String,
    /// The kind of the syntax node: `FN`, `STRUCT`, `TRAIT`, `MACRO_RULES`, …
    pub kind: String,
    pub name: String,
    /// The first line with the comments, the line of the name, and the last line.
    pub lines: [u32; 3],
    /// The type, the trait, or the `impl` that has this function.
    pub owner: Option<Owner>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Owner {
    pub kind: String,
    pub name: String,
    /// The text of an `impl` before its body.
    pub header: String,
}

/// The type of one expression.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ValueType {
    /// The bytes of the expression in the file.
    pub start: u32,
    pub end: u32,
    pub text: String,
    /// The type that the compiler changes the value to at this place.
    pub coerced: Option<String>,
    /// The type of the items when the value is an iterator.
    #[serde(default)]
    pub item: Option<String>,
}
