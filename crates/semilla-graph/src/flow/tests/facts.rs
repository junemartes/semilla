//! What the flow takes from the index and from the types.

use super::{FILE, Fixture, NONE};
use crate::facts::{Home, Meaning, Name, Place, Symbol};
use crate::flow::{FlowInput, ProjectFacts};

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

#[test]
fn an_old_file_has_the_types_of_the_old_tree() {
    let mut fixture = Fixture::new("fn a() {\n    b.clone();\n}\n")
        .value("b", "Name")
        .value("b.clone()", "Name");
    fixture.facts.old_values = std::mem::take(&mut fixture.facts.new_values);
    assert_eq!(fixture.signs("u"), NONE);
    let project = ProjectFacts::new(&fixture.facts);
    let input = FlowInput {
        text: fixture.text,
        facts: project.old_file(FILE),
    };
    assert_eq!(fixture.draw_signs(&input.old_flow(), "u"), ["u .", "u clone", "u (", "u )"]);
}

/// The quiet signs of a call from an iterator to a list of the same items.
fn quiet_list(id: &str, signature: &str) -> Vec<String> {
    let symbol = Symbol {
        id: id.to_string(),
        signature: signature.to_string(),
        ..Symbol::default()
    };
    let fixture = Fixture::new("fn a() {\n    names.made();\n}\n").item("made", symbol);
    let mut fixture = fixture.value("names.made()", "[Name; 2]").value("names", "Iter<Name>");
    let values = fixture.facts.new_values.get_mut(FILE).expect("the values of the file");
    values[1].item = Some("Name".to_string());
    fixture.signs("u")
}

#[test]
fn only_a_method_of_the_language_that_gives_the_choice_of_its_caller_is_a_quiet_list() {
    let choice = "pub fn made<B>(self) -> B\nwhere\n    B: FromIterator<Self::Item>,";
    let quiet = ["u .", "u made", "u (", "u )"];
    assert_eq!(quiet_list("rust-analyzer cargo core 1 lib/iter/Iterator#made().", choice), quiet);
    assert_eq!(
        quiet_list("rust-analyzer cargo core 1 lib/iter/Iterator#made().", "fn made(self) -> Vec<Name>"),
        NONE
    );
    // A trait of a project can sort the items.
    assert_eq!(quiet_list("rust-analyzer cargo own 1 lib/Iterator#made().", choice), NONE);
    assert_eq!(quiet_list("rust-analyzer cargo core 1 lib/iter/SortIterator#made().", choice), NONE);
    // The own version of a type can sort the items.
    assert_eq!(
        quiet_list("rust-analyzer cargo core 1 lib/iter/impl#[Iter][Iterator]made().", choice),
        NONE
    );
    assert_eq!(quiet_list("", choice), NONE);
}

#[test]
fn a_list_from_a_method_with_no_name_in_the_index_shows() {
    let choice = "pub fn made<B>(self) -> B";
    let mut fixture = Fixture::new("fn a() {\n    names.made();\n}\n")
        .value("names", "Iter<Name>")
        .value("names.made()", "[Name; 2]");
    fixture.facts.new_values.get_mut(FILE).expect("the values of the file")[0].item = Some("Name".to_string());
    assert_eq!(fixture.signs("u"), NONE);
    let symbol = Symbol {
        id: "rust-analyzer cargo core 1 lib/iter/Iterator#made().".to_string(),
        signature: choice.to_string(),
        ..Symbol::default()
    };
    assert_eq!(fixture.item("made", symbol).signs("u"), ["u .", "u made", "u (", "u )"]);
}
