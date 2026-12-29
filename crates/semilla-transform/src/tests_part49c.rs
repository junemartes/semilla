//! The tests of the marks of the changed tokens, of the parts of one string or comment that
//! more than one statement changes, and of the lines that print one time.

use crate::tests_part49b::under;
use crate::tests_view37::Lib;
use crate::viewfold::ViewFold;

const OLD_TEXTS: &str = "fn one() {\n    let s = \"one two three\";\n    f(s);\n}\n";

const NEW_TEXTS: &str = "fn two() {\n    let s = \"uno two tres\";\n    f(s);\n}\n";

const INTENT_TEXTS: &str = "rename fn one => two\ntext \"one\" => \"uno\"\ntext \"three\" => \"tres\"\n";

/// Two `text` statements on one string literal: each shows the line with the marks of its own
/// part, and the property of the view places sees each of them.
#[test]
fn each_text_statement_on_one_string_shows_the_line_with_its_own_part() {
    let lib = Lib::of(OLD_TEXTS, NEW_TEXTS);
    let (verdict, view) = lib.verdict(INTENT_TEXTS, ViewFold::default());
    let places = verdict.view_places().unwrap_or_default();
    assert!(places.complete(), "{}\n{view}", places.text());
    let second = under(&view, 2);
    assert!(second.contains("let s = \"«one» two three\";"), "{second}\n---\n{view}");
    assert!(second.contains("let s = \"«uno» two tres\";"), "{second}\n---\n{view}");
    let third = under(&view, 3);
    assert!(third.contains("let s = \"one two «three»\";"), "{third}\n---\n{view}");
    assert!(third.contains("let s = \"uno two «tres»\";"), "{third}\n---\n{view}");
}

/// A rename marks the name token on the old and on the new line; a line that a statement adds
/// as a whole has no marks.
#[test]
fn a_line_marks_only_the_tokens_that_its_statement_changes() {
    let lib = Lib::of("fn one() {\n    f(1);\n}\n", "fn two() {\n    f(1);\n    g(2);\n}\n");
    let view = lib.view("rename fn one => two\nadd { g(2); } after { f(1); }\n", ViewFold::default());
    let first = under(&view, 1);
    assert!(first.contains("fn «one»() {"), "{first}\n---\n{view}");
    assert!(first.contains("fn «two»() {"), "{first}\n---\n{view}");
    let second = under(&view, 2);
    assert!(second.contains("+    3  g(2);"), "{second}\n---\n{view}");
}

/// The data holds the ranges of the marks; the text form prints them.
#[test]
fn the_review_data_holds_the_changed_ranges_of_a_line() {
    let lib = Lib::of(OLD_TEXTS, NEW_TEXTS);
    let (verdict, _) = lib.verdict(INTENT_TEXTS, ViewFold::default());
    let data = verdict.review_data(ViewFold::default()).unwrap_or_default();
    let third = data.steps.iter().flat_map(|step| &step.statements).find(|stmt| stmt.number == 3);
    let ranges: Vec<Vec<(usize, usize)>> = third
        .into_iter()
        .flat_map(|stmt| &stmt.blocks)
        .flat_map(|block| &block.lines)
        .filter_map(|line| match line {
            crate::ReviewLine::Code { changed, .. } => Some(changed.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(ranges, vec![vec![(21, 26)], vec![(21, 25)]]);
}

/// A statement that shows lines with a sign has no `see` line and no `no own lines` count.
#[test]
fn a_statement_with_lines_of_its_own_says_no_see_and_shows_its_count() {
    let lib = Lib::of(OLD_TEXTS, NEW_TEXTS);
    let view = lib.view(INTENT_TEXTS, ViewFold::default());
    assert!(!view.contains("no own lines"), "{view}");
    assert!(!view.contains("see ["), "{view}");
}

const OLD_ADD: &str = "fn a() {\n    start();\n}\n";

const NEW_ADD: &str = "fn a() {\n    start();\n    let alpha_value = compute_alpha(1);\n    let beta_value = compute_beta(2);\n    let gamma_value = compute_gamma(3);\n}\n";

const INTENT_ADD: &str = "add {\n    let alpha_value = compute_alpha(1);\n    let beta_value = compute_beta(2);\n    let gamma_value = compute_gamma(3);\n} after { start(); }\n";

/// A long literal replacement in a data file shows its operands in the diff under its head.
#[test]
fn a_data_replacement_folds_its_repeated_literals_and_keeps_the_path() {
    let old = "a sentence that the file repeats ".repeat(20);
    let new = format!("updated {old}");
    let lib = Lib::trees(&[("notes.md", &old)], &[("notes.md", &new)]);
    let intent = format!("file \"notes.md\" changed {old:?} => {new:?}\n");
    let (verdict, view) = lib.verdict(&intent, ViewFold::default());
    let data = verdict.review_data(ViewFold::default()).unwrap_or_default();
    let stmt = &data.steps[0].statements[0];
    assert_eq!(stmt.head, ["file \"notes.md\" changed … => …"], "{view}");
    assert!(verdict.view_places().unwrap_or_default().complete(), "{view}");
}

/// The head of a statement whose text prints again as the code below it folds to one line,
/// and the property of the view places checks that no head prints again.
#[test]
fn a_head_that_the_code_below_prints_again_folds_to_one_line() {
    let lib = Lib::of(OLD_ADD, NEW_ADD);
    let (verdict, view) = lib.verdict(INTENT_ADD, ViewFold::default());
    let places = verdict.view_places().unwrap_or_default();
    assert!(places.complete(), "{}\n{view}", places.text());
    let first = under(&view, 1);
    assert_eq!(first.matches("let gamma_value").count(), 1, "{first}\n---\n{view}");
    assert!(first.contains("more lines of the statement, as the code below shows"), "{first}");
    let data = verdict.review_data(ViewFold::default()).unwrap_or_default();
    let stmt = &data.steps[0].statements[0];
    assert_eq!((stmt.head.len(), stmt.head_folded, stmt.head_again()), (1, 4, 0), "{view}");
}

/// The head of an `add comment` with many lines keeps the first line of the comment: the lines of the
/// comment print one time, as the code below the head.
#[test]
fn the_head_of_a_long_comment_keeps_its_first_line() {
    let lines = (1..=8).map(|k| format!("// The line {k} of a long comment.")).collect::<Vec<_>>();
    let lib = Lib::of("fn a() {}\n", &format!("{}\nfn a() {{}}\n", lines.join("\n")));
    let intent = format!("add comment \"{}\" before {{ fn a() {{}} }}\n", lines.join("\\n"));
    let (verdict, view) = lib.verdict(&intent, ViewFold::default());
    let places = verdict.view_places().unwrap_or_default();
    assert!(places.complete(), "{}\n{view}", places.text());
    let data = verdict.review_data(ViewFold::default()).unwrap_or_default();
    assert_eq!(
        data.steps[0].statements[0].head,
        ["add comment \"// The line 1 of a long comment. …\" before { fn a() {} }"],
        "{view}"
    );
}

/// A raw string literal of a head can hold quotes: its first line stays too.
#[test]
fn the_head_of_a_long_raw_string_keeps_its_first_line() {
    let lines = |word: &str| (1..=5).map(|k| format!("The \"{word}\" of line {k}.")).collect::<Vec<_>>().join("\n");
    let file = |word: &str| format!("const S: &str = r#\"{}\"#;\n", lines(word));
    let (old, new) = (file("text"), file("code"));
    let intent = format!("text r#\"{}\"# => r#\"{}\"#\n", lines("text"), lines("code"));
    let lib = Lib::of(&old, &new);
    let (verdict, view) = lib.verdict(&intent, ViewFold::default());
    let places = verdict.view_places().unwrap_or_default();
    assert!(places.complete(), "{}\n{view}", places.text());
    let data = verdict.review_data(ViewFold::default()).unwrap_or_default();
    let head = "text r#\"The \"text\" of line 1. …\"# => r#\"The \"code\" of line 1. …\"#";
    assert_eq!(data.steps[0].statements[0].head, [head], "{view}");
}

/// Each statement has the substeps around it. A number counts from 1 in the step or the substep
/// that is around it.
#[test]
fn the_review_data_holds_the_substeps_of_a_statement() {
    let texts = |numbers: [u8; 5]| numbers.map(|number| format!("const N{}: u8 = {number};\n", number % 10)).concat();
    let edit = |number: u8| format!("rewrite {{ {number} }} => {{ {} }}\n", number + 10);
    let [one, two, three, four, five] = [1, 2, 3, 4, 5].map(edit);
    let intent = format!(
        "step \"All.\" {{ {one} step \"A.\" {{ step \"B.\" {{ {two} }} step \"C.\" {{ {three} }} }} step \"D.\" {{ {four} }} }}\nstep \"Last.\" {{ step \"E.\" {{ {five} }} }}\n"
    );
    let lib = Lib::of(&texts([1, 2, 3, 4, 5]), &texts([11, 12, 13, 14, 15]));
    let (verdict, view) = lib.verdict(&intent, ViewFold::default());
    let data = verdict.review_data(ViewFold::default()).unwrap_or_default();
    let substeps = data.steps.iter().flat_map(|step| &step.statements).map(|stmt| {
        let parts = stmt.substeps.iter().map(|substep| format!("{} {}", substep.number, substep.text));
        parts.collect::<Vec<_>>().join(" ")
    });
    assert_eq!(substeps.collect::<Vec<_>>(), ["", "1 A. 1 B.", "1 A. 2 C.", "2 D.", "1 E."], "{view}");
}

/// A `text` statement in a string literal over many lines shows the line that it changes and a
/// few kept lines around it, not the first line of the literal.
#[test]
fn a_text_statement_in_a_long_string_shows_only_the_lines_near_its_change() {
    let words = [
        "alpha", "bravo", "charlie", "delta", "echo", "foxtrot", "golf", "hotel", "india", "juliet",
    ];
    let old = format!("const S: &str = \"\n{}\n\";\n", words.join("\n"));
    let lib = Lib::of(&old, &old.replace("echo", "ECHO"));
    let view = lib.view("text \"echo\" => \"ECHO\"\n", ViewFold::default());
    let first = under(&view, 1);
    assert!(first.contains("+    6  ECHO") && first.contains("-    6  echo"), "{first}");
    assert!(!first.contains("const S: &str"), "{first}");
    assert!(!first.contains("alpha") && !first.contains("juliet"), "{first}");
}

/// A fold of a large new function never hides the moved lines that change on the way: the
/// `move` with an inner `replace` shows the changed line.
#[test]
fn a_fold_never_hides_moved_code_with_an_inner_edit() {
    let lib = Lib::of(crate::tests_part49b::OLD_EXTRACT, crate::tests_part49b::NEW_EXTRACT);
    let view = lib.view(crate::tests_part49b::INTENT_EXTRACT, ViewFold::Large);
    assert!(view.contains(".cloned()"), "{view}");
    assert!(under(&view, 5).contains(".cloned()"), "{view}");
}

/// A `move` into a new `let` and a `wrap` of the next statement: the line of the `if` prints
/// first under the `move` (in its unit) and the `wrap` writes it. The view counts it under the
/// `wrap`, which shows it with a sign, so the property of the view lines holds.
#[test]
fn a_line_counts_under_the_statement_that_shows_it_with_a_sign() {
    let old = "fn see(map: &mut M, i: usize, place: P) {\n    map.entry(i).or_default().push(place);\n}\n";
    let new = "fn see(map: &mut M, i: usize, place: P) {\n    let places = map.entry(i).or_default();\n    if !places.contains(&place) {\n        places.push(place);\n    }\n}\n";
    let intent = "in fn see {\n    move { map.entry(i).or_default() } => { places } to let places\n    wrap { map.entry(i).or_default().push(place); } => { if !places.contains(&place) { … } }\n}\n";
    let view = Lib::of(old, new).view(intent, ViewFold::default());
    assert!(under(&view, 2).contains("+    3  if !places.contains(&place) {"), "{view}");
}

/// A move and two independent edits keep the old and new paths and the owning statement
/// for every signed data line, including an inserted empty line.
#[test]
fn the_view_checks_literal_lines_independently_on_each_side_of_a_move() {
    let lib = Lib::trees(&[("from.md", "old\nkeep\nend\n")], &[("to.md", "new\nkeep\n\nend\n")]);
    let intent =
        "file \"from.md\" => \"to.md\"\nfile \"to.md\" changed \"old\" => \"new\"\nfile \"to.md\" changed { insert \"\\n\" before \"end\\n\" }\n";
    let (verdict, _) = lib.verdict(intent, ViewFold::default());
    let review = verdict.view().unwrap();
    let mut data = review.data(ViewFold::default());
    let places = crate::ViewPlaces::of(&review, &data);
    assert!(places.complete(), "{}", places.text());
    let (_, statements) = data.steps[0].statements.split_at_mut(1);
    let [replace, insert] = statements else {
        panic!("expected both data statements")
    };
    std::mem::swap(&mut replace.blocks, &mut insert.blocks);
    let places = crate::ViewPlaces::of(&review, &data);
    let old = (true, "from.md".to_string(), 1);
    let new = (false, "to.md".to_string(), 1);
    let blank = (false, "to.md".to_string(), 3);
    assert!(places.unshown.contains(&(2, old.clone())) && places.unshown.contains(&(2, new.clone())));
    assert!(places.unshown.contains(&(3, blank.clone())));
    assert!(places.foreign.contains(&(3, old)) && places.foreign.contains(&(3, new)));
    assert!(places.foreign.contains(&(2, blank)));
}

/// A data edit cannot claim context lines as a deletion or insertion, even when no
/// statement owns the unchanged line.
#[test]
fn extra_signed_context_under_a_data_edit_is_foreign() {
    let lib = Lib::trees(&[("notes.md", "keep\nold\n")], &[("notes.md", "keep\nnew\n")]);
    let (verdict, _) = lib.verdict("file \"notes.md\" changed \"old\" => \"new\"\n", ViewFold::default());
    let review = verdict.view().unwrap();
    let mut data = review.data(ViewFold::default());
    let stmt = &mut data.steps[0].statements[0];
    let lines = &mut stmt.blocks[0].lines;
    let item = lines
        .iter_mut()
        .find_map(|line| match line {
            crate::ReviewLine::Code {
                line,
                side: crate::LineSide::Old,
                ..
            } => Some(line),
            _ => None,
        })
        .unwrap();
    *item = 1;
    let places = crate::ViewPlaces::of(&review, &data);
    assert_eq!(places.foreign, [(1, (true, "notes.md".to_owned(), 1))]);
    assert_eq!(places.unshown, [(1, (true, "notes.md".to_owned(), 2))]);
}

/// Line endings are visible on the signed lines even when the file moves and the text of
/// each line, excluding its ending, stays the same.
#[test]
fn a_literal_shows_byte_only_edits_after_a_file_move() {
    let lib = Lib::trees(&[("from.md", "intro\r\nword")], &[("to.md", "intro\nword\n")]);
    let intent = "file \"from.md\" => \"to.md\"\nfile \"to.md\" changed { replace \"\\r\\n\" => \"\\n\" insert \"\\n\" at end }\n";
    let (verdict, view) = lib.verdict(intent, ViewFold::default());
    let places = verdict.view_places().unwrap();
    assert!(places.complete(), "{}\n{view}", places.text());
    let change = under(&view, 2);
    for expected in [
        "-    1  intro",
        "CRLF line ending",
        "-    2  word",
        "No newline at end of file",
        "+    1  intro",
        "+    2  word",
    ] {
        assert!(change.contains(expected), "{expected}\n{change}");
    }
}
