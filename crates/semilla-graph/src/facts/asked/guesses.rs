//! The types that a server finds by their name alone.

use std::collections::{BTreeMap, HashMap, HashSet};

use anyhow::Result;

use super::super::Place;
use super::super::hover::Hover;
use super::super::outline::Defined;
use super::super::sources::{Questions, Target};
use super::super::tool::Tool;
use super::{Asked, Asking};

/// The first word of a file that leads to a type, by the file and by the place of the type.
type Types<'w> = BTreeMap<(&'w str, &'w Place), &'w Place>;

/// The files with a guess, each with the place of the type that its words do not mean.
struct Guesses(HashSet<(String, Place)>);

impl Guesses {
    /// Takes the guesses away from the definitions of a word.
    fn leave(&self, asking: &mut Asking) {
        let path = &asking.word.place.path;
        asking.targets.retain(|target| !self.0.contains(&(path.clone(), target.place.clone())));
    }
}

impl Asking {
    /// The file and the name of the word.
    fn key(&self) -> (String, String) {
        (self.word.place.path.clone(), self.word.name.clone())
    }
}

impl Asked {
    /// Takes the definitions away that are a guess (see [`Tool::GUESSES`]). A word with no definition
    /// then leads to the import that gives its name to the file.
    pub(super) fn drop_guesses<T: Tool>(&self, questions: &mut Questions<'_, T>, words: &mut [Asking]) -> Result<()> {
        let guesses = self.guesses(questions, words)?;
        for asking in words.iter_mut() {
            guesses.leave(asking);
        }

        let imports = words.iter().filter(|asking| asking.is_unknown_import());
        let imports: HashMap<(String, String), Target> = imports.filter_map(|asking| Some((asking.key(), asking.own()?))).collect();
        let unknown = words.iter_mut().filter(|asking| asking.defined.is_none() && asking.targets.is_empty());
        unknown.for_each(|asking| asking.targets.extend(imports.get(&asking.key()).cloned()));
        Ok(())
    }

    /// One question is enough for each type in each file.
    fn guesses<T: Tool>(&self, questions: &mut Questions<'_, T>, words: &[Asking]) -> Result<Guesses> {
        let types: Types<'_> = words.iter().rev().flat_map(|asking| self.types(asking)).collect();
        let hovers = questions.hovers(types.values().copied())?;
        let empty = types.into_keys().zip(hovers);
        let empty = empty.filter(|(_, hover)| hover.as_ref().is_none_or(Hover::is_empty));
        Ok(Guesses(empty.map(|((path, place), _)| (path.to_string(), place.clone())).collect()))
    }

    /// The types of other files that a word can mean, with the place of the word. The server has no
    /// text about some types in a function, and a type of the same file is no guess.
    fn types<'w>(&self, asking: &'w Asking) -> impl Iterator<Item = ((&'w str, &'w Place), &'w Place)> {
        let word = &asking.word.place;
        let other = asking.targets.iter().filter(|target| target.place.path != word.path);
        let types = other.filter(|target| self.is_type(&target.place));
        types.map(move |target| ((word.path.as_str(), &target.place), word))
    }

    fn is_type(&self, place: &Place) -> bool {
        let defined = self.offset(place).and_then(|at| self.outlines[&place.path].defined(at));
        matches!(defined, Some(Defined::Item(end)) if end.ends_with('#'))
    }
}
