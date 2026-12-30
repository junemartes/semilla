//! [R112.1-1] The front end record of the driver (design 112): the items, the names that each
//! module exports, the items that a false `cfg` removes, and the macro calls of a crate, written
//! after the expansion. A build whose type check fails has the record too.

use std::path::{Path, PathBuf};
use std::process::Command;

use semilla_normal::run_cargo_check;

/// The source of the crate: a `macro_rules!` call that makes a function, a glob import and a
/// re-export, an inherent impl and a trait with their associated items, a function under a
/// feature that is off, and a test module.
const SOURCE: &str = r#"macro_rules! make {
    ($name:ident) => {
        pub fn $name() -> u32 { 1 }
    };
}

make!(made_fn);

pub mod inner {
    pub struct Block;

    impl Block {
        pub const SIDE: u32 = 2;
        pub fn size(&self) -> u32 { Self::SIDE }
    }

    pub trait Shape {
        type Unit;
        fn area(&self) -> u32;
    }

    impl Shape for Block {
        type Unit = u32;
        fn area(&self) -> u32 { 4 }
    }
}

pub use inner::*;

pub mod outer {
    pub use crate::inner::Block as Brick;
    pub(crate) use crate::inner::Shape as Form;
}

#[cfg(feature = "nope")]
pub fn gone() {}

#[cfg(test)]
mod tests {
    #[test]
    fn checks_the_size() {
        assert_eq!(super::inner::Block.size(), 2);
    }
}
"#;

/// The package manifest: the feature `nope` exists and is off.
const MANIFEST: &str = "[package]\nname = \"probe\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[features]\nnope = []\n\n[workspace]\n";

/// A function whose type check fails: the expansion and the name resolution end before it.
const TYPE_ERROR: &str = "\npub fn broken() -> u32 { \"text\" }\n";

/// A run of the driver on one tree, with its scratch folder.
struct Probe {
    scratch: PathBuf,
}

impl Probe {
    fn write(path: &Path, text: &str) {
        std::fs::create_dir_all(path.parent().expect("a file has a folder")).expect("the folder is made");
        std::fs::write(path, text).expect("the file is written");
    }

    /// Makes sure that the build of the workspace has a driver: `find_driver` finds a driver in
    /// `target/debug` of the workspace.
    fn ensure_driver() {
        if semilla_normal::cargo::find_driver().is_ok() {
            return;
        }
        let status = Command::new("cargo")
            .args(["build", "-p", "semilla-mir"])
            .current_dir(semilla_host::toolchain::semilla_workspace())
            .status()
            .expect("cargo runs");
        assert!(status.success(), "cannot build the driver");
    }

    /// The front end records of the units of `probe` after a check of the tree with `source`,
    /// by the name of the file. The check of a tree with a type error fails, and its records
    /// stay.
    fn records(&self, name: &str, source: &str) -> Vec<(String, serde_json::Value)> {
        let root = self.scratch.join(name);
        let _ = std::fs::remove_dir_all(&root);
        Self::write(&root.join("ws/Cargo.toml"), MANIFEST);
        Self::write(&root.join("ws/src/lib.rs"), source);
        let out = root.join("records");
        let checked = run_cargo_check(&root.join("ws"), "n0", &out, &root.join("target"));
        assert_eq!(checked.is_ok(), !source.contains(TYPE_ERROR), "{checked:?}");
        let mut found: Vec<(String, serde_json::Value)> = std::fs::read_dir(&out)
            .expect("the records folder exists")
            .filter_map(Result::ok)
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|file| file.starts_with("probe.") && file.ends_with(".front.json"))
            .map(|file| {
                let text = std::fs::read_to_string(out.join(&file)).expect("the record is a text");
                let value: serde_json::Value = serde_json::from_str(&text).expect("the record is JSON");
                (file, value["front"].clone())
            })
            .collect();
        found.sort_by(|a, b| a.0.cmp(&b.0));
        found
    }
}

/// The items of a record as `PATH KIND FILE:LINE MACRO`.
fn items(record: &serde_json::Value) -> Vec<String> {
    record["items"]
        .as_array()
        .expect("a list of items")
        .iter()
        .map(|item| {
            let macro_part = item["m"]
                .as_array()
                .map_or_else(String::new, |m| format!(" from {} ({}, local {})", m[0], m[1], m[2]));
            format!(
                "{} {} {}:{}{}{}",
                item["p"].as_str().unwrap_or_default(),
                item["k"].as_str().unwrap_or_default(),
                item["s"][0].as_str().unwrap_or_default(),
                item["s"][1],
                if item["t"].as_bool() == Some(true) { " test" } else { "" },
                macro_part
            )
        })
        .collect()
}

/// The names of a record as `MODULE NAME NAMESPACE ITEM HOW VISIBILITY LINE`; the line of the
/// import is `-` for a name with no import.
fn names(record: &serde_json::Value) -> Vec<String> {
    record["names"]
        .as_array()
        .expect("a list of names")
        .iter()
        .map(|name| {
            let line = name["u"][1].as_u64().map_or("-".to_string(), |line| line.to_string());
            let mut parts = ["m", "n", "s", "p", "w", "v"]
                .map(|key| name[key].as_str().unwrap_or_default().to_string())
                .to_vec();
            parts.push(line);
            parts.join(" ")
        })
        .collect()
}

/// The items that a false `cfg` removes, as `MODULE NAME CONDITION`.
fn off(record: &serde_json::Value) -> Vec<String> {
    record["off"]
        .as_array()
        .expect("a list of removed items")
        .iter()
        .map(|off| {
            format!(
                "{} {} {}",
                off["m"].as_str().unwrap_or_default(),
                off["n"].as_str().unwrap_or_default(),
                off["c"].as_str().unwrap_or_default()
            )
        })
        .collect()
}

#[test]
fn the_front_end_record_has_the_items_the_names_the_removed_items_and_the_calls_also_after_a_type_error() {
    Probe::ensure_driver();
    let probe = Probe {
        scratch: PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("semilla-normal-front"),
    };
    let records = probe.records("good", SOURCE);
    let has = |list: &[String], part: &str| list.iter().any(|line| line.contains(part));
    let unit = |kind: &str| -> &serde_json::Value {
        &records
            .iter()
            .find(|(file, _)| file.contains(kind))
            .unwrap_or_else(|| panic!("no record of the unit `{kind}`: {records:#?}"))
            .1
    };
    let library = unit(".lib.");
    let (lib_items, lib_names, lib_off) = (items(library), names(library), off(library));
    let all = format!("{lib_items:#?}\n{lib_names:#?}\n{lib_off:#?}");
    // The item that a `macro_rules!` call makes: its macro of this crate, at the place of the call.
    assert!(
        has(
            &lib_items,
            "probe::made_fn function src/lib.rs:7 from \"make\" (\"probe::make\", local true)"
        ),
        "{all}"
    );
    // The associated items of an inherent impl, a trait, and a trait impl.
    for item in [
        "probe::inner::{impl#0} implementation src/lib.rs:12",
        "probe::inner::{impl#0}::SIDE associated constant src/lib.rs:13",
        "probe::inner::{impl#0}::size associated function src/lib.rs:14",
        "probe::inner::Shape::Unit associated type src/lib.rs:18",
        "probe::inner::Shape::area associated function src/lib.rs:19",
        "probe::inner::{impl#1}::Unit associated type src/lib.rs:23",
        "probe::inner::{impl#1}::area associated function src/lib.rs:24",
    ] {
        assert!(has(&lib_items, item), "{item}\n{all}");
    }
    // The self type and the trait of each impl, as the resolver gives them.
    let heads: Vec<String> = library["items"]
        .as_array()
        .expect("a list of items")
        .iter()
        .filter_map(|item| {
            Some(format!(
                "{} {}",
                item["p"].as_str()?,
                item["i"]
                    .as_array()?
                    .iter()
                    .filter_map(|part| part.as_str())
                    .collect::<Vec<_>>()
                    .join(" ")
            ))
        })
        .collect();
    assert!(has(&heads, "probe::inner::{impl#0} probe::inner::Block  "), "{heads:#?}");
    assert!(
        has(&heads, "probe::inner::{impl#1} probe::inner::Block probe::inner::Shape Shape"),
        "{heads:#?}"
    );
    // A name through a glob import, and a name through a re-export with a new name.
    // [R114-6] Each name has its visibility, and a name of an import has the line of the import.
    assert!(has(&lib_names, "probe Block t probe::inner::Block g pub 28"), "{all}");
    assert!(has(&lib_names, "probe::outer Brick t probe::inner::Block u pub 31"), "{all}");
    assert!(has(&lib_names, "probe::outer Form t probe::inner::Shape u probe 32"), "{all}");
    assert!(has(&lib_names, "probe::inner Block t probe::inner::Block d pub -"), "{all}");
    // The items that a false `cfg` removes, with the text of the condition.
    assert!(has(&lib_off, "probe gone feature = \"nope\""), "{all}");
    // The calls: the expansion record of the call of `make`.
    let calls = library["calls"].as_array().expect("a list of calls");
    assert!(calls.iter().any(|call| call["name"] == "make" && call["line"] == 7), "{calls:#?}");
    // The record of the test unit has the item of the test module, with the mark of a test.
    // The library has none: its `off` part has the module.
    let test_items = items(unit(".test."));
    assert!(
        has(&test_items, "probe::tests::checks_the_size#1 function src/lib.rs:41 test"),
        "{test_items:#?}"
    );
    assert!(!has(&lib_items, "probe::tests"), "{all}");
    assert!(has(&lib_off, "probe tests test"), "{all}");
    // A tree whose type check fails: the expansion and the names are complete, so the record
    // is there with its items.
    let failed = probe.records("type-error", &format!("{SOURCE}{TYPE_ERROR}"));
    let failed_items: Vec<String> = failed.iter().flat_map(|(_, value)| items(value)).collect();
    assert!(has(&failed_items, "probe::broken function src/lib.rs:46"), "{failed_items:#?}");
    assert!(has(&failed_items, "probe::made_fn function src/lib.rs:7"), "{failed_items:#?}");
}

/// A function whose names have each kind of meaning at the end of the expansion: a local, a
/// function, a constructor, a module, a method, and an associated constant of a type.
const NAMES: &str =
    "\npub fn total(count: u32) -> u32 {\n    let step = made_fn();\n    count + step + inner::Block.size() + inner::Block::SIDE\n}\n";

/// The names of the part `paths` of a record in the file `src/lib.rs` with the text `source`,
/// as `NAME MEANING`: `local`, `type check`, or the def path of the definition.
fn meanings(record: &serde_json::Value, source: &str) -> Vec<String> {
    let paths = &record["paths"];
    let defs = paths["d"].as_array().expect("a list of definitions");
    let lib = paths["f"]
        .as_array()
        .expect("a list of files")
        .iter()
        .position(|file| file == "src/lib.rs")
        .expect("the file of the crate");
    paths["p"]
        .as_array()
        .expect("a list of names")
        .iter()
        .filter_map(|name| {
            let [file, start, end, target] = [0, 1, 2, 3].map(|at| name[at].as_i64().unwrap_or(-9));
            let text = source.get(usize::try_from(start).ok()?..usize::try_from(end).ok()?)?;
            let meaning = match target {
                -1 => "local".to_string(),
                -2 => "type check".to_string(),
                at => defs.get(usize::try_from(at).ok()?)?["p"].as_str()?.to_string(),
            };
            (usize::try_from(file).ok()? == lib).then(|| format!("{text} {meaning}"))
        })
        .collect()
}

#[test]
fn the_front_end_record_has_the_meaning_of_each_name_of_the_source_that_the_resolver_gives() {
    Probe::ensure_driver();
    let probe = Probe {
        scratch: PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("semilla-normal-front-names"),
    };
    let source = format!("{SOURCE}{NAMES}");
    let records = probe.records("names", &source);
    let library = &records
        .iter()
        .find(|(file, _)| file.contains(".lib."))
        .unwrap_or_else(|| panic!("no record of the library: {records:#?}"))
        .1;
    let found = meanings(library, &source);
    for wanted in [
        "count local",
        "step local",
        "made_fn probe::made_fn",
        "inner probe::inner",
        "Block probe::inner::Block",
        "size type check",
        "SIDE type check",
    ] {
        assert!(found.iter().any(|line| line == wanted), "{wanted}\n{found:#?}");
    }
    // A method name and an associated item of a type never get a definition before the type
    // check.
    assert!(
        !found.iter().any(|line| line.starts_with("size probe") || line.starts_with("SIDE probe")),
        "{found:#?}"
    );
}
