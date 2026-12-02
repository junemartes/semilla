//! [R123-12] The doc test record of rustdoc: the doc tests of each library of a tree, as
//! `rustdoc -Zunstable-options --output-format=doctest` lists them in the build check of the
//! tree. Semilla does not read a doc comment to find a doc test: rustdoc gives each doc test
//! with its file, its line, its attributes, its code, and its name.

use serde::{Deserialize, Serialize};

/// [R132-11] The result of a statement whose check needs the doc test record of a tree that the
/// check does not have yet: it is not false, and it does not reject a step.
pub const WAITS: &str = "waits for the doc test record of rustdoc";

/// One doc test of the record.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct DocTest {
    /// The file of the doc test, relative to the root of the tree.
    pub file: String,
    /// The line that rustdoc gives: the line of the code block in the doc text of the file. For
    /// a doc text that a `#[doc = include_str!(…)]` attribute reads, rustdoc adds the line in
    /// the included text to the line of the attribute.
    pub line: usize,
    /// The name of the doc test by rustdoc: `src/lib.rs - Tank::fill (line 8)`.
    pub name: String,
    /// The attributes of the doc test that rustdoc parsed (`no_run`, `should_panic`,
    /// `compile_fail`, `ignore`, `edition2018`, …), in the order of the record.
    pub attributes: Vec<String>,
    /// The code of the doc test as the doc text has it (`original_code`).
    pub code: String,
}

impl DocTest {
    /// The item path of the name of rustdoc (`Tank::fill`; empty for the crate root).
    #[must_use]
    pub fn item_path(&self) -> &str {
        let rest = self.name.split_once(" - ").map_or(self.name.as_str(), |(_, rest)| rest);
        rest.rsplit_once("(line ").map_or(rest, |(path, _)| path).trim()
    }

    /// The last name of the item path of rustdoc, with no generic arguments (`S<T>::new` gives
    /// `new`, `S<u8>` gives `S`). Empty for the crate root.
    #[must_use]
    pub fn last_name(&self) -> &str {
        let path = self.item_path();
        let (_, start) = path.char_indices().fold((0usize, 0usize), |(depth, start), (at, c)| match c {
            '<' => (depth.saturating_add(1), start),
            '>' => (depth.saturating_sub(1), start),
            ':' if depth == 0 && path[at..].starts_with("::") => (depth, at + "::".len()),
            _ => (depth, start),
        });
        let last = &path[start..];
        last.split('<').next().unwrap_or(last)
    }
}

/// The doc test record of one library unit: the doc tests, or the cause when rustdoc gives no
/// list for the library.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Record {
    Tests(Vec<DocTest>),
    Gap(String),
}

/// The attributes of a doc test in the output of rustdoc (`format_version` 2): the fields
/// `doctest_attributes` of a doc test.
#[derive(Deserialize)]
struct Attributes(serde_json::Map<String, serde_json::Value>);

impl Attributes {
    /// The words of the attributes that rustdoc parsed, in the order of the fields of the
    /// output: each flag that is true, `ignore` when its value is not `None`, the edition, and
    /// each error code.
    fn words(&self) -> Vec<String> {
        let fields = &self.0;
        let flag = |name: &str| match name {
            "ignore" => fields.get(name).is_some_and(|value| value != "None"),
            _ => fields.get(name) == Some(&serde_json::Value::Bool(true)),
        };
        ["ignore", "should_panic", "no_run", "compile_fail", "test_harness", "standalone_crate"]
            .into_iter()
            .filter(|name| flag(name))
            .map(str::to_string)
            .chain(
                fields
                    .get("edition")
                    .and_then(serde_json::Value::as_str)
                    .map(|edition| format!("edition{edition}")),
            )
            .chain(
                fields
                    .get("error_codes")
                    .and_then(serde_json::Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(|code| code.as_str().map(str::to_string)),
            )
            .collect()
    }
}

impl Record {
    /// The record of the text of a record file: the output of rustdoc for the library
    /// (`{"format_version":2,"doctests":[…]}`), or a gap (`{"gap":"CAUSE"}`). `None`: the text
    /// is no record.
    #[must_use]
    pub fn parse(text: &str) -> Option<Record> {
        #[derive(Deserialize)]
        struct Test {
            file: String,
            line: usize,
            name: String,
            doctest_attributes: Attributes,
            original_code: String,
        }
        #[derive(Deserialize)]
        struct File {
            format_version: Option<u32>,
            doctests: Option<Vec<Test>>,
            gap: Option<String>,
        }
        let file = serde_json::from_str::<File>(text).ok()?;
        match (file.format_version, file.doctests, file.gap) {
            (_, _, Some(cause)) => Some(Record::Gap(cause)),
            (Some(2), Some(tests), None) => Some(Record::Tests(
                tests
                    .into_iter()
                    .map(|test| DocTest {
                        attributes: test.doctest_attributes.words(),
                        file: test.file,
                        line: test.line,
                        name: test.name,
                        code: test.original_code,
                    })
                    .collect(),
            )),
            (Some(version), Some(_), None) => Some(Record::Gap(format!(
                "the output of rustdoc has the format version {version}, and Semilla reads version 2"
            ))),
            _ => None,
        }
    }
}

/// [R123-12] The doc test record of one tree in a check of a step.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DocTestState {
    /// The doc tests of each library of the tree, in each checked configuration.
    Index(Vec<DocTest>),
    /// The record is not in the store yet (a fast run before the build of the tree): the
    /// doc tests wait for the record.
    Waits,
    /// Rustdoc gives no list for a library of the tree: the cause.
    Gap(String),
    /// [R123-19] The doc tests of the items that one macro call makes, for the compare of its
    /// expanded code: rustdoc gives such a doc test the file of the call, the line of the call
    /// plus the line in the doc text, and the path of the made item.
    Made(Vec<DocTest>),
}

impl DocTestState {
    /// The state of a tree from the records of its library units: the doc tests of each unit,
    /// with no copy of one doc test (two configurations can list it). A unit with no record
    /// gives [`DocTestState::Waits`]; a unit with a gap gives its cause.
    pub fn of_units<'a>(units: impl IntoIterator<Item = Option<&'a Record>>) -> DocTestState {
        units
            .into_iter()
            .try_fold(std::collections::BTreeSet::new(), |mut tests, unit| match unit {
                None => Err(DocTestState::Waits),
                Some(Record::Gap(cause)) => Err(DocTestState::Gap(cause.clone())),
                Some(Record::Tests(list)) => {
                    tests.extend(list.iter().cloned());
                    Ok(tests)
                }
            })
            .map_or_else(|state| state, |tests| DocTestState::Index(tests.into_iter().collect()))
    }

    /// [R123-19] The state of the code of one macro call in a tree: the doc tests of the record
    /// in the file of the call at the line of the call or below it. A call with no place in a
    /// file (a call inside an expanded text) takes each doc test of the tree. A state with no
    /// list keeps its cause.
    #[must_use]
    pub fn of_call(&self, file: &str, line: usize) -> DocTestState {
        match self {
            DocTestState::Index(tests) | DocTestState::Made(tests) => DocTestState::Made(
                tests
                    .iter()
                    .filter(|test| file.is_empty() || (test.file == file && test.line >= line))
                    .cloned()
                    .collect(),
            ),
            other => other.clone(),
        }
    }

    /// The cause of a state with no list, for the words of an entry. `None` for a list.
    #[must_use]
    pub fn cause(&self) -> Option<String> {
        match self {
            DocTestState::Index(_) | DocTestState::Made(_) => None,
            DocTestState::Waits => Some("the doc tests wait for the doc test record of rustdoc (the build check of the tree did not run yet)".into()),
            DocTestState::Gap(cause) => Some(format!("rustdoc has no doc test record for the tree: {cause}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test(name: &str) -> DocTest {
        DocTest {
            file: "src/lib.rs".into(),
            line: 3,
            name: name.into(),
            attributes: Vec::new(),
            code: "f();".into(),
        }
    }

    #[test]
    fn the_name_of_rustdoc_gives_the_item_path_and_its_last_name() {
        assert_eq!(test("src/lib.rs - S<T>::new (line 40)").item_path(), "S<T>::new");
        assert_eq!(test("src/lib.rs - S<T>::new (line 40)").last_name(), "new");
        assert_eq!(test("src/lib.rs - S<a::B> (line 4)").last_name(), "S");
        assert_eq!(test("src/lib.rs - m::h (line 32)").last_name(), "h");
        assert_eq!(test("src/lib.rs - (line 3)").last_name(), "");
    }

    /// The output of rustdoc for one library with one doc test (`format_version` 2).
    const OUTPUT: &str = r#"{"format_version":2,"doctests":[{"file":"src/lib.rs","line":3,"doctest_attributes":{"original":"no_run,edition2018","should_panic":false,"no_run":true,"ignore":"None","rust":true,"test_harness":false,"compile_fail":false,"standalone_crate":false,"error_codes":[],"edition":"2018","added_css_classes":[],"unknown":[]},"original_code":"f();","doctest_code":{"crate_level":"","code":"f();","wrapper":null},"name":"src/lib.rs - f (line 3)"}]}"#;

    #[test]
    fn a_unit_with_no_record_makes_the_tree_wait_and_a_gap_gives_its_cause() {
        let tests = Record::parse(OUTPUT).unwrap();
        let mut one = test("src/lib.rs - f (line 3)");
        one.attributes = vec!["no_run".into(), "edition2018".into()];
        assert_eq!(tests, Record::Tests(vec![one.clone()]));
        assert_eq!(DocTestState::of_units([Some(&tests), Some(&tests)]), DocTestState::Index(vec![one]));
        assert_eq!(DocTestState::of_units([Some(&tests), None]), DocTestState::Waits);
        let gap = Record::parse(r#"{"gap":"rustdoc failed"}"#).unwrap();
        assert_eq!(
            DocTestState::of_units([Some(&tests), Some(&gap)]),
            DocTestState::Gap("rustdoc failed".into())
        );
        // Negative: a text of another record is no doc test record, and another format version
        // gives a gap.
        assert_eq!(Record::parse("{\"front\":{}}"), None);
        assert!(matches!(
            Record::parse(&OUTPUT.replace("\"format_version\":2", "\"format_version\":3")),
            Some(Record::Gap(_))
        ));
    }
}
