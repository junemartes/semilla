//! [R123-8] The kind of a changed `use` line by the names that it gives.
//!
//! The compiler gives each name that a `use` item gives, with its definition (the name record:
//! the name after `as` when the line has one, the path of a glob). An entry whose changed lines
//! on each side are each in a `use` item of its tree is a changed `use` line. One rule holds for
//! a line of a module and for a line inside a body:
//!
//! - The same names with the same definitions in the two versions: the line changes no name of
//!   its scope. The check says that the order of the names changes, or else the spelling of
//!   the paths. The entry is an import with no compiled form ("syntax only").
//! - A different list: the imports change. The check names each name that the line no longer
//!   gives and each name that it now gives, with its definition.

use semilla_core::{Category, Fact};

use super::OwnCompare;

/// [R123-8] The rule of the kind of a changed `use` line.
pub(crate) const RULE_IMPORT_NAMES: &str = "R123-8";

/// [R123-8] The start of the check of a `use` line that gives the same names.
pub(crate) const SAME_NAMES: &str = "R123-8, the line gives the same names";

/// The words of the description of a changed inner item and of a changed `use` line.
const INNER_ITEM_TEXT: &str = "changed item: ";
const USE_LINE_TEXT: &str = "changed `use` line: ";

/// One name that a `use` line gives: its text and the path of its definition.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
struct GivenName {
    text: String,
    path: String,
    /// A glob: the line gives each name of the module `path`.
    glob: bool,
}

impl GivenName {
    /// The text of a name for a check: "`max` (`core::cmp::max`)", "`super::*` (each name of
    /// `probe`)".
    fn words(&self) -> String {
        if self.glob {
            format!("`{}::*` (each name of `{}`)", self.text, self.path)
        } else {
            format!("`{}` (`{}`)", self.text, self.path)
        }
    }
}

impl OwnCompare<'_> {
    /// [R123-8] Gives each entry of a changed `use` line the kind and the check of the names
    /// that the line gives. It runs before the compare of the entries.
    pub(super) fn imports(&self, facts: &mut [Fact]) {
        for fact in facts.iter_mut().filter(|fact| fact.kind.is_some()) {
            let (Some(old), Some(new)) = (self.given(fact, true), self.given(fact, false)) else {
                continue;
            };
            Self::name_import(fact, &old, &new);
        }
    }

    /// Sets the category, the kind, and the check of the entry of a changed `use` line.
    fn name_import(fact: &mut Fact, old: &[GivenName], new: &[GivenName]) {
        fact.category = Category::Import;
        if let Some(rest) = fact.description.strip_prefix(INNER_ITEM_TEXT) {
            fact.description = format!("{USE_LINE_TEXT}{rest}");
        }
        let sorted = |names: &[GivenName]| {
            let mut names = names.to_vec();
            names.sort();
            names
        };
        if sorted(old) != sorted(new) {
            let gone: Vec<String> = old.iter().filter(|name| !new.contains(name)).map(GivenName::words).collect();
            let come: Vec<String> = new.iter().filter(|name| !old.contains(name)).map(GivenName::words).collect();
            let mut parts: Vec<String> = Vec::new();
            if !gone.is_empty() {
                parts.push(format!("it no longer gives {}", gone.join(", ")));
            }
            if !come.is_empty() {
                parts.push(format!("it gives {}", come.join(", ")));
            }
            fact.check = format!(
                "{}; the imports change ({RULE_IMPORT_NAMES}, the name record of the compiler): {}",
                fact.check,
                parts.join("; ")
            );
            return;
        }
        // The kind stays "replace": a reorder of parts (R94.4-1) is a proposal of the order of
        // the code, and these names have no order in the compiled code.
        let how = if old == new {
            "with a new spelling of the paths"
        } else {
            "in a new order"
        };
        let names: Vec<String> = new.iter().map(GivenName::words).collect();
        let head = format!(
            "{SAME_NAMES} {how} (the name record of the compiler): {}; no name of its scope changes",
            names.join(", ")
        );
        let rest = fact.check.get(fact.check_head..).unwrap_or_default().to_string();
        fact.check_head = head.len();
        fact.check = format!("{head}{rest}");
        fact.syntax_only = true;
    }

    /// The names that the `use` items of the changed lines of one side give, in the order of
    /// their places. `None` when the side has no changed line, when its tree has no record, or
    /// when a changed line has text outside each `use` item of the record.
    fn given(&self, fact: &Fact, old: bool) -> Option<Vec<GivenName>> {
        let tree = self.trees[usize::from(!old)];
        let names = tree.names.get()?;
        let spans: Vec<(&str, usize, usize)> = fact
            .positions
            .iter()
            .filter(|position| position.old == old)
            .flat_map(|position| self.lines(position))
            .filter_map(|(file, at, line)| {
                let first = line.find(|c: char| !c.is_whitespace())?;
                Some((file, at + first, at + line.trim_end().len()))
            })
            .collect();
        // Each changed line is in a `use` item: the items that hold the lines.
        let mut items: Vec<(&str, (usize, usize))> = Vec::new();
        for (file, start, end) in &spans {
            let item = names
                .given_in(file, 0, usize::MAX)
                .find(|given| given.item.0 <= *start && *end <= given.item.1)?
                .item;
            if !items.contains(&(*file, item)) {
                items.push((file, item));
            }
        }
        let found: Vec<GivenName> = items
            .iter()
            .flat_map(|(file, item)| names.given_in(file, item.0, item.1).map(move |given| (*file, given)))
            .map(|(file, given)| {
                Some(GivenName {
                    text: tree.rust_files.get(file)?.get(given.name.0..given.name.1)?.to_string(),
                    path: names.defs.get(given.def)?.path.clone(),
                    glob: given.glob,
                })
            })
            .collect::<Option<Vec<GivenName>>>()?;
        (!found.is_empty()).then_some(found)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name(text: &str, path: &str) -> GivenName {
        GivenName {
            text: text.into(),
            path: path.into(),
            glob: false,
        }
    }

    fn inner_fact() -> Fact {
        Fact {
            description: "changed item: `use a::{x, y};` → `use a::{y, x};`".into(),
            category: Category::Semantics,
            check: "R90.2-2, a changed inner item".into(),
            check_head: "R90.2-2, a changed inner item".len(),
            ..Fact::default()
        }
    }

    /// [R123-8] The same names in a new order: an import with no compiled form, and the check
    /// names them. Negative: a different list keeps the check of its kind and adds the names.
    #[test]
    fn a_use_line_gets_its_kind_by_the_names_that_it_gives() {
        let (x, y) = (name("x", "k::a::x"), name("y", "k::a::y"));
        let mut fact = inner_fact();
        OwnCompare::name_import(&mut fact, &[x.clone(), y.clone()], &[y.clone(), x.clone()]);
        assert_eq!(fact.category, Category::Import);
        assert!(fact.syntax_only);
        assert!(fact.description.starts_with(USE_LINE_TEXT));
        assert!(fact.check.starts_with(SAME_NAMES), "{}", fact.check);
        assert!(fact.check.contains("in a new order"), "{}", fact.check);
        let mut spelled = inner_fact();
        OwnCompare::name_import(&mut spelled, std::slice::from_ref(&x), std::slice::from_ref(&x));
        assert!(spelled.check.contains("a new spelling of the paths"), "{}", spelled.check);
        let mut other = inner_fact();
        OwnCompare::name_import(&mut other, &[x.clone(), y.clone()], std::slice::from_ref(&y));
        assert!(!other.syntax_only);
        assert!(
            other.check.starts_with("R90.2-2, a changed inner item; the imports change"),
            "{}",
            other.check
        );
        assert!(other.check.ends_with("it no longer gives `x` (`k::a::x`)"), "{}", other.check);
    }
}
