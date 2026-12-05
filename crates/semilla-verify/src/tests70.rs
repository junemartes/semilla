//! The tests of batch 11b (design 70): the names and the identity come from the compiler.

use crate::records::testing::{TestDef, give};

// rule- R70.1-1
#[test]
fn the_line_of_the_names_shows_only_for_a_step_with_no_record() {
    let mut report = semilla_core::StepReport::default();
    assert!(
        report
            .expansion_section(false)
            .iter()
            .all(|line| !line.starts_with("names from the text"))
    );
    report.names_gap = Some("the records of the compiler have no name record (a record of an earlier driver)".into());
    assert_eq!(
        report.expansion_section(false),
        ["names from the text: the records of the compiler have no name record (a record of an earlier driver)"]
    );
}

const UNSAFE_WORDS: &str = "pub fn inc(n: u32) -> u32 {\n    // This is not unsafe.\n    let _ = \"unsafe\";\n    n + 2\n}\n";

// rule+ R70.2-1
// rule- R70.2-1
#[test]
fn the_unsafe_state_of_a_body_comes_from_the_record() {
    let (_dir, ws) = crate::tests::load(UNSAFE_WORDS);
    give(
        &ws,
        &[TestDef {
            item: "demo::inc",
            ..TestDef::default()
        }],
        &[],
    );
    assert_eq!(crate::records::item_unsafe(&ws, "demo::inc"), Some(false));
    give(
        &ws,
        &[TestDef {
            item: "demo::inc",
            unsafe_def: true,
            ..TestDef::default()
        }],
        &[],
    );
    assert_eq!(crate::records::item_unsafe(&ws, "demo::inc"), Some(true));
    // No record: no answer (the tokens decide).
    let (_dir, ws) = crate::tests::load(UNSAFE_WORDS);
    assert_eq!(crate::records::item_unsafe(&ws, "demo::inc"), None);
}

const LOCAL_NAME: &str = "pub type Block = usize;\n\npub fn width(b: Block) -> Block {\n    let wide: Block = b * 2;\n    wide + 1\n}\n";

// rule+ R70.2-1
#[test]
fn a_use_that_the_compiler_resolves_to_built_code_gives_no_cfg_note() {
    let (_dir, ws) = crate::tests::load(LOCAL_NAME);
    let text = ws.rust_files["src/lib.rs"].clone();
    let at = |word: &str, nth: usize| text.match_indices(word).nth(nth).map(|(at, _)| at).map(crate::num::count_i64).unwrap();
    let item = &ws.items["demo::width"];
    let (_, start, end) = ws.item_place(item).unwrap();
    let (alias_start, alias_end) = ws.item_place(&ws.items["demo::Block"]).map(|(_, s, e)| (s, e)).unwrap();
    let record: semilla_core::namerec::Record = serde_json::from_value(serde_json::json!({
        "f": ["src/lib.rs"],
        "d": [
            {"p": "demo::width", "n": "width", "k": "function", "s": [0, start, end], "i": [0, start, end]},
            {"p": "demo::Block", "n": "Block", "k": "type alias", "s": [0, alias_start, alias_end], "i": [0, alias_start, alias_end]}
        ],
        "p": [[0, at("wide", 0), at("wide", 0) + 4, -1], [0, at("wide", 1), at("wide", 1) + 4, -1],
              [0, at("Block", 1), at("Block", 1) + 5, 1], [0, at("Block", 2), at("Block", 2) + 5, 1], [0, at("Block", 3), at("Block", 3) + 5, 1]],
        "c": [{"r": [0, 0, 0], "v": false, "k": "cfg", "t": "target_feature = \"avx512f\"", "s": "wide"},
              {"r": [0, 0, 0], "v": false, "k": "cfg", "t": "target_feature = \"avx512f\"", "s": "Block"}]
    }))
    .unwrap();
    ws.names.set(Some(std::sync::Arc::new(semilla_core::namerec::NameIndex::new([(
        "demo.lib.aaaa",
        &record,
    )]))));
    // `wide` is a local binding; `Block` is the alias that the configuration builds.
    assert_eq!(
        crate::records::cfg_use([&ws, &ws], "demo::width", "`wide` (under `#[cfg(target_feature=\"avx512f\")]`)"),
        None
    );
    assert_eq!(
        crate::records::cfg_use([&ws, &ws], "demo::width", "`Block` (2 definitions, one under `#[cfg(`)"),
        None
    );
    // A definition that the driver names by its path: the compiler resolved it in this
    // configuration.
    assert_eq!(
        crate::records::cfg_use([&ws, &ws], "demo::width", "`demo::simd::Block` (an item under `cfg`)"),
        None
    );
    // A `cfg` attribute or a macro call of the body itself stays.
    assert_eq!(
        crate::records::cfg_use([&ws, &ws], "demo::width", "`cfg!(unix)`").as_deref(),
        Some("`cfg!(unix)`")
    );
}

// rule- R70.2-1
#[test]
fn a_use_that_the_record_does_not_resolve_or_with_no_record_keeps_the_note() {
    let (_dir, ws) = crate::tests::load(LOCAL_NAME);
    let entry = "`wide` (under `#[cfg(x)]`)";
    // No record: the text rule (R70.1-1).
    assert_eq!(crate::records::cfg_use([&ws, &ws], "demo::width", entry).as_deref(), Some(entry));
    // A record with no use of the name: the text has more uses than the record, and the note
    // says so.
    give(
        &ws,
        &[TestDef {
            item: "demo::width",
            ..TestDef::default()
        }],
        &["wide"],
    );
    assert_eq!(
        crate::records::cfg_use([&ws, &ws], "demo::width", entry).as_deref(),
        Some("`wide` (under `#[cfg(x)]`; the record of the compiler does not resolve each use of the name)")
    );
}

const GUARD: &str = "pub struct Guard;\n\n#[cfg(not(unix))]\nimpl Drop for Guard {\n    fn drop(&mut self) {}\n}\n\npub fn keep() -> u32 {\n    let _h = Guard;\n    1\n}\n";

// rule+ R70.2-1
// rule- R70.2-1
#[test]
fn a_type_with_a_part_that_the_configuration_does_not_build_keeps_its_cfg_note() {
    let (_dir, ws) = crate::tests::load(GUARD);
    let entry = "`demo::Guard` (a type with an `impl` under `#[cfg(not(unix))]`)";
    // The record has the type and no definition of the `impl` under the false `cfg`.
    give(
        &ws,
        &[
            TestDef {
                item: "demo::Guard",
                ..TestDef::default()
            },
            TestDef {
                item: "demo::keep",
                ..TestDef::default()
            },
        ],
        &[],
    );
    assert_eq!(
        crate::records::cfg_use([&ws, &ws], "demo::keep", entry).as_deref(),
        Some("`demo::Guard` (a type with an `impl` under `#[cfg(not(unix))]`; the configuration does not build a part of it)")
    );
    // The configuration builds the `impl`: the record has it, and the use gives no note.
    let impl_path = ws.items.keys().find(|key| key.contains("impl <Guard as Drop>")).unwrap().clone();
    give(
        &ws,
        &[
            TestDef {
                item: "demo::Guard",
                ..TestDef::default()
            },
            TestDef {
                item: "demo::keep",
                ..TestDef::default()
            },
            TestDef {
                item: &impl_path,
                ..TestDef::default()
            },
        ],
        &[],
    );
    assert_eq!(crate::records::cfg_use([&ws, &ws], "demo::keep", entry), None);
}

const DOCUMENTED: &str = "pub type Block = usize;\n\n/// Uses `Block`.\n#[doc(alias = \"w\")]\npub fn width(b: Block) -> Block {\n    b\n}\n";

// rule+ R70.2-1
#[test]
fn an_item_with_doc_comments_has_the_record_of_its_definition() {
    // The place of the item starts at its doc comment; the definition of the record starts at
    // `pub fn`. The uses of `Block` resolve.
    let (_dir, ws) = crate::tests::load(DOCUMENTED);
    let text = ws.rust_files["src/lib.rs"].clone();
    let def_start = crate::num::count_i64(text.find("pub fn").unwrap());
    let at = |nth: usize| text.match_indices("Block").nth(nth).map(|(at, _)| at).map(crate::num::count_i64).unwrap();
    let record: semilla_core::namerec::Record = serde_json::from_value(serde_json::json!({
        "f": ["src/lib.rs"],
        "d": [{"p": "demo::width", "n": "width", "k": "function", "s": [0, def_start, crate::num::count_i64(text.len()) - 1], "i": [0, def_start + 7, def_start + 12]},
              {"p": "demo::Block", "n": "Block", "k": "type alias", "s": [0, 0, 23], "i": [0, 9, 14]}],
        "p": [[0, at(2), at(2) + 5, 1], [0, at(3), at(3) + 5, 1]]
    })).unwrap();
    ws.names.set(Some(std::sync::Arc::new(semilla_core::namerec::NameIndex::new([(
        "demo.lib.aaaa",
        &record,
    )]))));
    assert_eq!(crate::records::cfg_use([&ws, &ws], "demo::width", "`Block` (under `cfg`)"), None);
}
