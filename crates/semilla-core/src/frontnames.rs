//! [R112.2-8] The names of the source from the front end record (design 112.2).
//!
//! The part `paths` of the front end record has the form of the name record (R70.1-1): the
//! definitions, and the meaning of each name of the source that the resolver gives at the end of
//! the expansion. A name whose meaning only the type check gives (a method name, a field name,
//! `T::new`) has the target `-2`: for such a name the reader waits for the name record.

use std::collections::BTreeSet;

use crate::namerec::{NameIndex, Record, Target};

/// The target of a name whose meaning only the type check gives.
const TYPE_CHECK: i64 = -2;

/// The meaning of a name of the source at the end of the expansion.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Early {
    /// The resolver gives the meaning.
    Known(Target),
    /// Only the type check gives the meaning: the name record of the version decides.
    TypeCheck,
    /// The record has no meaning for the name.
    None,
}

/// The names of the source of the units of one tree, from their front end records.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EarlyNames {
    /// The definitions and the names that the resolver gives, as a name index.
    pub index: NameIndex,
    /// The file, the start, and the end of each name whose meaning only the type check gives.
    later: BTreeSet<(String, usize, usize)>,
}

impl EarlyNames {
    /// The names of the parts `paths` of the records of the units of one tree. `None` when a
    /// record has no such part (a record of an earlier driver): then each name waits for the
    /// name record.
    #[must_use]
    pub fn new<'a>(parts: impl IntoIterator<Item = Option<&'a Record>>) -> Option<EarlyNames> {
        let parts: Vec<&Record> = parts.into_iter().collect::<Option<_>>()?;
        let later = parts
            .iter()
            .flat_map(|part| {
                part.p.iter().filter(|name| name[3] == TYPE_CHECK).filter_map(|[file, start, end, _]| {
                    let file = part.f.get(usize::try_from(*file).ok()?)?;
                    Some((file.clone(), usize::try_from(*start).ok()?, usize::try_from(*end).ok()?))
                })
            })
            .collect();
        let known: Vec<Record> = parts
            .iter()
            .map(|part| Record {
                p: part.p.iter().filter(|name| name[3] != TYPE_CHECK).copied().collect(),
                ..(*part).clone()
            })
            .collect();
        Some(EarlyNames {
            index: NameIndex::new(known.iter().map(|record| ("", record))),
            later,
        })
    }

    /// The meaning of the name at exactly `start..end` of `file`.
    #[must_use]
    pub fn meaning(&self, file: &str, start: usize, end: usize) -> Early {
        if self.later.contains(&(file.to_string(), start, end)) {
            return Early::TypeCheck;
        }
        self.index
            .targets_in(file, start, end)
            .find(|(from, to, _)| (*from, *to) == (start, end))
            .map_or(Early::None, |(_, _, target)| Early::Known(target))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(text: &str) -> Record {
        serde_json::from_str(text).expect("a record")
    }

    #[test]
    fn a_name_has_the_meaning_of_the_resolver_and_a_method_waits_for_the_type_check() {
        let part = record(
            r#"{"f":["src/lib.rs"],"d":[{"p":"k::f","n":"f","k":"function","s":[0,0,9]}],
                "p":[[0,20,21,0],[0,30,31,-1],[0,40,44,-2]]}"#,
        );
        let early = EarlyNames::new([Some(&part)]).expect("the part");
        assert_eq!(early.meaning("src/lib.rs", 20, 21), Early::Known(Target::Def(0)));
        assert_eq!(early.index.defs[0].path, "k::f");
        assert_eq!(early.meaning("src/lib.rs", 30, 31), Early::Known(Target::Local));
        assert_eq!(early.meaning("src/lib.rs", 40, 44), Early::TypeCheck);
        assert_eq!(early.meaning("src/lib.rs", 50, 51), Early::None);
        // A unit with no part: no early names.
        assert_eq!(EarlyNames::new([Some(&part), None]), None);
    }
}
