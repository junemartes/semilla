//! The lines and the columns of a text, and the addresses of files.

use std::path::Path;

use crate::facts::sources::Uri;
use crate::facts::text::{Point, Text, on_all_cores};

/// A column counts bytes.
#[test]
fn a_point_and_an_offset_name_the_same_byte() {
    let text = Text::new("a\nbé c\n".to_string()).unwrap();
    let point = |line, column| Point { line, column };
    assert_eq!(text.point(0), point(0, 0));
    assert_eq!(text.point(6), point(1, 4));
    assert_eq!(text.offset(point(1, 4)), Some(6));
    assert_eq!(text.after(point(1, 4)), Some("c\n"));
    assert_eq!(text.part(point(1, 0), 3), Some("bé"));
    assert_eq!(text.offset(point(3, 0)), None);
}

#[test]
fn the_results_of_all_cores_have_the_order_of_the_items() {
    let items: Vec<u32> = (0..100).collect();
    assert_eq!(on_all_cores(&items, |item| item + 1), (1..=100).collect::<Vec<u32>>());
}

#[test]
fn an_address_gives_its_path_back() {
    let address = Uri::of(Path::new("/a b/é%.rs"));
    assert_eq!(serde_json::to_string(&address).unwrap(), "\"file:///a%20b/%C3%A9%25.rs\"");
    assert_eq!(address.path().unwrap(), "/a b/é%.rs");
    let other: Uri = serde_json::from_str("\"untitled:a\"").unwrap();
    assert_eq!(other.path(), None);
}
