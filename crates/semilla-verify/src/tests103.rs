//! Unit tests of design 103: the field table, the new code in the old names, the signatures, the
//! pairs that Semilla derives, and the identity of an item. The texts are records of the driver:
//! the conversion functions of an intent file and the bodies of two trees.

use super::*;

/// Writes one tree of the crate `NAME` with one file `src/lib.rs`.
fn tree(name: &str, lib: &str) -> (tempfile::TempDir, Workspace) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("Cargo.toml"),
        format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"),
    )
    .unwrap();
    std::fs::create_dir_all(dir.path().join("src")).unwrap();
    std::fs::write(dir.path().join("src/lib.rs"), lib).unwrap();
    let ws = Workspace::load_for_tests(dir.path()).unwrap();
    (dir, ws)
}

const BITS: &str = "fn _(_1: (u32, usize)) -> after::bits::Bits {
    let _0: after::bits::Bits;
    bb0: {
        _0 = adt after::bits::Bits fields {after::bits::Bits.0: (_1.0: u32), after::bits::Bits.1: (_1.1: usize)};
        return;
    }
}
";

const WIDE: &str = "fn _(_1: before::shop::Wide) -> after::shop::Wide {
    let _0: after::shop::Wide;
    let _2: u64;
    let _3: u64;
    let _4: (u64, bool);
    let _5: u8;
    bb0: {
        _2 = (_1.before::shop::Wide.a: u32) as u64 (IntToInt);
        _3 = (_1.before::shop::Wide.b: u32) as u64 (IntToInt);
        _4 = CheckedAdd(_2, _3);
        assert(!(_4.1: bool), overflow Add(_2, _3)) -> [success: bb1, unwind continue];
    }
    bb1: {
        _5 = const fn() -> u8 {<u8 as std::default::Default>::default}() -> [return: bb2, unwind continue];
    }
    bb2: {
        _0 = adt after::shop::Wide fields {after::shop::Wide.a: (_1.before::shop::Wide.a: u32), after::shop::Wide.d: _5, after::shop::Wide.sum: (_4.0: u64)};
        return;
    }
}
";

/// A conversion whose result is a call: Semilla does not read the fields of a call.
const POS_CALL: &str = "fn _(_1: before::shop::Pos) -> after::shop::Pos {
    let _0: after::shop::Pos;
    let _2: u32;
    bb0: {
        _2 = (_1.before::shop::Pos.line: u32);
        _0 = const fn(u32) -> after::shop::Pos {after::shop::Pos::new}(move _2) -> [return: bb1, unwind continue];
    }
    bb1: {
        return;
    }
}
";

fn bits_map() -> TypeMap {
    let (_a, old) = tree("bits", "pub fn f() {}\n");
    let (_b, new) = tree("bits", "pub struct Bits(pub u32, pub usize);\n");
    read_table(BITS, [&old, &new]).unwrap()
}

fn wide_map() -> TypeMap {
    let (_a, old) = tree("shop", "pub struct Wide { pub a: u32, pub b: u32, pub c: u64 }\n");
    let (_b, new) = tree("shop", "pub struct Wide { pub a: u32, pub sum: u64, pub d: u8 }\n");
    read_table(WIDE, [&old, &new]).unwrap()
}

// rule+ R103.2-1
// rule- R103.2-1
#[test]
fn the_field_table_has_one_line_for_each_field_of_the_two_types() {
    let map = wide_map();
    let kinds: Vec<(&str, &str, &str)> = map
        .lines
        .iter()
        .map(|line| (line.kind.as_str(), line.new.as_str(), line.old.as_str()))
        .collect();
    assert_eq!(
        kinds,
        vec![
            ("maps", "shop::Wide.a", "shop::Wide.a"),
            ("new", "shop::Wide.d", ""),
            ("computed", "shop::Wide.sum", ""),
            ("dropped", "", "shop::Wide.c")
        ],
        "{:?}",
        map.lines
    );
    assert!(map.lines[1].detail.contains("a call with no input"), "{:?}", map.lines[1]);
    assert!(map.lines[2].detail.contains("`shop::Wide.a`, `shop::Wide.b`"), "{:?}", map.lines[2]);
    // The negative case: a result that is a call has no field table.
    let (_a, old) = tree("shop", "pub struct Pos { pub line: u32 }\n");
    let (_b, new) = tree("shop", "pub struct Pos { pub row: u32 }\n");
    let error = read_table(POS_CALL, [&old, &new]).unwrap_err();
    assert!(error.contains("is not a value of `shop::Pos` made at its place"), "{error}");
}

const ADVANCE_OLD: &str = "fn _(_1: &mut (u32, usize), _2: usize) -> () {
    let _0: ();
    let _3: u32;
    let _4: usize;
    let _5: (usize, bool);
    bb0: {
        _3 = ((*_1).0: u32);
        _4 = ((*_1).1: usize);
        _5 = CheckedAdd(_2, _4);
        assert(!(_5.1: bool), overflow Add(_2, _4)) -> [success: bb1, unwind continue];
    }
    bb1: {
        (*_1) = tuple(_3, (_5.0: usize));
        _0 = const ();
        return;
    }
}
";

const ADVANCE_NEW: &str = "fn _(_1: &mut bits::Bits, _2: usize) -> () {
    let _0: ();
    let _3: u32;
    let _4: usize;
    let _5: (usize, bool);
    let _6: bits::Bits;
    bb0: {
        _3 = ((*_1).bits::Bits.0: u32);
        _4 = ((*_1).bits::Bits.1: usize);
        _5 = CheckedAdd(_2, _4);
        assert(!(_5.1: bool), overflow Add(_2, _4)) -> [success: bb1, unwind continue];
    }
    bb1: {
        _6 = adt bits::Bits fields {bits::Bits.0: _3, bits::Bits.1: (_5.0: usize)};
        (*_1) = _6;
        _0 = const ();
        return;
    }
}
";

fn table(old: &str, new: &str, pairs: &[(usize, usize, bool)]) -> MirTable {
    MirTable {
        texts: [old.to_string(), new.to_string()],
        pairs: pairs.to_vec(),
        ..MirTable::default()
    }
}

// rule+ R103.3-1
// rule- R103.3-1
#[test]
fn an_element_follows_when_it_is_equal_under_the_type_map_and_the_field_map() {
    let map = bits_map();
    let check = check_body(
        &map,
        &table(
            ADVANCE_OLD,
            ADVANCE_NEW,
            &[
                (0, 0, false),
                (1, 1, false),
                (2, 2, true),
                (3, 3, true),
                (4, 5, false),
                (5, 6, true),
                (6, 7, true),
            ],
        ),
    );
    assert!(check.all(), "{check:?}");
    // The struct value that the new code makes in a temporary folds into its one use.
    assert!(check.equal[1].contains(&4) && check.equal[1].contains(&5), "{check:?}");
    // The negative case: the new code adds one more value, so its element does not follow.
    let more = ADVANCE_NEW.replace("bits::Bits.1: (_5.0: usize)}", "bits::Bits.1: const usize = 1}");
    let check = check_body(
        &map,
        &table(
            ADVANCE_OLD,
            &more,
            &[
                (0, 0, false),
                (1, 1, false),
                (2, 2, true),
                (3, 3, true),
                (4, 5, false),
                (5, 6, true),
                (6, 7, true),
            ],
        ),
    );
    assert!(!check.all() && !check.differ[1].is_empty(), "{check:?}");
    // The negative case: the new code reads another local of the same type (the texts with no
    // local numbers are equal), so its element does not follow.
    let other = ADVANCE_NEW.replace("        _5 = CheckedAdd(_2, _4);", "        _5 = CheckedAdd(_2, _2);");
    let check = check_body(&map, &table(ADVANCE_OLD, &other, &[]));
    assert!(!check.all() && !check.differ[1].is_empty(), "{check:?}");
}

/// The old body of a write through a reference of a type with drop code (a generic part).
const TAKE_OLD: &str = "fn _(_1: &mut (I, usize)) -> usize generics <I#0, P#1> {
    let _0: usize;
    let _2: bool;
    let _3: bool;
    let _4: &(I, usize);
    let _5: (I, usize);
    let _6: I;
    let _7: I;
    let _8: (usize, bool);
    bb0: {
        _2 = const bool = false;
        _3 = const bool = false;
        _4 = &shared (*_1);
        _5 = const for<'a> fn(&'a (I, usize)) -> (I, usize) {<(I, usize) as std::clone::Clone>::clone}(_4) -> [return: bb1, unwind continue];
    }
    bb1: {
        _2 = const bool = true;
        _6 = (_5.0: I);
        _2 = const bool = false;
        _3 = const bool = true;
        _7 = _6;
        _8 = CheckedAdd((_5.1: usize), const usize = 1);
        assert(!(_8.1: bool), overflow Add((_5.1: usize), const usize = 1)) -> [success: bb2, unwind: bb5];
    }
    bb2: {
        drop((*_1)) -> [return: bb3, unwind: bb4];
    }
    bb3: {
        _3 = const bool = false;
        (*_1) = tuple(_7, (_8.0: usize));
        return;
    }
    bb4: {
        _3 = const bool = false;
        (*_1) = tuple(_7, (_8.0: usize));
        goto -> bb5;
    }
    bb5: {
        resume;
    }
}
";

const TAKE_NEW: &str = "fn _(_1: &mut shop::Bits<I>) -> usize generics <I#0, P#1> {
    let _0: usize;
    let _2: bool;
    let _3: bool;
    let _4: &shop::Bits<I>;
    let _5: shop::Bits<I>;
    let _6: I;
    let _7: I;
    let _8: (usize, bool);
    let _9: shop::Bits<I>;
    bb0: {
        _2 = const bool = false;
        _3 = const bool = false;
        _4 = &shared (*_1);
        _5 = const for<'a> fn(&'a shop::Bits<I>) -> shop::Bits<I> {<shop::Bits<I> as std::clone::Clone>::clone}(_4) -> [return: bb1, unwind continue];
    }
    bb1: {
        _2 = const bool = true;
        _6 = (_5.shop::Bits.0: I);
        _2 = const bool = false;
        _3 = const bool = true;
        _7 = _6;
        _8 = CheckedAdd((_5.shop::Bits.1: usize), const usize = 1);
        assert(!(_8.1: bool), overflow Add((_5.shop::Bits.1: usize), const usize = 1)) -> [success: bb2, unwind: bb5];
    }
    bb2: {
        _3 = const bool = false;
        _9 = adt shop::Bits::<I> fields {shop::Bits.0: _7, shop::Bits.1: (_8.0: usize)};
        drop((*_1)) -> [return: bb3, unwind: bb4];
    }
    bb3: {
        (*_1) = _9;
        return;
    }
    bb4: {
        (*_1) = _9;
        goto -> bb5;
    }
    bb5: {
        resume;
    }
}
";

const GENERIC: &str = "fn _(_1: (I, usize)) -> after::shop::Bits<I> generics <I#0> {
    let _0: after::shop::Bits<I>;
    bb0: {
        _0 = adt after::shop::Bits::<I> fields {after::shop::Bits.0: (_1.0: I), after::shop::Bits.1: (_1.1: usize)};
        return;
    }
}
";

// rule+ R103.3-1
#[test]
fn a_struct_value_made_before_the_drop_of_its_place_is_the_tuple_made_after_it() {
    let (_a, old) = tree("shop", "pub fn f() {}\n");
    let (_b, new) = tree("shop", "pub struct Bits<I>(pub I, pub usize);\n");
    let map = read_table(GENERIC, [&old, &new]).unwrap();
    // The drop flag `_3` of the old body is a flag of the new body too, set at another place:
    // the texts differ, so the body does not follow (the order of the flags is a part of the code).
    let check = check_body(&map, &table(TAKE_OLD, TAKE_NEW, &[]));
    assert!(!check.all(), "{check:?}");
    // With the flag at the same place, the value made before the drop is the value of the tuple.
    let same_flags = TAKE_NEW
        .replace("        _3 = const bool = false;\n        _9 = adt", "        _9 = adt")
        .replace(
            "    bb3: {\n        (*_1) = _9;",
            "    bb3: {\n        _3 = const bool = false;\n        (*_1) = _9;",
        )
        .replace(
            "    bb4: {\n        (*_1) = _9;",
            "    bb4: {\n        _3 = const bool = false;\n        (*_1) = _9;",
        );
    let check = check_body(&map, &table(TAKE_OLD, &same_flags, &[]));
    assert!(check.all(), "{check:?}");
}

// rule+ R103.3-3
// rule- R103.3-3
#[test]
fn a_signature_follows_when_it_changes_only_by_the_map() {
    let map = bits_map();
    assert!(map.text_follows("b : & mut (u32 , usize)", "b : & mut Bits"));
    assert!(map.text_follows("-> (u32 , usize)", "-> bits :: Bits"));
    // The negative cases: one more parameter, another type with the same text, no change.
    assert!(!map.text_follows("b : & mut (u32 , usize)", "b : & mut Bits , extra : u8"));
    assert!(!map.text_follows("b : & mut (u32 , u8)", "b : & mut Bits"));
    assert!(!map.text_follows("b : u32", "b : u32"));
    let check = check_body(&map, &table(ADVANCE_OLD, &ADVANCE_NEW.replace("_2: usize) -> ()", "_2: u64) -> ()"), &[]));
    assert!(!check.signature, "{check:?}");
}

// rule+ R103.3-2
// rule- R103.3-2
#[test]
fn a_use_of_a_field_with_no_maps_line_names_its_line() {
    let map = wide_map();
    assert_eq!(map.back("_0 = ((*_1).shop::Wide.sum: u64)"), Err(Miss::Line(2)));
    assert_eq!(map.back("_0 = ((*_1).shop::Wide.d: u8)"), Err(Miss::Line(1)));
    // The negative case: a field with a "maps" line follows.
    assert_eq!(
        map.back("_0 = ((*_1).shop::Wide.a: u32)"),
        Ok("_0 = ((*_1).shop::Wide.a: u32)".to_string())
    );
}

// rule+ R103.5-1
// rule- R103.5-2
#[test]
fn one_field_map_that_fits_is_a_pair_that_semilla_derives() {
    let fields = |list: &[(&str, &str)]| list.iter().map(|(name, ty)| (name.to_string(), ty.to_string())).collect::<Vec<_>>();
    let maps = fitting_maps(&fields(&[("0", "u32"), ("1", "usize")]), &fields(&[("0", "u32"), ("1", "usize")]));
    assert_eq!(maps.len(), 1, "{maps:?}");
    // The negative case: the types do not fit.
    assert_eq!(
        fitting_maps(&fields(&[("0", "u32"), ("1", "usize")]), &fields(&[("0", "u64"), ("1", "usize")])),
        [] as [std::vec::Vec<(std::string::String, std::string::String)>; 0]
    );
}

// rule+ R103.5-2
// rule- R103.5-1
#[test]
fn two_field_maps_that_fit_are_a_tie() {
    let fields = |list: &[(&str, &str)]| list.iter().map(|(name, ty)| (name.to_string(), ty.to_string())).collect::<Vec<_>>();
    let maps = fitting_maps(&fields(&[("0", "u32"), ("1", "u32")]), &fields(&[("0", "u32"), ("1", "u32")]));
    assert_eq!(maps.len(), 2, "{maps:?}");
    assert_ne!(maps[0], maps[1]);
}

// rule+ R103.6-1
// rule- R103.6-1
#[test]
fn a_printed_path_of_a_re_export_is_the_path_of_its_definition() {
    let pairs = vec![("before::shop::Core".to_string(), "before::shop::inner::Core".to_string())];
    assert_eq!(
        defined_text(
            "_0 = const for<'a> fn(&'a before::shop::Core) -> usize {before::shop::Core::count}(_1)",
            &pairs
        ),
        "_0 = const for<'a> fn(&'a before::shop::inner::Core) -> usize {before::shop::inner::Core::count}(_1)"
    );
    // The negative cases: a longer name, a path of another module, and an item with the same
    // last name in another module stay.
    assert_eq!(defined_text("before::shop::CoreExt", &pairs), "before::shop::CoreExt");
    assert_eq!(defined_text("before::other::shop::Core", &pairs), "before::other::shop::Core");
    assert_eq!(defined_text("before::shop::a::Core", &pairs), "before::shop::a::Core");
    // A module `core` of a crate is not the standard library (T5 of the second trial).
    assert_eq!(
        crate::rewrites::std_paths("{depot::map::core::Store::<K, V>::borrow_mut}"),
        "{depot::map::core::Store::<K, V>::borrow_mut}"
    );
    assert_eq!(
        crate::rewrites::std_paths("{std::ops::Range::<usize>::len}"),
        "{core::ops::Range::<usize>::len}"
    );
}
