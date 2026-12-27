//! A file with `\r\n` at the end of a line has the flow of the file with `\n`.

use super::{Fixture, NONE};
use crate::flow::FileFlow;

const LINES: &str = "/// A note.\nfn a(b: u8) {\n    // Why.\n    names.iter().map(|name| {\n        one(name);\n    });\n    c!(\"{b}\n\", d.clone());\n    if e {\n        return;\n    }\n}\n";
const RETURNS: &str = "/// A note.\r\nfn a(b: u8) {\r\n    // Why.\r\n    names.iter().map(|name| {\r\n        one(name);\r\n    });\r\n    c!(\"{b}\r\n\", d.clone());\r\n    if e {\r\n        return;\r\n    }\r\n}\r\n";

#[test]
fn a_return_before_the_end_of_a_line_changes_nothing() {
    assert_eq!(RETURNS, LINES.replace('\n', "\r\n"));
    let flow = |text| Fixture::new(text).id("map", "core/Iterator#map().").flow();
    assert_eq!(flow(RETURNS), flow(LINES));
    assert_ne!(flow(LINES), FileFlow::default());
}

#[test]
fn the_facts_count_the_bytes_of_the_file_with_its_returns() {
    let quiet = |text| Fixture::new(text).value("e", "Name").value("e.clone()", "Name").signs("u");
    let wanted = ["u .", "u clone", "u (", "u )"];
    assert_eq!(quiet("fn a() {\n    b();\n    c(e.clone());\n}\n"), wanted);
    assert_eq!(quiet("fn a() {\r\n    b();\r\n    c(e.clone());\r\n}\r\n"), wanted);
    assert_eq!(quiet("fn a() {\r\n    b();\n    c(e.clone());\r\n}\r\n"), wanted);
    assert_eq!(quiet("fn a() {\r\n    b();\r\n    e.clone()\r\n}\r\n"), wanted);
}

#[test]
fn a_chain_on_two_lines_has_the_same_length() {
    // The chain has 26 bytes with `\n`, so it is short.
    let boxes = |text| Fixture::new(text).boxes();
    assert_eq!(boxes("fn a() {\n    names\n    .then(|c| c.d_e)\n}\n"), ["Run: names .then(|c| c.d_e)"]);
    assert_eq!(
        boxes("fn a() {\r\n    names\r\n    .then(|c| c.d_e)\r\n}\r\n"),
        ["Run: names .then(|c| c.d_e)"]
    );
}

#[test]
fn a_macro_ends_at_its_brace_also_with_returns() {
    let text = "macro_rules! matches {\r\n    () => {};\r\n}\r\nmacro_rules! other {\r\n    ($e:expr, $p:pat) => {\r\n        match $e {\r\n            $p => true,\r\n            _ => false\r\n        }\r\n    };\r\n}\r\n";
    let fixture = Fixture::new("fn a() {\n    b(matches!(c, D));\n}\n").library_macro("matches", text);
    assert_eq!(fixture.signs("w"), NONE);
}
