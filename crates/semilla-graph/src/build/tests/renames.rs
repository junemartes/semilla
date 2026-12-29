//! The notes about the meaning of a changed name.

use super::change::Change;
use crate::facts::{FileNames, Meaning, Name};

const OLD: &str = "function total() {}\ntotal();\n";

/// The meanings of the names in a file, by their lines.
type Meanings<'m> = &'m [(u32, Meaning)];

/// The names of a file: each line has one, at its first byte or after the word `function`.
fn names(size: u32, meanings: Meanings<'_>) -> FileNames {
    let names = meanings.iter().map(|&(line, meaning)| {
        let first = if line == 1 { 9 } else { 0 };
        Name {
            line,
            first,
            last: first + size,
            meaning,
            definition: line == 1,
        }
    });
    FileNames {
        names: names.collect(),
        ..FileNames::default()
    }
}

/// The notes on the page after a rename in the files, with the meanings of the two lines of each file
/// before the step and after it.
fn notes(files: &[(&str, [Meanings<'_>; 2])]) -> Vec<String> {
    let new = OLD.replace("total", "sum");
    let texts = |text| files.iter().map(|(path, _)| (*path, text)).collect::<Vec<_>>();
    let mut change = Change::of(&texts(OLD), &texts(new.as_str()), "rename total => sum");
    change.facts.symbols = ["a total", "a sum", "b total", "b sum"].map(|id| Change::symbol(id, "")).into();
    for (path, [old, new]) in files {
        change.facts.old_files.insert((*path).to_string(), names(5, old));
        change.facts.files.insert((*path).to_string(), names(3, new));
    }
    let cards = change.cards();
    let rows = cards.iter().flat_map(|(_, _, rows)| rows.as_array().unwrap());
    let texts = rows.filter_map(|row| row[2].as_str().filter(|text| text.contains("places.")));
    texts.map(|text| text.replace("&gt;", ">")).collect()
}

/// Both lines of a file mean one item.
fn both(item: u32) -> [(u32, Meaning); 2] {
    [1, 2].map(|line| (line, Meaning::Item(item)))
}

#[test]
fn a_rename_of_one_item_has_a_note_that_says_so() {
    let wanted = "`total` => `sum`: 2 places. Before the step: one item. After it: one item.";
    assert_eq!(notes(&[("a.ts", [&both(0), &both(1)])]), [wanted]);
    let variable = [1, 2].map(|line| (line, Meaning::Local(9)));
    assert_eq!(notes(&[("a.ts", [&variable, &variable])]), [wanted]);
}

/// The two files have a function with one name, and the check compares only texts.
#[test]
fn a_rename_of_two_items_names_a_place_of_each() {
    let two = notes(&[("a.ts", [&both(0), &both(1)]), ("b.ts", [&both(2), &both(3)])]);
    let items = "2 items with one name (a.ts:1 and 1 more; b.ts:1 and 1 more)";
    assert_eq!(two, [format!("`total` => `sum`: 4 places. Before the step: {items}. After it: {items}.")]);
    // One use means a different item after the step.
    let captured = notes(&[("a.ts", [&both(0), &[(1, Meaning::Item(1)), (2, Meaning::Item(3))]])]);
    let wanted = "`total` => `sum`: 2 places. Before the step: one item. After it: 2 items with one name (a.ts:1; a.ts:2).";
    assert_eq!(captured, [wanted]);
}

#[test]
fn a_place_with_no_known_meaning_is_in_the_note() {
    let one = [(1, Meaning::Item(0))];
    let wanted = "`total` => `sum`: 2 places. Before the step: one item, and no known meaning at a.ts:2. After it: one item.";
    assert_eq!(notes(&[("a.ts", [&one, &both(1)])]), [wanted]);
    assert_eq!(notes(&[("a.ts", [&[], &[]])]), [] as [&str; 0]);
}
