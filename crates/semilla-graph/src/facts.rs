//! The names and the types of a project, as rust-analyzer gives them.
//!
//! A path of the project is relative to its root. A path of a library is absolute. A line
//! counts from 1. A column is a count of bytes from the start of the line.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// All facts of one pair of trees. The default value has no fact.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Facts {
    /// The items and the parts of items that a name can mean. [`Meaning::Item`] is an index of
    /// this list.
    pub symbols: Vec<Symbol>,
    /// The names of each file of the new tree.
    pub files: BTreeMap<String, FileNames>,
    pub library: Library,
    /// The types of the values in the new tree, by file.
    pub new_values: BTreeMap<String, Vec<ValueType>>,
    /// The types of the values in each file of the old tree that has a removed line.
    pub old_values: BTreeMap<String, Vec<ValueType>>,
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
    /// No source text has the definition: a method that a `derive` makes, for example.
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
    /// The bytes of the item in the file.
    pub bytes: [u32; 2],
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
}
