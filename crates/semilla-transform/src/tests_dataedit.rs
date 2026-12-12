use crate::files::Files;
use crate::mapping::Mapping;
use crate::tests_map::Tree;
use crate::tests_part49b::under;
use crate::tests_view37::Lib;
use crate::viewfold::ViewFold;

const OLD: &[(&str, &str)] = &[("cases/a.txt", "red\nold\n"), ("cases/b.txt", "keep\nold\n")];
const NEW: &[(&str, &str)] = &[("cases/a.txt", "blue\nnew\n"), ("cases/b.txt", "keep\nnew\n")];

#[test]
fn a_bulk_change_and_local_edits_share_only_the_file() {
    for intent in [
        r#"files under "cases" ending ".txt" changed "old" => "new"
file "cases/a.txt" changed "red" => "blue""#,
        r#"files under "cases" ending ".txt" changed "old" => "new"
file "cases/a.txt" changed { replace "red" => "blue" at start }"#,
    ] {
        Tree { old: OLD, new: NEW, intent }.equal();
        let lib = Lib::trees(OLD, NEW);
        let (verdict, review) = lib.verdict(intent, ViewFold::default());
        let bulk = under(&review, 1);
        let local = under(&review, 2);
        assert!(verdict.view_places().unwrap().complete(), "{review}");
        assert_eq!(bulk.matches("+    2  new").count(), 2, "{review}");
        assert!(
            !bulk.contains("blue") && !local.contains("cases/b.txt") && !local.contains("+    2"),
            "{review}"
        );
        assert!(local.contains("+    1  blue"), "{review}");
    }
}

#[test]
fn two_claims_cannot_own_the_same_bytes() {
    let check = |intent| Tree {
        old: OLD,
        new: &[("cases/a.txt", "red\nnew\n"), ("cases/b.txt", "keep\nnew\n")],
        intent,
    };
    check(
        r#"files under "cases" ending ".txt" changed "old" => "new"
file "cases/a.txt" changed "old" => "new""#,
    )
    .not_equal("overlap");
    check(
        r#"files under "cases" ending ".txt" changed "old" => "new"
file "cases/a.txt" changed { replace "old" => "new" after "\n" }"#,
    )
    .not_equal("overlap");
}

#[test]
fn adjacent_ranges_do_not_disguise_context_as_an_edit() {
    let check = |intent| Tree {
        old: &[("a", "keep\nold\n")],
        new: &[("a", "keep\nnew\n")],
        intent,
    };
    check(r#"file "a" changed { delete "keep\nold\n" insert "keep\nnew\n" at end }"#).not_equal("unchanged lines");
    check(
        r#"file "a" changed { delete "keep\n" }
file "a" changed { insert "keep\n" after "keep\n" replace "old" => "new" }"#,
    )
    .not_equal("unchanged lines");
    Tree {
        old: &[("a", "keep\n")],
        new: &[("a", "keep\n")],
        intent: r#"file "a" changed { delete "keep\n" insert "keep\n" at end }"#,
    }
    .not_equal("does not explain");
    Tree {
        old: &[("a", "first\nsecond\n")],
        new: &[("a", "second\nfirst\n")],
        intent: r#"file "a" changed { delete "first\n" insert "first\n" at end }"#,
    }
    .equal();
}

#[test]
fn a_rename_preserves_the_old_lines_for_literals_keys_and_bulk_edits() {
    let lib = Lib::trees(&[("d/a.toml", "keep = 1\nx = 2\n")], &[("b.toml", "keep = 1\nx = 3\n")]);
    for op in [
        r#"file "b.toml" changed "2" => "3""#,
        r#"file "b.toml" changed key "x""#,
        r#"files under "d" ending ".toml" changed "2" => "3""#,
    ] {
        let intent = format!("file \"d/a.toml\" => \"b.toml\"\n{op}");
        let (verdict, review) = lib.verdict(&intent, ViewFold::default());
        assert!(verdict.view_places().unwrap().complete(), "{review}");
        assert!(
            review.contains("-    2  x = 2") && review.contains("+    2  x = 3") && !review.contains("+    1"),
            "{review}"
        );
    }
}

#[test]
fn keys_compose_across_additions_removals_and_changes_in_length() {
    Tree {
        old: &[("a.toml", "a = 1\nb = 3\nremove = 0\n")],
        new: &[("a.toml", "c = 8\na = 200\nb = 4\n")],
        intent: r#"file "a.toml" changed key "b"
file "a.toml" removed key "remove"
file "a.toml" changed key "a"
file "a.toml" added key "c""#,
    }
    .equal();
    let lib = Lib::trees(&[("a.toml", "v = { a = 1, b = 3 }\n")], &[("a.toml", "v = { a = 20, b = 4 }\n")]);
    let intent = r#"file "a.toml" changed key "v.a"
file "a.toml" changed key "v.b""#;
    let (verdict, review) = lib.verdict(intent, ViewFold::default());
    assert!(verdict.view_places().unwrap().complete(), "{review}");
    assert!(review.contains("«20»") && review.contains("«4»"), "{review}");
    assert!(review.contains("changed -1 +1, moved"), "{review}");
}

#[test]
fn the_partial_review_skips_rejected_anchors_and_keeps_accepted_edits() {
    let files = |val: &str| Files::from_texts(["a", "b"].map(|p| (p.to_owned(), val.to_owned())).into());
    let (old, new) = (files("before"), files("after"));
    for rejected in [
        r#"file "a" changed { insert "X" before "absent" }"#,
        r#"file "missing" changed "before" => "after""#,
    ] {
        let text = format!("{rejected}\nfile \"b\" changed \"before\" => \"after\"");
        let verdict = Mapping {
            old: &old,
            new: &new,
            text: &text,
        }
        .check();
        assert!(!verdict.accepted());
        let (review, _) = verdict.part_review().unwrap();
        assert!(
            !under(&review, 1).contains("-    1  before") && under(&review, 2).contains("+    1  after"),
            "{review}"
        );
    }
}

#[test]
fn changing_permissions_does_not_repeat_the_content_change() {
    let files = |val: &str| Files::from_texts([("run.sh".to_owned(), val.to_owned())].into());
    let old = files("echo old\n");
    let mut new = files("echo new\n");
    new.modes.insert("run.sh".to_owned(), crate::modes::Mode::Executable);
    let verdict = Mapping {
        old: &old,
        new: &new,
        text: "file \"run.sh\" mode\nfile \"run.sh\" changed \"old\" => \"new\"",
    }
    .check();
    let review = verdict.review_with(ViewFold::default()).unwrap();
    assert!(verdict.view_places().unwrap().complete(), "{review}");
    assert_eq!(review.matches("+    1  echo new").count(), 1, "{review}");
}

#[test]
fn a_literal_deletion_at_the_start_keeps_the_rest_of_the_line_visible() {
    let lib = Lib::trees(&[("a", "prefix:text\n")], &[("a", "text\n")]);
    let view = lib.view(r#"file "a" changed "prefix:" => """#, ViewFold::default());
    assert!(view.contains("+    1  text"), "{view}");
}

#[test]
fn a_rejected_bulk_selection_has_no_partial_writes() {
    let old = Files::from_texts([("d/a".into(), "old".into()), ("d/ba".into(), "old".into())].into());
    let new = Files::from_texts([("d/a".into(), "new".into()), ("d/ba".into(), "other".into())].into());
    let text = r#"files under "d" ending "a" changed "old" => "new""#;
    let verdict = Mapping { old: &old, new: &new, text }.check();
    assert!(!verdict.accepted());
    assert!(verdict.report().contains("2 files differ"), "{}", verdict.report());
    assert!(!verdict.part_review().unwrap().0.contains("+    1"));
}

#[test]
fn a_move_places_the_same_text_in_an_existing_or_added_file() {
    const SOURCE: (&str, &str) = ("a", "head\nbody\n");
    const ONE: &[(&str, &str)] = &[SOURCE];
    const BOTH: &[(&str, &str)] = &[SOURCE, ("b", "title\n")];
    let new = &[("a", "head\n"), ("b", "title\nbody\n")];
    let transfer = r#"file "a" changed { move "body\n" to "b" }"#;
    let add = r#"file "a" changed { move "body\n" to "b" }
        add file "b""#;
    for (old, intent) in [(ONE, add), (BOTH, transfer)] {
        Tree { old, new, intent }.equal();
        let trees = Lib::trees(old, new);
        let (verdict, review) = trees.verdict(intent, ViewFold::default());
        assert!(verdict.view_places().unwrap().complete(), "{review}");
        assert!(review.contains("moved from a:2 to b:2"), "{review}");
        assert!(review.contains("-    2  body") && review.contains("+    2  body"), "{review}");
    }
}

#[test]
fn a_move_checks_both_ends_and_cannot_cover_a_copy() {
    let old = &[("a", "body\n"), ("b", "")];
    let intent = r#"file "a" changed { move "body\n" to "b" }"#;
    for new in [
        &[("a", ""), ("b", "")],
        &[("a", ""), ("b", "BODY\n")],
        &[("a", ""), ("b", "body\nbody\n")],
    ] {
        Tree { old, new, intent }.not_equal("occur once in b");
    }
    let new = &[("a", ""), ("b", "body\n")];
    Tree {
        old: &[("a", "body\nbody\n"), ("b", "")],
        new,
        intent,
    }
    .not_equal("occur once in a");
    Tree {
        old: &[("a", "body\n"), ("b", "body\n")],
        new,
        intent,
    }
    .not_equal("new to b");
    Tree {
        old,
        new: &[("a", "body\n"), ("b", "body\n")],
        intent,
    }
    .not_equal("must leave a");
    Tree {
        old,
        new: &[("a", "")],
        intent,
    }
    .not_equal("UTF-8 destination");
    Tree {
        old,
        new,
        intent: r#"file "a" changed { move "body\n" to "a" }"#,
    }
    .not_equal("different non-Rust");
    Tree {
        old,
        new,
        intent: r#"file "a" changed { move "body\n" to "b.rs" }"#,
    }
    .not_equal("different non-Rust");
}

#[test]
fn moved_bytes_have_one_origin_and_added_files_still_need_an_owner() {
    let intent = r#"file "a" changed { move "body" to "b" }
        file "c" changed { move "ody" to "b" }"#;
    let new = &[("a", ""), ("b", "body"), ("c", "")];
    Tree {
        old: &[("a", "body"), ("c", "ody")],
        new,
        intent: r#"file "a" changed { move "body" to "b" }
        file "c" changed { move "ody" to "b" }
        add file "b""#,
    }
    .not_equal("overlap");
    Tree {
        old: &[("a", "body"), ("c", "ody"), ("b", "")],
        new,
        intent,
    }
    .not_equal("overlap");
    Tree {
        old: &[("a", "body")],
        new: &[("a", ""), ("b", "body")],
        intent: r#"file "a" changed { move "body" to "b" }"#,
    }
    .not_equal("b");
}
