//! The unit tests of design 104 (the pair of items, the map of code across functions).

use crate::diffmap::call_texts_do_more;
use crate::transforms::{list_text, template};

// rule+ R104.8-1
// rule- R104.8-1
#[test]
fn a_call_that_only_passes_the_new_argument_follows_and_a_call_that_does_more_does_not() {
    assert_eq!(call_texts_do_more("scale(x)", "scale(x, 2)", [0, 0]), None);
    assert_eq!(call_texts_do_more("scale(x, 2)", "scale(x)", [0, 0]), None);
    assert_eq!(call_texts_do_more("self.put(a, b)", "self.put(b, a)", [0, 0]), None);
    // A call that does one more thing.
    assert!(call_texts_do_more("scale(x)", "scale(x ^ 1, 2)", [0, 0]).is_some_and(|cause| cause.contains("an argument changes")));
    assert!(call_texts_do_more("scale(x)", "scale(x, 2)", [1, 0]).is_some_and(|cause| cause.contains("old compiled code")));
    assert!(call_texts_do_more("scale(x, 2)", "scale(x)", [0, 2]).is_some_and(|cause| cause.contains("new element")));
    // No call: no rule.
    assert_eq!(call_texts_do_more("a.b", "a.c", [0, 0]), None);
}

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
