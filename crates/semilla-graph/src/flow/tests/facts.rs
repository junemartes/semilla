//! What the flow takes from the index and from the types.

use std::collections::{BTreeMap, BTreeSet};

use super::{FILE, Fixture, NONE};
use crate::facts::{Home, Meaning, Name, Place, Symbol};
use crate::flow::{FileFlow, FlowInput, ProjectFacts};

#[test]
fn an_item_of_a_crate_that_a_test_compiles_again_is_the_item_of_the_project() {
    let place = Place {
        path: "src/b.rs".to_string(),
        line: 3,
        column: 4,
    };
    let again = Symbol {
        id: "test/B#".to_string(),
        home: Home::At {
            place,
            name: "B".to_string(),
        },
        ..Symbol::default()
    };
    let mut fixture = Fixture::new("fn a() {\n    B::c();\n}\n").item("B", again).id("nothing", "crate/B/");
    assert_eq!(fixture.signs("q"), NONE);
    let name = |line, item, definition| Name {
        line,
        first: 4,
        last: 5,
        meaning: Meaning::Item(item),
        definition,
    };
    let names = &mut fixture.facts.files.entry("src/b.rs".to_string()).or_default().names;
    names.extend([name(2, 0, true), name(3, 0, false), name(3, 1, true)]);
    assert_eq!(fixture.signs("q"), ["q B", "q ::"]);
}

#[test]
fn the_last_name_at_a_place_says_if_it_is_a_module() {
    let fixture = Fixture::new("fn a() {\n    B::c();\n}\n").id("B", "crate/B#").id("B", "crate/B/");
    assert_eq!(fixture.signs("q"), ["q B", "q ::"]);
}

#[test]
fn a_variable_is_not_an_item() {
    let mut fixture = Fixture::new("fn a() {\n    b::c();\n}\n").id("b", "crate/b#");
    let names = &mut fixture.facts.files.get_mut(FILE).expect("the names of the file").names;
    names[0].meaning = Meaning::Local(0);
    assert_eq!(fixture.signs("q"), ["q b", "q ::"]);
}

#[test]
fn a_call_with_a_result_that_is_not_the_choice_of_its_caller_shows_no_type() {
    let shown = |signature: &str| {
        let made = Symbol {
            id: "core/iter/Iterator#made().".to_string(),
            signature: signature.to_string(),
            ..Symbol::default()
        };
        let fixture = Fixture::new("fn a() {\n    names.each(|name| {\n        one();\n    }).made()\n}\n").item("made", made);
        let code = "names.each(|name| {\n        one();\n    }).made()";
        fixture.value(code, "Name").signs("K")
    };
    assert_eq!(shown("fn made<B>(self) -> B"), ["K ( = Name"]);
    assert_eq!(shown("fn made<B>(self) -> Name"), NONE);
    assert_eq!(shown("fn made<B>(self) -> Option<B>"), NONE);
}

const CORE: &str = "rust-analyzer cargo core 1 lib";

/// A signature with a result type that the caller chooses.
const CHOICE: &str = "pub fn made<B>(self) -> B\nwhere\n    B: FromIterator<Self::Item>,";

/// `names.made()` for the symbol of a method `made`: from the first type to the second type. The
/// type `Iter` is an iterator of `Name`.
fn call(id: &str, signature: &str, [from, to]: [&str; 2]) -> Fixture {
    let symbol = Symbol {
        id: id.to_string(),
        signature: signature.to_string(),
        ..Symbol::default()
    };
    let name = id.trim_end_matches("().").rsplit(['#', ']']).next().unwrap_or_default();
    let code = format!("names.{name}()");
    let mut fixture = Fixture::new(format!("fn a() {{\n    {code};\n}}\n").leak())
        .item(name, symbol)
        .value("names", from)
        .value(&code, to);
    let values = fixture.facts.new_values.values_mut().flatten();
    values
        .filter(|value| value.text == "Iter")
        .for_each(|value| value.item = Some("Name".to_string()));
    fixture
}

/// True when the call does not show.
fn is_quiet(fixture: &Fixture) -> bool {
    !fixture.signs("u").is_empty()
}

#[test]
fn only_a_method_of_the_language_with_a_result_of_choice_collects() {
    let collects = |id: &str, signature: &str| is_quiet(&call(id, signature, ["Iter", "[Name; 2]"]));
    let language = format!("{CORE}/iter/Iterator#made().");
    assert!(collects(&language, CHOICE));
    assert!(!collects(&language, "fn made(self) -> Vec<Name>"));
    // A trait of a project can sort the items.
    assert!(!collects("rust-analyzer cargo own 1 lib/Iterator#made().", CHOICE));
    assert!(!collects(&format!("{CORE}/iter/SortIterator#made()."), CHOICE));
    // The own version of a type can sort the items.
    assert!(!collects(&format!("{CORE}/iter/impl#[Iter][Iterator]made()."), CHOICE));
}

#[test]
fn only_a_method_of_the_standard_library_gives_the_items_of_a_list() {
    let gives = |id: &str| is_quiet(&call(id, "fn made(self) -> Iter", ["[Name; 2]", "Iter"]));
    assert!(gives(&format!("{CORE}/slice/impl#[`[T]`]iter().")));
    assert!(gives("rust-analyzer cargo std 1 lib/set/impl#[Set]iter_mut()."));
    assert!(!gives("rust-analyzer cargo alloc 1 lib/set/impl#[Set]sorted_iter()."));
    assert!(!gives("rust-analyzer cargo own 1 lib/impl#[Set]iter()."));
    assert!(!gives("rust-analyzer cargo own 1 lib/impl#[Set]nodes_iter()."));
}

#[test]
fn the_trait_of_a_loop_gives_the_items_of_each_type() {
    let gives = |id: &str| is_quiet(&call(id, "fn into_iter(self) -> Iter", ["[Name; 2]", "Iter"]));
    assert!(gives(&format!("{CORE}/iter/IntoIterator#into_iter().")));
    assert!(gives("rust-analyzer cargo own 1 lib/impl#[Set][IntoIterator]into_iter()."));
    assert!(!gives("rust-analyzer cargo own 1 lib/IntoIterator#into_iter()."));
    assert!(!gives("rust-analyzer cargo own 1 lib/impl#[Set]into_iter()."));
}

#[test]
fn a_call_with_no_name_in_the_index_shows() {
    let types = [["Iter", "[Name; 2]"], ["[Name; 2]", "Iter"]];
    let methods = ["iter/Iterator#collect().", "iter/IntoIterator#into_iter()."];
    for (method, types) in methods.into_iter().zip(types) {
        let mut fixture = call(&format!("{CORE}/{method}"), CHOICE, types);
        assert!(is_quiet(&fixture) || method.contains("collect"), "{method}");
        fixture.facts.files.clear();
        assert!(!is_quiet(&fixture), "{method}");
    }
}

/// Each kind of sign that depends on a fact or on a box.
const EACH_SIGN: &str = r#"use b::C;
#[derive(Debug)]
struct D<T> {
    pub names: Vec<T>,
}
fn a(names: &[Name], c: u8) -> Vec<Name> {
    let found: Set<Name> = names.iter().filter(|name| {
        name.is_new() && !matches!(name.kind, Kind::Old)
    }).cloned().collect();
    names.iter().map(|name| name.clone()).collect::<Vec<_>>();
    fn inner(d: u8) -> u8 {
        return d;
    }
    let work = move |d: u8| {
        if d > 1 {
            return;
        }
        println!("{d} {}", c.max(u8::MAX));
    };
    match c {
        0 => return found,
        _ => {
            module::run(c);
        }
    }
    let short = match c { 0 => 1, _ => 2 };
    let e = async {
        return 1;
    };
    return found.into_iter().rev().collect();
}
"#;

/// The value of `found` in [`EACH_SIGN`].
const FOUND: &str = r"names.iter().filter(|name| {
        name.is_new() && !matches!(name.kind, Kind::Old)
    }).cloned().collect()";

/// A file with the same text and the same facts in the two trees.
fn in_two_trees() -> Fixture {
    let method = |owner: &str, name: &str, signature: &str| Symbol {
        id: format!("{CORE}/{owner}{name}()."),
        signature: signature.to_string(),
        ..Symbol::default()
    };
    let mut fixture = Fixture::new(EACH_SIGN)
        .item("iter", method("impl#[Slice]", "iter", "fn iter(&self) -> Iter"))
        .item("filter", method("Iterator#", "filter", "fn filter<P>(self, predicate: P) -> Filter<Self, P>"))
        .item("map", method("Iterator#", "map", "fn map<B, F>(self, f: F) -> Map<Self, F>"))
        .item("collect", method("Iterator#", "collect", "fn collect<B>(self) -> B"))
        .item("into_iter", method("IntoIterator#", "into_iter", "fn into_iter(self) -> Iter"))
        .id("module", "own/module/")
        .library_macro("matches", "macro_rules! matches {\n    ($e:expr, $p:pat) => {\n        match $e {\n            $p => true,\n            _ => false\n        }\n    };\n}\n")
        .value("names", "&[Name]")
        .value("names.iter()", "Iter")
        .value("names.iter().map(|name| name.clone())", "Iter")
        .value("names.iter().map(|name| name.clone()).collect::<Vec<_>>()", "[Name]")
        .value("found.into_iter()", "Iter")
        .value(FOUND, "Set<Name>");
    let values = fixture.facts.new_values.values_mut().flatten();
    values
        .filter(|value| value.text == "Iter")
        .for_each(|value| value.item = Some("Name".to_string()));
    fixture.facts.old_files = fixture.facts.files.clone();
    fixture.facts.old_values = fixture.facts.new_values.clone();
    fixture
}

fn old_flow(fixture: &Fixture) -> FileFlow {
    let project = ProjectFacts::new(&fixture.facts);
    FlowInput {
        text: fixture.text,
        facts: project.old_file(FILE),
    }
    .old_flow()
}

#[test]
fn a_text_has_the_same_signs_in_the_two_trees() {
    let fixture = in_two_trees();
    let new = fixture.flow();
    let letters: BTreeSet<char> = new.signs.values().flatten().map(|sign| sign.letter).collect();
    assert!("KPWcmqruwxy".chars().all(|letter| letters.contains(&letter)), "{letters:?}");
    let old = FileFlow {
        functions: BTreeMap::new(),
        captures: Vec::new(),
        ..new
    };
    assert_eq!(old_flow(&fixture), old);
}

#[test]
fn an_old_file_has_only_the_facts_of_the_old_tree() {
    let mut fixture = in_two_trees();
    let all = old_flow(&fixture);
    fixture.facts.files.clear();
    fixture.facts.new_values.clear();
    assert_eq!(old_flow(&fixture), all);
    let names = std::mem::take(&mut fixture.facts.old_files);
    assert_ne!(old_flow(&fixture), all);
    fixture.facts.files = names;
    assert_ne!(old_flow(&fixture), all);
}
