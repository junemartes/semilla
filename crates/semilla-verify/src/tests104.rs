//! The unit tests of design 104 (the pair of items, the map of code across functions).

use crate::transforms::{list_text, template};

// rule+ R104.5-1
// rule- R104.5-1
#[test]
fn a_statement_of_a_map_takes_a_list_on_each_side() {
    assert_eq!(list_text("after", "a::b,a::c"), "[after::a::b, after::a::c]");
    assert_eq!(
        template(false, "a::total", "a::one,a::two"),
        "#[extract(before::a::total, into = [after::a::one, after::a::two])] fn total_into_one() {}"
    );
    // One path: no list.
    assert_eq!(list_text("before", "a::b"), "before::a::b");
    assert_eq!(
        template(true, "a::total", "a::one"),
        "#[inlined(after::a::total, from = before::a::one)] fn total_from_one() {}"
    );
}
