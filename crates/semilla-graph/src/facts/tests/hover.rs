//! The texts of rust-analyzer about names and expressions.

use crate::facts::hover::{Hover, Shown};

/// The first block has the path of the item, and the second one has the signature.
#[test]
fn the_signature_is_in_the_second_block_of_code() {
    let hover = Hover::new("\n```rust\nkit::shape\n```\n\n```rust\npub fn area(&self) -> f64\n```\n\n---\n\nThe area.\n\nIn meters.\n");
    assert_eq!(hover.signature(), "pub fn area(&self) -> f64");
    assert_eq!(hover.documentation(), Some("The area.\n\nIn meters."));
    assert_eq!(Hover::new("```rust\nlet x: u8\n```").signature(), "let x: u8");
    assert_eq!(Hover::new("no code").signature(), "");
}

#[test]
fn a_signature_has_no_comment() {
    let hover = Hover::new("```rust\npub struct A {\n    a: u8, // size = 1\n    // the rest\n    b: u8,\n}\n```");
    assert_eq!(hover.signature(), "pub struct A {\n    a: u8,\n    b: u8,\n}");
}

/// The text of a member starts with the line of its `impl` or trait.
#[test]
fn the_signature_of_a_member_has_no_line_of_its_owner() {
    let signature = |code: &str| Hover::new(&format!("```rust\n{code}\n```")).signature();
    assert_eq!(signature("impl<T> Vec<T>\npub fn len(&self) -> usize"), "pub fn len(&self) -> usize");
    assert_eq!(signature("pub trait Iterator\nfn next(&mut self)"), "fn next(&mut self)");
    assert_eq!(signature("unsafe impl Send for A\nconst B: u8"), "const B: u8");
    assert_eq!(signature("pub(crate) trait A\nasync fn b()"), "async fn b()");
    assert_eq!(signature("implicit\nfn a()"), "implicit\nfn a()");
    assert_eq!(signature("pub trait A\nwhere\n    Self: Sized"), "pub trait A\nwhere\n    Self: Sized");
}

/// The values of a type parameter and the sizes are not documentation.
#[test]
fn the_documentation_is_the_first_part_that_is_no_value() {
    let documentation = |parts: &str| Hover::new(&format!("```rust\nfn a()\n```{parts}")).documentation().map(str::to_string);
    assert_eq!(
        documentation("\n\n---\n\n`T` = `u8`\n\n---\n\nsize = 8, align = 8\n\n---\n\nThe text."),
        Some("The text.".into())
    );
    assert_eq!(documentation("\n\n---\n\n`T` = `u8`"), None);
    assert_eq!(documentation("\n\n---\n\n`T` is a type."), Some("`T` is a type.".into()));
    assert_eq!(documentation(""), None);
}

#[track_caller]
fn shows(text: &str, kind: &str, coerced: Option<&str>, item: Option<&str>) {
    assert_eq!(Hover::new(text).expression(), Some(Shown { kind, coerced, item }));
}

#[test]
fn an_expression_has_its_type_and_its_type_after_a_coercion() {
    shows("```rust\nVec<u8>\n```", "Vec<u8>", None, None);
    shows("```text\nType:       String\nCoerced to:   &str\n```\n", "String", Some("&str"), None);
    shows("```text\nTry Error Type: Error\nPropagated as:  Failure\n```\n", "Error", None, None);
    shows("```text\nTry Target Type:   u8\nPropagated as: Option<u8>\n```\n", "u8", None, None);
    assert_eq!(Hover::new("no code").expression(), None);
}

/// The line of the traits is after the block of code, and in the block of text.
#[test]
fn an_iterator_has_the_type_of_its_items_with_a_coercion_and_without() {
    let traits = "Implements notable traits: `Iterator<Item = (u32, Vec<u8>)>`";
    let code = format!("```rust\nIter<'_>\n```\n---\n{traits}");
    shows(&code, "Iter<'_>", None, Some("(u32, Vec<u8>)"));
    let text = format!("```text\nType:            Iter<'_>\nCoerced to: &mut Iter<'_>\n{traits}\n```\n");
    shows(&text, "Iter<'_>", Some("&mut Iter<'_>"), Some("(u32, Vec<u8>)"));
}

/// The iterator can be one of more traits. A type can have the text of a trait in it.
#[test]
fn the_item_comes_only_from_the_name_of_the_trait() {
    let traits = "Implements notable traits: `Future<Output = u8>`, `Iterator<Item = u16>`, `Read`";
    let kind = "impl Iterator<Item = u32>";
    shows(&format!("```rust\n{kind}\n```\n---\n{traits}"), kind, None, Some("u16"));
    let text = format!("```text\nType:       {kind}\nCoerced to: &{kind}\n{traits}\n```\n");
    shows(&text, kind, Some("&impl Iterator<Item = u32>"), Some("u16"));
    shows("```rust\nFile\n```\n---\nImplements notable traits: `Read`, `Write`", "File", None, None);
    shows(&format!("```rust\n{kind}\n```"), kind, None, None);
}
