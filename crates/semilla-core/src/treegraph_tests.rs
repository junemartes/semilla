use super::*;

/// A pair of code of the statements at a byte range of one side of a file.
fn pair_in(statements: &[usize], old: bool, file: &str, bytes: (usize, usize)) -> PairPlaces {
    PairPlaces {
        statements: statements.to_vec(),
        places: vec![Lines {
            old,
            file: file.into(),
            first: 1,
            last: 1,
        }],
        bytes: vec![bytes],
        code: true,
        ..PairPlaces::default()
    }
}

/// A pair of code of one statement at a byte range of the new tree.
fn pair(statement: usize, bytes: (usize, usize)) -> PairPlaces {
    pair_in(&[statement], false, "src/lib.rs", bytes)
}

/// A place of a graph change.
fn place(old: bool, file: &str, bytes: (usize, usize)) -> ChangePlace {
    ChangePlace {
        old,
        file: file.into(),
        bytes,
    }
}

fn at(start: usize, end: usize) -> Vec<ChangePlace> {
    vec![place(false, "src/lib.rs", (start, end))]
}

fn texts(lines: &[&str]) -> Vec<String> {
    lines.iter().map(|line| (*line).to_string()).collect()
}

/// The lines of the body for each of its statements, with the left lines last (key 0).
struct Body<'a> {
    pairs: &'a [PairPlaces],
    statements: &'a [usize],
    shown: &'a [usize],
    details: &'a [&'a str],
    at: &'a [Vec<ChangePlace>],
}

impl Body<'_> {
    fn lines(&self) -> BTreeMap<usize, Vec<String>> {
        let places = [true, false].map(|old| Lines {
            old,
            file: "src/lib.rs".into(),
            first: 1,
            last: 100,
        });
        let shown: BTreeSet<usize> = self.shown.iter().copied().collect();
        let details = texts(self.details);
        let mut shares = BodyLines {
            pairs: self.pairs,
            statements: self.statements,
            places: &places,
            shown: &shown,
            details: &details,
            at: self.at,
        }
        .shares();
        let taken: Vec<(usize, Vec<String>)> = self.statements.iter().map(|number| (*number, shares.take(*number))).collect();
        taken.into_iter().chain([(0, shares.left())]).collect()
    }
}

#[test]
fn each_graph_change_shows_under_the_statement_of_its_place() {
    let pairs = [pair(1, (10, 20)), pair(2, (30, 40)), pair(3, (0, 100))];
    let details = [
        "graph changes: +3 calls",
        "  + call `a`",
        "  + call `b`",
        "  + arrow call `a` → call `c`",
        "  + call `d`",
    ];
    let places = vec![Vec::new(), at(12, 14), at(35, 36), at(50, 51), Vec::new()];
    let body = Body {
        pairs: &pairs[..2],
        statements: &[1, 2],
        shown: &[1, 2],
        details: &details,
        at: &places,
    };
    let lines = body.lines();
    assert_eq!(
        lines[&1],
        texts(&[
            "graph changes: +3 calls",
            "  + call `a`",
            "2 outside the changed lines:",
            "  + arrow call `a` → call `c`",
            "  + call `d`",
            "1 more under [2]"
        ])
    );
    assert_eq!(lines[&2], texts(&["  + call `b`", "3 more under [1]"]));
    assert_eq!(lines[&0], Vec::<String>::new());
    // The smallest pair that holds the place wins over a pair that holds it too.
    let nested = Body {
        pairs: &pairs,
        statements: &[1, 2, 3],
        shown: &[1, 2, 3],
        ..body
    };
    assert_eq!(nested.lines()[&3], texts(&["  + arrow call `a` → call `c`", "3 more under [1], [2]"]));
    // Negative: a pair of a statement that is not a statement of the body owns no change.
    let other = Body {
        statements: &[1],
        shown: &[1],
        ..body
    };
    assert_eq!(other.lines()[&1].last().map(String::as_str), Some("  + call `d`"));
}

#[test]
fn a_place_that_holds_pairs_of_two_statements_has_the_two_as_owners() {
    // `f(g(x))`: [1] changes `x` (12..13), [2] changes `f` (8..9); the outer call is 8..15.
    let pairs = [pair(1, (12, 13)), pair(2, (8, 9))];
    let details = ["graph changes", "  ~ call `f` → `h`", "  ~ call `g`"];
    let places = vec![Vec::new(), at(8, 15), at(10, 14)];
    let lines = Body {
        pairs: &pairs,
        statements: &[1, 2],
        shown: &[1, 2],
        details: &details,
        at: &places,
    }
    .lines();
    assert_eq!(lines[&1], texts(&["graph changes", "  ~ call `f` → `h` (with [2])", "  ~ call `g`"]));
    assert_eq!(lines[&2], texts(&["2 more under [1]"]));
}

#[test]
fn the_owners_of_a_changed_point_come_from_its_old_place_and_its_new_place() {
    // [1] holds the old place on the old side, [2] holds the new place on the new side.
    let pairs = [pair_in(&[1], true, "src/lib.rs", (10, 12)), pair(2, (10, 40))];
    let details = ["graph changes", "  ~ call `a` → `b`"];
    let places = vec![
        Vec::new(),
        vec![place(true, "src/lib.rs", (10, 12)), place(false, "src/lib.rs", (10, 30))],
    ];
    let lines = Body {
        pairs: &pairs,
        statements: &[1, 2],
        shown: &[1, 2],
        details: &details,
        at: &places,
    }
    .lines();
    assert_eq!(lines[&1], texts(&["graph changes", "  ~ call `a` → `b` (with [2])"]));
    assert_eq!(lines[&2], texts(&["1 more under [1]"]));
    // An old place takes only the old ranges: the new range of [2] at the same bytes does not hold it.
    let old_only = vec![Vec::new(), vec![place(true, "src/lib.rs", (10, 12))]];
    let pairs = [pair_in(&[1], true, "src/lib.rs", (0, 50)), pair(2, (10, 12))];
    let lines = Body {
        pairs: &pairs,
        statements: &[1, 2],
        shown: &[1, 2],
        details: &details,
        at: &old_only,
    }
    .lines();
    assert_eq!(lines[&1], texts(&["graph changes", "  ~ call `a` → `b`"]));
}

#[test]
fn equal_smallest_pairs_and_a_pair_of_two_statements_give_each_statement() {
    // A tie: two pairs of one size hold the place.
    let pairs = [pair(1, (10, 20)), pair(2, (10, 20)), pair(3, (0, 50))];
    let details = ["graph changes", "  + call `a`"];
    let places = vec![Vec::new(), at(12, 14)];
    let body = Body {
        pairs: &pairs,
        statements: &[1, 2, 3],
        shown: &[1, 2, 3],
        details: &details,
        at: &places,
    };
    let lines = body.lines();
    assert_eq!(lines[&1], texts(&["graph changes", "  + call `a` (with [2])"]));
    assert_eq!(lines[&3], texts(&["1 more under [1]"]));
    // One pair with two statements.
    let pairs = [pair_in(&[2, 3], false, "src/lib.rs", (10, 20)), pair(1, (0, 50))];
    let lines = Body { pairs: &pairs, ..body }.lines();
    assert_eq!(lines[&2], texts(&["  + call `a` (with [3])"]));
    assert_eq!(lines[&1], texts(&["graph changes", "1 more under [2]"]));
}

#[test]
fn an_empty_place_is_the_byte_at_its_start_and_a_file_compares_as_a_path() {
    let pairs = [pair(1, (10, 20)), pair_in(&[2], false, "src/other.rs", (0, 100))];
    let details = ["graph changes", "  + drop", "  + return", "  + call `b`"];
    // 10..10 is the byte 10 (in the pair); 20..20 is the byte 20 (after the pair); the
    // path `src/./lib.rs` is the path `src/lib.rs`.
    let places = vec![Vec::new(), at(10, 10), at(20, 20), vec![place(false, "src/./lib.rs", (12, 13))]];
    let lines = Body {
        pairs: &pairs,
        statements: &[1, 2],
        shown: &[1, 2],
        details: &details,
        at: &places,
    }
    .lines();
    assert_eq!(
        lines[&1],
        texts(&["graph changes", "  + drop", "  + call `b`", "1 outside the changed lines:", "  + return"])
    );
    // Negative: the pair of [2] in a second file owns no change at the same bytes of `src/lib.rs`.
    assert_eq!(lines[&2], texts(&["3 more under [1]"]));
}

#[test]
fn the_first_statement_of_a_body_has_a_pair_of_code_in_the_body() {
    // [1] has only a pair that is not code: the result line and the change outside go to [2].
    let mut text = pair(1, (0, 5));
    text.code = false;
    let pairs = [text.clone(), pair(2, (10, 20))];
    let details = ["graph changes", "  + call `a`", "  + call `z`"];
    let places = vec![Vec::new(), at(12, 13), at(50, 51)];
    let body = Body {
        pairs: &pairs,
        statements: &[1, 2],
        shown: &[1, 2],
        details: &details,
        at: &places,
    };
    let lines = body.lines();
    assert_eq!(lines[&1], texts(&["2 more under [2]"]));
    assert_eq!(
        lines[&2],
        texts(&["graph changes", "  + call `a`", "1 outside the changed lines:", "  + call `z`"])
    );
    // A body with no statement with a pair of code: the first printed statement shows each line,
    // each change outside the changed lines.
    let only = [text];
    let lines = Body {
        pairs: &only,
        statements: &[1],
        shown: &[1],
        ..body
    }
    .lines();
    assert_eq!(
        lines[&1],
        texts(&["graph changes", "2 outside the changed lines:", "  + call `a`", "  + call `z`"])
    );
}

#[test]
fn a_line_that_no_printed_statement_shows_is_left_over() {
    let pairs = [pair(1, (10, 20)), pair(2, (30, 40))];
    let details = ["graph changes", "  + call `a`", "  + call `b`", "  + call `z`"];
    let places = vec![Vec::new(), at(12, 13), at(31, 32), at(60, 61)];
    let body = Body {
        pairs: &pairs,
        statements: &[1, 2],
        shown: &[2],
        details: &details,
        at: &places,
    };
    let lines = body.lines();
    assert_eq!(lines[&1], Vec::<String>::new());
    assert_eq!(
        lines[&2],
        texts(&["graph changes", "  + call `b`", "1 outside the changed lines:", "  + call `z`"])
    );
    assert_eq!(lines[&0], texts(&["  + call `a`"]));
    // With no printed statement, each line is left over.
    let lines = Body { shown: &[], ..body }.lines();
    assert_eq!(lines[&0], texts(&details));
}

#[test]
fn each_configuration_group_keeps_its_head_and_its_count() {
    let pairs = [pair(1, (10, 20)), pair(2, (30, 40))];
    let details = [
        "same structure (in a)",
        "  ~ call `x`",
        "graph changes (in b)",
        "  ~ call `x`",
        "  + call `y`",
        "equivalence (in a): MIR changes",
    ];
    let places = vec![Vec::new(), at(12, 13), Vec::new(), at(12, 13), at(31, 32), Vec::new()];
    let lines = Body {
        pairs: &pairs,
        statements: &[1, 2],
        shown: &[1, 2],
        details: &details,
        at: &places,
    }
    .lines();
    assert_eq!(
        lines[&1],
        texts(&[
            "same structure (in a)",
            "  ~ call `x`",
            "graph changes (in b)",
            "  ~ call `x`",
            "1 more under [2]",
            "equivalence (in a): MIR changes"
        ])
    );
    assert_eq!(
        lines[&2],
        texts(&[
            "same structure (in a)",
            "1 more under [1]",
            "graph changes (in b)",
            "  + call `y`",
            "1 more under [1]"
        ])
    );
    // Negative: with one group, no head goes to the second statement.
    let one = &details[2..];
    let lines = Body {
        pairs: &pairs,
        statements: &[1, 2],
        shown: &[1, 2],
        details: one,
        at: &places[2..],
    }
    .lines();
    assert_eq!(lines[&2], texts(&["  + call `y`", "1 more under [1]"]));
}
