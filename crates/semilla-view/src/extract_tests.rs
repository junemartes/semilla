use super::*;

/// The trees of a step whose code lines start with `[3]` and with `+ `.
fn files(text: &str) -> semilla_transform::Files {
    semilla_transform::Files::from_texts([("src/lib.rs".to_string(), text.to_string())].into())
}

/// The stored review of each fold of an accepted verdict.
fn folds(review: &StoredReview<'_, '_>) -> Folds {
    match review.review() {
        Review::Folds(folds) => *folds,
        other => panic!("no review: {other:?}"),
    }
}

#[test]
fn each_statement_has_the_print_of_the_library_and_each_line_its_data() {
    let old = files("pub fn f() -> [u8; 1] {\n    [2]\n}\n");
    let new = files("pub fn f() -> [u8; 1] {\n    [3]\n}\n\npub fn g() -> i32 {\n    1\n    + 2\n}\n");
    let text = "step \"Raise f, add g.\" {\n    step \"f gives three.\" { rewrite { [2] } => { [3] } }\n    step \"g is new.\" { add fn g after { pub fn f … } }\n}\n";
    let verdict = semilla_transform::Mapping { old: &old, new: &new, text }.check();
    assert!(verdict.accepted(), "{}", verdict.result_line());
    let review = StoredReview { verdict: &verdict };
    let folds = folds(&review);
    let folds = [folds.removed, folds.carried, folds.large];
    // [R152-1] The prints of the statements are the lines of the view after its frame.
    let view = verdict.review().unwrap_or_default();
    let frame = verdict.frame().unwrap_or_default();
    let printed: Vec<&str> = folds[0]
        .statements
        .iter()
        .flat_map(|statement| &statement.print)
        .map(String::as_str)
        .collect();
    assert_eq!(printed, view.lines().skip(frame.lines().count()).collect::<Vec<_>>(), "{view}");
    assert_eq!(review.numbers(), [1, 2]);
    // [R152-10] With no note, the view of the step is the view of the library.
    assert_eq!(verdict.notes(), &[]);
    assert_eq!(review.step_view(), verdict.review());
    assert_eq!(folds[0].statements[0].step.as_deref(), Some("Raise f, add g."));
    assert_eq!(folds[0].statements[1].step, None);
    let substeps = folds[0].statements.iter().flat_map(|statement| &statement.substeps);
    let substeps: Vec<(usize, &str)> = substeps.map(|substep| (substep.number, substep.text.as_str())).collect();
    assert_eq!(substeps, [(1, "f gives three."), (2, "g is new.")]);
    // [R152-5] Each field of a line comes from the data: a line whose text starts with `[3]`
    // or with `+ ` keeps its text, and its marks are the statements of the data.
    let code: Vec<(&str, usize, &[usize], Option<RowSide>)> = folds[0]
        .statements
        .iter()
        .flat_map(|statement| &statement.lines)
        .filter(|row| row.kind == RowKind::Code)
        .map(|row| (row.text.as_str(), row.line, row.marks.as_slice(), row.side))
        .collect();
    assert!(code.contains(&("    [3]", 2, &[1][..], Some(RowSide::New))), "{code:?}");
    assert!(code.contains(&("    [2]", 2, &[1][..], Some(RowSide::Old))), "{code:?}");
    assert!(code.contains(&("    + 2", 7, &[2][..], Some(RowSide::New))), "{code:?}");
    // Each row has the print of its line in its block: the place line first.
    let rows = &folds[0].statements[0].lines;
    assert_eq!(rows[0].kind, RowKind::Place);
    assert!(
        rows.iter()
            .all(|row| folds[0].statements[0].print.iter().any(|line| line.ends_with(&row.print))),
        "{rows:?}"
    );
}

/// The old and the new trees of two files: a changed fn, a new fn, a fn that moves to a
/// different file with a change, and a removed fn.
fn four_kinds() -> (semilla_transform::Files, semilla_transform::Files) {
    let tree = |lib: &str, x: &str| {
        semilla_transform::Files::from_texts([("src/lib.rs".to_string(), lib.to_string()), ("src/x.rs".to_string(), x.to_string())].into())
    };
    (
        tree(
            "pub fn f() -> i32 {\n    1\n}\n\npub fn h() -> i32 {\n    2\n}\n\npub fn gone() -> i32 {\n    3\n}\n",
            "pub fn k() {}\n",
        ),
        tree(
            "pub fn f() -> i32 {\n    10\n}\n\npub fn g() -> i32 {\n    let a = 1;\n    a + 1\n}\n",
            "pub fn k() {}\n\npub fn h() -> i32 {\n    5\n}\n",
        ),
    )
}

/// An intent file with two steps: a `move` with an inner statement and a `remove`, then a
/// `replace` and an `add` of two lines.
const FOUR_KINDS: &str = "step \"Move h, remove gone.\" {\n    file \"src/lib.rs\" {\n        move { pub fn h … } to file \"src/x.rs\" {\n            replace { 2 } => { 5 }\n        }\n        remove fn gone\n    }\n}\nstep \"Change f, add g.\" {\n    file \"src/lib.rs\" {\n        replace { 1 } => { 10 }\n        add fn g after { pub fn f … }\n    }\n}\n";

#[test]
fn the_print_of_each_statement_is_the_print_of_the_library_of_that_statement_alone() {
    let (old, new) = four_kinds();
    let verdict = semilla_transform::Mapping {
        old: &old,
        new: &new,
        text: FOUR_KINDS,
    }
    .check();
    assert!(verdict.accepted(), "{:#?}", verdict.answers());
    let folds = folds(&StoredReview { verdict: &verdict });
    [ViewFold::Removed, ViewFold::Carried, ViewFold::Large]
        .into_iter()
        .zip([&folds.removed, &folds.carried, &folds.large])
        .for_each(|(view, fold)| {
            let data = verdict.review_data(view).unwrap_or_default();
            let statements: Vec<&ReviewStatement> = data.steps.iter().flat_map(|step| &step.statements).collect();
            assert_eq!(statements.len(), 5, "{data:#?}");
            assert_eq!(fold.statements.len(), statements.len(), "{fold:#?}");
            fold.statements.iter().zip(statements).for_each(|(stored, statement)| {
                // The lines of the step head come first on the first statement of a step.
                let step = stored.step.as_ref().map_or(0, |_| 2);
                let alone = Body::of(ReviewStep {
                    statements: vec![statement.clone()],
                    ..ReviewStep::default()
                });
                assert_eq!(stored.print[step..], alone.0, "statement {}: {stored:#?}", statement.number);
                let head = format!("{}[{}] {}", "  ".repeat(statement.depth), statement.number, statement.head[0]);
                assert_eq!(stored.print[step + statement.scopes.len()], head, "{stored:#?}");
            });
        });
    let kinds: Vec<&str> = folds.removed.statements.iter().map(StatementReview::title).collect();
    assert_eq!(kinds.len(), 5, "{kinds:?}");
    assert!(
        kinds[0].starts_with("move {") && kinds[1].starts_with("replace") && kinds[2].starts_with("remove fn gone"),
        "{kinds:?}"
    );
    assert!(kinds[3].starts_with("replace") && kinds[4].starts_with("add fn g"), "{kinds:?}");
    assert_eq!(
        folds
            .removed
            .statements
            .iter()
            .map(|statement| statement.step.as_deref())
            .collect::<Vec<_>>(),
        [Some("Move h, remove gone."), None, None, Some("Change f, add g."), None]
    );
}

#[test]
fn a_cut_with_a_wrong_count_is_an_error() {
    let (old, new) = four_kinds();
    let verdict = semilla_transform::Mapping {
        old: &old,
        new: &new,
        text: FOUR_KINDS,
    }
    .check();
    let data = verdict.review_data(ViewFold::Removed).unwrap_or_default();
    let text = verdict.review_with(ViewFold::Removed).unwrap_or_default();
    let lines: Vec<&str> = text.lines().skip(data.frame().lines().count()).collect();
    assert!(Cut::of(&data).and_then(|cut| cut.apply(lines.clone())).is_ok());
    // One line more or one line less than the parts have is an error with one message.
    let more: Vec<&str> = lines.iter().copied().chain(["extra"]).collect();
    let error = Cut::of(&data).and_then(|cut| cut.apply(more)).map(|_| ()).unwrap_err();
    assert!(error.starts_with("the review by statement is not stored: "), "{error}");
    assert!(Cut::of(&data).and_then(|cut| cut.apply(lines[1..].to_vec())).is_err());
}

/// A fresh step has no corpus registration. Its live review needs the same
/// transfer hint and, after revision, the same origin as a standalone check.
#[test]
fn the_step_view_distinguishes_a_missing_transfer_from_a_checked_move() {
    let code = "def project_name(self):\n    name = self.metadata['name']\n    return name\n";
    let old = semilla_transform::Files::from_texts([("manager.py".into(), code.into())].into());
    let new = semilla_transform::Files::from_texts([("manager.py".into(), String::new()), ("compat.py".into(), code.into())].into());
    let review = |edit| {
        let text = format!("step \"Extract the compatibility helper.\" {{ file \"manager.py\" changed {{ {edit} }} add file \"compat.py\" }}");
        let verdict = semilla_transform::Mapping {
            old: &old,
            new: &new,
            text: &text,
        }
        .check();
        assert!(verdict.accepted(), "{}", verdict.report());
        StoredReview { verdict: &verdict }.step_view().unwrap_or_default()
    };
    let deletion = review(format!("delete {code:?}"));
    assert!(deletion.contains("use a move"), "{deletion}");
    let transfer = review(format!("move {code:?} to \"compat.py\""));
    assert!(
        transfer.contains("moved from manager.py:1 to compat.py:1") && !transfer.contains("use a move"),
        "{transfer}"
    );
}

#[test]
fn all_folds_keep_the_position_of_repeated_step_titles_on_each_statement() {
    let old = files("fn f() { if a { return 1; } log(); }");
    let new = files("fn f() { if b { return 2; } save(); }");
    let text = r#"step "Same." { replace { a } => { b } replace { 1 } => { 2 } } step "Same." { replace { log } => { save } }"#;
    let verdict = semilla_transform::Mapping { old: &old, new: &new, text }.check();
    let folds = folds(&StoredReview { verdict: &verdict });
    for fold in [folds.removed, folds.carried, folds.large] {
        assert_eq!(fold.statements.iter().map(|stmt| stmt.intent_step).collect::<Vec<_>>(), [1, 1, 2]);
    }
}

#[test]
fn the_view_keeps_every_line_of_a_statement_heading() {
    let source = StatementReview {
        number: 1,
        head: vec!["add {".to_owned(), "    let x = compute();".to_owned(), "}".to_owned()],
        summary: "add { … }".to_owned(),
        ..StatementReview::default()
    };
    let view = crate::StatementView::one(1, &semilla_core::treeform::TreeForm::default(), &source);
    assert_eq!(view.head, "add {\n    let x = compute();\n}");
    assert_eq!(view.summary, source.summary);
}

#[test]
fn repeated_places_keep_both_ranges_even_when_their_code_is_folded() {
    let source = "fn first() {\n    do_it();\n}\nfn second() {\n    do_it();\n}\n";
    let old = files(source);
    let new = files(&source.replace("do_it", "proceed"));
    let text = "step \"Redirect both calls.\" { rewrite { do_it } => { proceed } }\n";
    let verdict = semilla_transform::Mapping { old: &old, new: &new, text }.check();
    assert!(verdict.accepted(), "{}", verdict.result_line());
    let review = folds(&StoredReview { verdict: &verdict });
    for fold in [review.removed, review.carried, review.large] {
        let rows = &fold.statements[0].lines;
        assert!(rows.iter().any(|row| row.kind == RowKind::Same));
        let ranges = rows
            .iter()
            .flat_map(|row| &row.sites)
            .map(|site| {
                assert_eq!(site.file, "src/lib.rs");
                assert_eq!(site.first, site.last);
                (site.old, site.first)
            })
            .collect::<Vec<_>>();
        assert_eq!(ranges, [(true, 2), (false, 2), (true, 5), (false, 5)]);
    }
}

#[test]
fn a_move_with_one_place_keeps_its_two_ranges() {
    let old = files("fn first() {\n    one();\n    end();\n}\nfn second() {\n    start();\n}\n");
    let new = files("fn first() {\n    end();\n}\nfn second() {\n    start();\n    one();\n}\n");
    let text = "move { one(); } to after { start(); }\n";
    let verdict = semilla_transform::Mapping { old: &old, new: &new, text }.check();
    assert!(verdict.accepted(), "{}", verdict.result_line());
    let review = folds(&StoredReview { verdict: &verdict });
    let rows = &review.removed.statements[0].lines;
    let ranges: Vec<_> = rows
        .iter()
        .flat_map(|row| &row.sites)
        .map(|site| (site.old, site.first, site.last))
        .collect();
    assert_eq!(ranges, [(true, 2, 2), (false, 6, 6)]);
}
