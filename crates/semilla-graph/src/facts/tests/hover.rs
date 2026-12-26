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

#[test]
fn an_expression_has_a_type_and_can_have_a_coercion_and_an_item() {
    let shown = |text: &str, wanted: Option<Shown<'_>>| assert_eq!(Hover::new(text).expression(), wanted, "{text}");
    let plain = |kind| Shown {
        kind,
        coerced: None,
        item: None,
    };
    shown("```rust\nVec<u8>\n```", Some(plain("Vec<u8>")));
    let coerced = Shown {
        coerced: Some("&str"),
        ..plain("&String")
    };
    shown("```text\nType:       &String\nCoerced to: &str\n```\n", Some(coerced));
    shown("```text\nTry Error Type: Error\nPropagated as:  Failure\n```\n", Some(plain("Error")));
    let iterator = Shown {
        item: Some("(u32, Vec<u8>)"),
        ..plain("Iter<'_>")
    };
    shown(
        "```rust\nIter<'_>\n```\n---\nImplements notable traits: `Iterator<Item = (u32, Vec<u8>)>`",
        Some(iterator),
    );
    shown("no code", None);
}
