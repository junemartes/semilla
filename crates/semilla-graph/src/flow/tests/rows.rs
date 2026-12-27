//! The parts that stay in one row.

use super::Fixture;

#[test]
fn short_code_stays_in_one_row() {
    let fixture = Fixture::new("fn a() {\n    one(\n        two,\n    );\n}\n");
    assert_eq!(fixture.rows(), ["()", "one( two, );"]);
}

#[test]
fn a_row_has_42_characters_at_most() {
    // The call has 42 characters, and the statement has 43.
    let fixture = Fixture::new("fn a() {\n    lookup_the_names(first_name_a, second_nam);\n}\n");
    assert_eq!(fixture.rows(), ["()", "lookup_the_names(first_name_a, second_nam)"]);
}

#[test]
fn hidden_code_has_no_width() {
    let long = "fn a() {\n    module_with_a_name::lookup(&first, &second);\n}\n";
    assert_eq!(Fixture::new(long).rows(), ["()", "module_with_a_name::lookup(&first, &second);"]);
}

#[test]
fn code_with_a_block_is_not_one_row() {
    let fixture = Fixture::new("fn a() {\n    one({ 2 });\n}\n");
    assert_eq!(fixture.rows(), ["()", "one"]);
}

#[test]
fn each_part_of_a_long_condition_stays_in_one_row() {
    let fixture = Fixture::new("fn a() -> bool {\n    first_name_of_the_list(one) && second_name_of_the_list(two)\n}\n");
    assert_eq!(
        fixture.rows(),
        [
            "() -> bool",
            "bool",
            "first_name_of_the_list(one)",
            "&& second_name_of_the_list(two)",
            "first_name_of_the_list(one)",
            "second_name_of_the_list(two)"
        ]
    );
}

#[test]
fn a_pattern_stays_in_one_row() {
    let fixture = Fixture::new("fn a() {\n    match b {\n        C {\n            d,\n            e: (f, g),\n        } => {}\n    }\n}\n");
    assert_eq!(fixture.rows(), ["()", "b", "C { d, e: (f, g), }"]);
}

#[test]
fn short_fields_that_follow_each_other_stay_in_one_row() {
    let fixture = Fixture::new("fn a() {\n    A {\n        b,\n        c,\n        d: 1,\n    };\n}\n");
    assert_eq!(fixture.rows(), ["()", "b, c", "b", "c"]);
}

#[test]
fn a_row_has_an_entry_for_each_of_its_lines() {
    let patterns = Fixture::new("fn a(\n    b: u8,\n) {}\n").flow().patterns;
    let lines: Vec<(u32, usize)> = patterns.iter().map(|(line, spans)| (*line, spans.len())).collect();
    assert_eq!(lines[0], (1, 1));
    assert_eq!(lines[2], (3, 1));
}

#[test]
fn the_head_of_a_named_closure_stays_in_one_row() {
    let fixture = Fixture::new("fn a() {\n    let b = |c| {\n        1\n    };\n}\n");
    assert!(fixture.rows().contains(&"let b = |c|".to_string()));
}

#[test]
fn a_field_with_no_fields_in_it_and_no_comment_stays_in_one_row() {
    let fixture = Fixture::new("enum A {\n    B(C),\n    D {\n        e: F,\n    },\n    // Why.\n    G,\n}\n");
    assert_eq!(fixture.rows(), ["B(C)", "C", "e: F", "F"]);
}

#[test]
fn the_parts_of_a_long_sum_have_no_row_with_their_operator() {
    let fixture = Fixture::new("fn a() {\n    first_name_of_the_list(one) + second_name_of_the_list(two)\n}\n");
    assert_eq!(fixture.rows(), ["()", "first_name_of_the_list(one)", "second_name_of_the_list(two)"]);
}

#[test]
fn a_part_of_a_condition_with_a_block_or_with_much_text_has_no_row_of_its_own() {
    let with_block = Fixture::new("fn a() {\n    first_name_of_the_list && second({ 2 })\n}\n");
    assert_eq!(with_block.rows(), ["()", "first_name_of_the_list", "first_name_of_the_list", "second"]);
    let wide = Fixture::new("fn a() {\n    one && second_name_of_the_list(third_name_of_the_list, fourth_name_of_the_list)\n}\n");
    assert!(!wide.rows().iter().any(|row| row.starts_with("&&")));
}
