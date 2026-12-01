use super::{FrontIndex, Lookup, Record};

/// The record of a library: a glob import, a re-export with a new name, an inherent impl and a
/// trait impl of one type, a blanket impl for a reference to a type parameter, a function from a
/// macro call, and a function that a false `cfg` removes.
const LIBRARY: &str = r#"{"front":{"v":1,"items":[
 {"p":"k::inner","k":"module","s":["src/lib.rs",1,0]},
 {"p":"k::inner::Block","k":"struct","s":["src/lib.rs",2,4]},
 {"p":"k::inner::Shape","k":"trait","s":["src/lib.rs",3,4]},
 {"p":"k::inner::Shape::area","k":"associated function","s":["src/lib.rs",3,20]},
 {"p":"k::inner::Display","k":"trait","s":["src/lib.rs",3,60]},
 {"p":"k::inner::{impl#0}","k":"implementation","s":["src/lib.rs",4,4],"i":["k::inner::Block","",""]},
 {"p":"k::inner::{impl#0}::size","k":"associated function","s":["src/lib.rs",4,20]},
 {"p":"k::inner::{impl#1}","k":"implementation","s":["src/lib.rs",5,4],"i":["k::inner::Block","k::inner::Shape","Shape"]},
 {"p":"k::inner::{impl#1}::area","k":"associated function","s":["src/lib.rs",5,30]},
 {"p":"k::{impl#0}","k":"implementation","s":["src/lib.rs",6,0],"i":["&_","core::fmt::Display","std::fmt::Display"]},
 {"p":"k::{impl#0}::fmt","k":"associated function","s":["src/lib.rs",6,40]},
 {"p":"k::made_fn","k":"function","s":["src/lib.rs",7,0],"m":["make","k::make",true]},
 {"p":"k::outer","k":"module","s":["src/lib.rs",8,0]}],
 "names":[
 {"m":"k","n":"inner","s":"t","p":"k::inner","w":"d"},
 {"m":"k","n":"Block","s":"t","p":"k::inner::Block","w":"g"},
 {"m":"k","n":"made_fn","s":"v","p":"k::made_fn","w":"d"},
 {"m":"k","n":"outer","s":"t","p":"k::outer","w":"d"},
 {"m":"k","n":"Display","s":"t","p":"core::fmt::Display","w":"u"},
 {"m":"k::inner","n":"Block","s":"t","p":"k::inner::Block","w":"d"},
 {"m":"k::inner","n":"Shape","s":"t","p":"k::inner::Shape","w":"d"},
 {"m":"k::inner","n":"Display","s":"t","p":"k::inner::Display","w":"d"},
 {"m":"k::outer","n":"Brick","s":"t","p":"k::inner::Block","w":"u"}],
 "f":["src/lib.rs"],"off":[{"m":"k","n":"gone","r":[0,1,2],"c":"feature = \"nope\""},{"m":"k","n":"tests","r":[0,3,4],"c":"test"}]}}"#;

/// The record of the test unit of the library: the module `tests` and its test function.
const TEST_UNIT: &str = r#"{"front":{"v":1,"items":[
 {"p":"k::inner::Block","k":"struct","s":["src/lib.rs",2,4]},
 {"p":"k::tests","k":"module","s":["src/lib.rs",9,0]},
 {"p":"k::tests::t#1","k":"function","s":["src/lib.rs",10,4]}],
 "names":[{"m":"k","n":"tests","s":"t","p":"k::tests","w":"d"},{"m":"k::tests","n":"t","s":"v","p":"k::tests::t#1","w":"d"}],
 "off":[]}}"#;

fn index() -> FrontIndex {
    let records: Vec<Record> = [LIBRARY, TEST_UNIT].iter().filter_map(|text| Record::parse(text)).collect();
    assert_eq!(records.len(), 2, "the two records parse");
    FrontIndex::new(&records)
}

fn path(found: &Lookup<'_>) -> String {
    match found {
        Lookup::Item(item) => item.path.clone(),
        other => format!("{other:?}"),
    }
}

#[test]
fn a_written_path_resolves_by_the_tables_of_the_compiler() {
    let index = index();
    // A glob import, a re-export with a new name, and a definition: one item.
    assert_eq!(path(&index.resolve("k::Block")), "k::inner::Block");
    assert_eq!(path(&index.resolve("k::outer::Brick")), "k::inner::Block");
    // An associated item through a re-export: the inherent impl comes first.
    assert_eq!(path(&index.resolve("k::outer::Brick::size")), "k::inner::{impl#0}::size");
    assert_eq!(path(&index.resolve("k::Block::area")), "k::inner::{impl#1}::area");
    // A trait item, a qualified trait path, and a type hole of a reference.
    assert_eq!(path(&index.resolve("k::inner::Shape::area")), "k::inner::Shape::area");
    assert_eq!(path(&index.resolve("<k::Block as k::inner::Shape>::area")), "k::inner::{impl#1}::area");
    assert_eq!(path(&index.resolve("<&T as std::fmt::Display>::fmt")), "k::{impl#0}::fmt");
    // An item that a macro call makes has its macro and the place of the call.
    let Lookup::Item(made) = index.resolve("k::made_fn") else {
        panic!("the made item resolves")
    };
    assert_eq!((made.made_by.as_deref(), made.line), (Some("make"), 7));
    // An item of the test unit: the library has the module in `off`, the test unit has it.
    let Lookup::Item(test) = index.resolve("k::tests::t") else {
        panic!("the test item resolves")
    };
    assert_eq!(test.name(), "t");
    // One item in the library and in the test unit, with one place, is one item.
    assert!(matches!(index.resolve("k::inner::Block"), Lookup::Item(_)));
    // An item of a dependency through a `use` line.
    assert_eq!(index.resolve("k::Display"), Lookup::Outside("core::fmt::Display".to_string()));
}

#[test]
fn a_path_that_the_tables_do_not_have_gives_the_condition_or_the_nearest_names() {
    let index = index();
    let Lookup::Off(off) = index.resolve("k::gone") else {
        panic!("the item is off")
    };
    assert_eq!((off.cfg.as_str(), off.file.as_str(), off.start), ("feature = \"nope\"", "src/lib.rs", 1));
    assert_eq!(index.resolve("k::Blok"), Lookup::Missing(vec!["k::Block".to_string()]));
    assert_eq!(index.resolve("k::Block::siz"), Lookup::Missing(vec!["k::inner::Block::size".to_string()]));
    assert_eq!(index.resolve("other::Block"), Lookup::Missing(Vec::new()));
    // A qualified path with a trait that the type does not implement.
    assert!(matches!(index.resolve("<k::Block as std::fmt::Display>::fmt"), Lookup::Missing(_)));
    // [R111.8-6] A trait that resolves is the same trait only by its definition path: the local
    // trait `Display` is not the trait of the impl of `&T`, also with the same last name.
    assert!(matches!(index.resolve("<&T as k::inner::Display>::fmt"), Lookup::Missing(_)));
}

/// The record of a unit with two definitions of the module `word`: the unit compiles one, and a
/// false `cfg` removes the other one.
const TWINS: &str = r#"{"front":{"v":1,"items":[
 {"p":"k::word","k":"module","s":["src/lib.rs",9,0]},
 {"p":"k::word::fwd","k":"function","s":["src/lib.rs",10,4]}],
 "names":[{"m":"k","n":"word","s":"t","p":"k::word","w":"d"},{"m":"k::word","n":"fwd","s":"v","p":"k::word::fwd","w":"d"}],
 "f":["src/lib.rs"],"off":[{"m":"k","n":"word","r":[0,0,26],"c":"feature = \"tables\""}]}}"#;

#[test]
fn a_name_below_a_module_with_a_second_definition_under_a_false_cfg_gives_the_condition() {
    let records: Vec<Record> = [LIBRARY, TEST_UNIT, TWINS].iter().filter_map(|text| Record::parse(text)).collect();
    let index = FrontIndex::new(&records);
    // The definition that the unit compiles names its item.
    assert_eq!(path(&index.resolve("k::word::fwd")), "k::word::fwd");
    // A name that only the other definition can have: the condition of that definition.
    let Lookup::Off(off) = index.resolve("k::word::slow") else {
        panic!("the name can be in the code that a false `cfg` removes")
    };
    assert_eq!((off.name.as_str(), off.cfg.as_str()), ("word", "feature = \"tables\""));
    // The negative case: a module that one unit removes and another unit compiles is one
    // definition, so a name that it does not have is missing.
    assert!(matches!(index.resolve("k::tests::nope"), Lookup::Missing(_)));
}

/// The record of a unit with three definitions of the module `word`: the unit compiles the
/// second one (its item has the condition of its true `cfg`), and a false `cfg` removes the
/// first one and the third one.
const THREE: &str = r#"{"front":{"v":1,"items":[
 {"p":"k::word","k":"module","s":["src/lib.rs",9,0],"c":"all(feature = \"a\", not(feature = \"b\"))"},
 {"p":"k::word::fwd","k":"function","s":["src/lib.rs",10,4]}],
 "names":[{"m":"k","n":"word","s":"t","p":"k::word","w":"d"},{"m":"k::word","n":"fwd","s":"v","p":"k::word::fwd","w":"d"}],
 "f":["src/lib.rs"],"off":[{"m":"k","n":"word","r":[0,6,20],"c":"feature = \"b\""},{"m":"k","n":"word","r":[0,200,220],"c":"not(feature = \"a\")"}]}}"#;

#[test]
fn a_module_with_three_definitions_gives_the_compiled_one_with_its_condition_and_each_removed_one() {
    let records: Vec<Record> = [LIBRARY, THREE].iter().filter_map(|text| Record::parse(text)).collect();
    let index = FrontIndex::new(&records);
    let found = index.definitions("k", "word").expect("three definitions");
    let compiled: Vec<(&str, usize, Option<&str>)> = found
        .compiled
        .iter()
        .map(|item| (item.file.as_str(), item.line, item.cfg.as_deref()))
        .collect();
    assert_eq!(compiled, [("src/lib.rs", 9, Some("all(feature = \"a\", not(feature = \"b\"))"))]);
    let off: Vec<&str> = found.off.iter().map(|off| off.cfg.as_str()).collect();
    assert_eq!(off, ["feature = \"b\"", "not(feature = \"a\")"]);
    // A name that the compiled definition does not have: each removed definition.
    let Lookup::Off(first) = index.resolve("k::word::slow") else {
        panic!("the name can be in the code that a false `cfg` removes")
    };
    assert_eq!(index.off_definitions(first).len(), 2);
    // The negative cases: a name with one definition, and a module that one unit removes and
    // another unit compiles.
    assert!(index.definitions("k::word", "fwd").is_none());
    assert!(index.definitions("k", "tests").is_none());
}
