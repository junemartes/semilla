//! The definition of each type in the text of a variable.

use std::collections::BTreeMap;

use anyhow::{Context, Result};

use super::sources::{Questions, Target};
use super::tool::Tool;
use super::{FileNames, Meaning, Place, TypeHome};

impl<T: Tool> Questions<'_, T> {
    /// Adds the definitions of the types to the variables of `files`. A variable whose text has
    /// no name of a type gets no question.
    pub(super) fn add_types(&mut self, files: &mut BTreeMap<String, FileNames>) -> Result<()> {
        let wanted: Vec<(Place, u32)> = files.iter().flat_map(|(path, file)| file.variables::<T>(path)).collect();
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
    fn variables<T: Tool>(&self, path: &str) -> impl Iterator<Item = (Place, u32)> {
        self.names.iter().filter(|name| name.definition).filter_map(move |name| {
            let Meaning::Local(number) = name.meaning else {
                return None;
            };
            self.locals.get(&number).filter(|local| T::names_a_type(&local.text))?;
            Some((name.place(path), number))
        })
    }
}
