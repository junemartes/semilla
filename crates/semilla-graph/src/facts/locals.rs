//! The definition of each type in the text of a variable.

use std::collections::BTreeMap;

use anyhow::{Context, Result};

use super::sources::{Questions, Target};
use super::text::in_name;
use super::tool::Tool;
use super::{FileNames, Local, Meaning, Place, TypeHome};

impl<T: Tool> Questions<'_, T> {
    /// Adds the definitions of the types to the variables of `files`. A variable whose text has
    /// no name of a type gets no question.
    pub(super) fn add_types(&mut self, files: &mut BTreeMap<String, FileNames>) -> Result<()> {
        let wanted: Vec<(Place, u32)> = files.iter().flat_map(|(path, file)| file.variables(path)).collect();
        let targets = self.type_definitions(wanted.iter().map(|(place, _)| place))?;
        wanted.iter().zip(targets).try_for_each(|((place, number), targets)| {
            let local = files.get_mut(&place.path).and_then(|file| file.locals.get_mut(number));
            local.context("a variable has no text")?.types = targets.into_iter().map(TypeHome::from).collect();
            Ok(())
        })
    }
}

impl From<Target> for TypeHome {
    fn from(Target { place, name, .. }: Target) -> TypeHome {
        TypeHome { name, place }
    }
}

impl FileNames {
    /// The definition and the number of each variable whose text has the name of a type.
    fn variables(&self, path: &str) -> impl Iterator<Item = (Place, u32)> {
        self.names.iter().filter(|name| name.definition).filter_map(move |name| {
            let Meaning::Local(number) = name.meaning else {
                return None;
            };
            self.locals.get(&number).filter(|local| local.names_a_type())?;
            Some((name.place(path), number))
        })
    }
}

impl Local {
    /// True when the text after the colon has a word with a large letter and a small letter after
    /// it. A type parameter such as `T` has no definition of its own.
    fn names_a_type(&self) -> bool {
        let kind = self.text.split_once(':').map_or("", |(_, kind)| kind);
        kind.split(|letter| !in_name(letter)).any(|word| {
            let large = word.find(|letter: char| letter.is_ascii_uppercase());
            large.is_some_and(|large| word[large..].contains(|letter: char| letter.is_ascii_lowercase()))
        })
    }
}
