//! The tests of part 9: the wrong answers and the missing forms that the writers of two real
//! changes found.

use crate::tests::Case;

const LITERAL_OLD: &str = "fn f(a: u8, b: u8) -> String {\n    format!(\"{} … {}\", a, b)\n}\n";
const LITERAL_NEW: &str = "fn f(a: u8, b: u8) -> String {\n    format!(\"{} … {}!\", a, b)\n}\n";

/// A `…` is a run only as a token of its own: inside a string literal of a pattern it is
/// text, on the OLD side and on the NEW side.
#[test]
fn a_dots_character_inside_a_string_literal_of_a_pattern_is_text() {
    let case = |intent| Case {
        old: LITERAL_OLD,
        new: LITERAL_NEW,
        intent,
    };
    case("replace { format!(\"{} … {}\", a, b) } => { format!(\"{} … {}!\", a, b) }").equal();
    // Controls: a `…` token outside the literal is a run, on the OLD side and on the NEW side.
    case("replace { format!(\"{} … {}\", … ) } => { format!(\"{} … {}!\", …) }").equal();
    case("replace { format!(\"{} … {}\", a, …) } => { format!(\"{} … {}!\", a, …) }").equal();
    case("replace { format!(\"{} {}\", a, b) } => { format!(\"{} … {}!\", a, b) }").not_equal("fits no site");
}

const RUN_OLD: &str = "pub fn a() {}\n";
const RUN_NEW: &str = "pub fn a() {}\n\n/// The map.\n#[derive(Clone, Copy)]\npub struct M {\n    x: u8,\n}\n\nimpl M {\n    fn g(&self) {}\n}\n\nimpl V<'_> {\n    fn h(&self) {}\n}\n";

/// A run pattern whose first item has docs and attributes starts at that item: a site that
/// begins after the attributes and docs of the first element of a run grows to its start.
#[test]
fn a_run_pattern_whose_first_item_has_a_doc_and_an_attribute_fits_the_run() {
    let case = |intent| Case {
        old: RUN_OLD,
        new: RUN_NEW,
        intent,
    };
    case("add { pub struct M … impl V<'_> }").equal();
    // Controls: the run from the attribute, and a run that leaves out the last item.
    case("add { #[derive(Clone, Copy)] … impl V<'_> }").equal();
    case("add { pub struct M … impl M }").not_equal("is at a wrong place");
}

const TEXT_OLD: &str = "//! One two three\n//! four five.\n\nfn g() {\n    /// Outer a.\n    fn f() {}\n}\n";
const TEXT_NEW: &str = "//! One two six\n//! seven.\n\nfn g() {\n    /// Outer a,\n    /// line b.\n    fn f() {}\n}\n";

/// The text of a `text` statement needs no comment prefix: a line break in the new text
/// starts a new comment line of the same kind, with the indent of the old line, also when
/// the old text is one line.
#[test]
fn a_line_break_of_a_text_starts_a_comment_line_of_the_same_kind() {
    let case = |intent| Case {
        old: TEXT_OLD,
        new: TEXT_NEW,
        intent,
    };
    case("text \"three\\nfour five.\" => \"six\\nseven.\"\ntext \"Outer a.\" => \"Outer a,\\nline b.\"").equal();
    // A marker of the same kind after a line break is the marker of that line: never two.
    case("text \"three\\nfour five.\" => \"six\\n//! seven.\"\ntext \"Outer a.\" => \"Outer a,\\n/// line b.\"").equal();
    // Control: a marker of a different kind is text of the line.
    case("text \"three\\nfour five.\" => \"six\\n/// seven.\"\ntext \"Outer a.\" => \"Outer a,\\nline b.\"").not_equal("`//! /// seven.`");
}

const SLOT_OLD: &str = "struct S;\nstruct A;\n\nimpl S {\n    fn f(&self, a: &A) -> u32 {\n        let title = self.name();\n        let found = a.find(&title);\n        a.put(found)\n    }\n}\n";
const SLOT_NEW: &str = "struct S;\nstruct A;\n\nimpl A {\n    fn put_all(&self, name: String) -> u32 {\n        let title = name;\n        let session = self.load();\n        let found = self.find(&title);\n        self.put(found)\n    }\n}\n\nimpl S {\n    fn f(&self, a: &A) -> u32 {\n        a.put_all(self.name())\n    }\n}\n";

/// A node inside the range that an `add` leaves open for a move (the body that an extract
/// fills) is no node of that `add`: a different `add` there is true.
#[test]
fn an_add_inside_the_body_that_an_extract_fills_is_true() {
    let case = |intent| Case {
        old: SLOT_OLD,
        new: SLOT_NEW,
        intent,
    };
    let extract = "add impl { A }\nmove { let title = … a.put(found) } => { a.put_all(self.name()) } to fn put_all in impl { A } {\n    replace { self.name() } => { name }\n    rewrite { a. } => { self. }\n}\n";
    case(leak(format!(
        "{extract}add {{ let session = self.load(); }} after {{ let title = self.name(); }}"
    )))
    .equal();
    // Controls: with no `add` the file differs; an `add` of the impl head is two adds of one node.
    case(extract).not_equal("DIFFERS");
    case(leak(format!(
        "{extract}add {{ let session = self.load(); }} after {{ let title = self.name(); }}\nadd impl {{ A }}"
    )))
    .not_equal("that statement");
}

fn leak(text: String) -> &'static str {
    Box::leak(text.into_boxed_str())
}
