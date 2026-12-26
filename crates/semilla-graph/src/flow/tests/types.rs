//! Which calls only borrow, copy, or convert a value.

use crate::facts::ValueType;
use crate::flow::types::{Callee, ItemFlow, TypeTable};

fn value(text: &str) -> ValueType {
    ValueType {
        start: 0,
        end: 0,
        text: text.to_string(),
        coerced: None,
        item: None,
    }
}

fn iterator(item: &str) -> ValueType {
    ValueType {
        item: Some(item.to_string()),
        ..value("Iter")
    }
}

/// A method with no proof about its items.
fn named(name: &str) -> Callee<'_> {
    Callee {
        name,
        items: ItemFlow::Other,
    }
}

/// A method with a proof about its items.
fn proved(items: ItemFlow) -> Callee<'static> {
    Callee { name: "made", items }
}

/// A project in which the compiler changes each first type to the second type, two times.
fn table(changes: &[(&str, &str)]) -> TypeTable {
    let coerced = |(from, to): &(&str, &str)| ValueType {
        coerced: Some((*to).to_string()),
        ..value(from)
    };
    let values: Vec<ValueType> = changes.iter().chain(changes).map(coerced).collect();
    TypeTable::new(values.iter())
}

#[test]
fn a_reference_has_the_data_of_its_type() {
    let table = TypeTable::default();
    assert_eq!(table.data("&'a mut Vec<&'static u8, Global>"), "Vec<u8>");
}

#[test]
fn a_type_and_the_type_that_it_changes_to_have_the_same_data() {
    let table = table(&[("&String", "&str"), ("&Vec<u8>", "&[u8]")]);
    assert_eq!(table.data("String"), "str");
    assert_eq!(table.data("Vec<String>"), "[str]");
    assert_eq!(table.data("(Vec<u16>, [String; 4])"), "([u16], [str])");
}

#[test]
fn one_change_of_a_type_is_not_a_rule() {
    let change = ValueType {
        coerced: Some("&str".to_string()),
        ..value("&String")
    };
    assert_eq!(TypeTable::new([change].iter()).data("String"), "String");
}

#[test]
fn types_that_change_to_each_other_have_an_end() {
    let table = table(&[("One", "Two"), ("Two", "One")]);
    assert_eq!(table.data("One"), "One");
}

#[test]
fn a_call_with_a_word_for_the_owner_keeps_the_value() {
    let table = table(&[("&String", "&str")]);
    assert!(table.same(named("clone"), &value("&Name"), &value("Name")));
    assert!(table.same(named("as_deref"), &value("Option<String>"), &value("Option<&str>")));
    assert!(!table.same(named("next"), &value("Name"), &value("Name")));
    assert!(!table.same(named("into"), &value("Name"), &value("Other")));
}

#[test]
fn a_call_with_the_name_of_its_result_keeps_the_value() {
    let table = table(&[("&String", "&str")]);
    assert!(table.same(named("to_string"), &value("&str"), &value("String")));
    assert!(!table.same(named("to_string"), &value("u8"), &value("String")));
    assert!(!table.same(named("to_lowercase"), &value("&str"), &value("String")));
}

#[test]
fn a_type_that_is_not_known_shows_its_call() {
    let table = TypeTable::default();
    assert!(!table.same(named("clone"), &value("Vec<{unknown}>"), &value("Vec<{unknown}>")));
}

#[test]
fn a_method_that_gives_all_items_of_a_list_keeps_the_value() {
    let table = table(&[("&Vec<u8>", "&[u8]")]);
    let iter = proved(ItemFlow::Gives);
    assert!(table.same(iter, &value("Vec<Name>"), &iterator("&Name")));
    assert!(table.same(iter, &value("Map<Key, Name>"), &iterator("(Key, Name)")));
    assert!(!table.same(iter, &value("Vec<Name>"), &iterator("Other")));
}

#[test]
fn a_method_that_collects_all_items_in_a_list_keeps_the_value() {
    let table = table(&[("&Vec<u8>", "&[u8]")]);
    let collect = proved(ItemFlow::Collects);
    assert!(table.same(collect, &iterator("&Name"), &value("Vec<Name>")));
    assert!(!table.same(collect, &iterator("Name"), &value("Vec<Other>")));
    assert!(!table.same(collect, &iterator("Name"), &value("Set<Name>")));
}

#[test]
fn a_method_with_no_proof_can_change_the_order_of_the_items() {
    let table = table(&[("&Vec<u8>", "&[u8]")]);
    for name in ["iter", "sorted_iter", "into", "drain"] {
        assert!(!table.same(named(name), &value("Vec<Name>"), &iterator("Name")), "{name}");
    }
    for name in ["collect", "into_sorted_vec"] {
        assert!(!table.same(named(name), &iterator("Name"), &value("Vec<Name>")), "{name}");
    }
}

#[test]
fn a_reference_to_an_iterator_keeps_its_value_in_a_clone() {
    let range = ValueType {
        text: "Range<usize>".to_string(),
        ..iterator("usize")
    };
    assert!(TypeTable::default().same(named("clone"), &value("&Range<usize>"), &range));
}

#[test]
fn an_adapter_that_can_change_the_order_shows() {
    let table = TypeTable::default();
    assert!(table.same(named("cloned"), &iterator("&Name"), &iterator("Name")));
    assert!(!table.same(named("rev"), &iterator("Name"), &iterator("Name")));
}

#[test]
fn a_type_has_a_short_name() {
    assert_eq!(TypeTable::name("&BTreeSet<String>").as_deref(), Some("BTreeSet"));
    assert_eq!(TypeTable::name("Option<Vec<u8>>").as_deref(), Some("Option of Vec"));
    assert_eq!(TypeTable::name("Result<[u8], Error>").as_deref(), Some("Result of list"));
    assert_eq!(TypeTable::name("(u8, u8)"), None);
    assert_eq!(TypeTable::name("dyn Name"), None);
}

#[test]
fn the_form_of_a_type_keeps_the_place_of_its_arguments() {
    let table = table(&[
        ("Own<Name>", "Pair<Name, Names, My_Name>"),
        ("Two<u8, 0>", "Three<u8, 0, u8>"),
        ("String", "str"),
    ]);
    assert_eq!(table.data("Own<One>"), "Pair<One, Names, My_Name>");
    assert_eq!(table.data("Two<One, 4>"), "Three<One, 4, One>");
    assert_eq!(table.data("_Name<String>"), "_Name<str>");
}

#[test]
fn a_change_that_loses_data_is_not_a_rule() {
    let table = table(&[("Pair<u8>", "Name"), ("Name", "[u8]"), ("Own<u8>", "Box<dyn Show<u8>>")]);
    assert_eq!(table.data("Pair<u8>"), "Pair<u8>");
    assert_eq!(table.data("Name"), "Name");
    assert_eq!(table.data("Own<u8>"), "Own<u8>");
}

#[test]
fn half_of_the_changes_of_a_type_are_not_a_rule() {
    let table = table(&[("Name", "One"), ("Name", "Two")]);
    assert_eq!(table.data("Name"), "Name");
}

#[test]
fn a_call_can_have_the_name_of_its_result_in_two_words() {
    let table = table(&[("&PathBuf", "&Path")]);
    assert!(table.same(named("into_path_buf"), &value("&Path"), &value("PathBuf")));
    assert!(!table.same(named("into_other_name"), &value("&Path"), &value("PathBuf")));
}
