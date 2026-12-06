//! The tests of the similarity by place: the class of the same gap, the class of a different
//! place, the group of the kind, the limits of the rules, and the restated form of a pair (see
//! "The similarity by place" in `README.md`).

use crate::files::Files;
use crate::mapping::Mapping;
use crate::similar::{Rule, Similar};

/// The two trees of a file `src/lib.rs`.
fn trees(old: &str, new: &str) -> (Files, Files) {
    let files = |text: &str| Files::from_texts([("src/lib.rs".to_string(), text.to_string())].into_iter().collect());
    (files(old), files(new))
}

/// The things of an accepted intent text and the restated pairs.
fn measure(old: &str, new: &str, text: &str) -> (Vec<Similar>, Vec<crate::Restated>) {
    let (old, new) = trees(old, new);
    let verdict = Mapping { old: &old, new: &new, text }.check();
    assert!(verdict.equal(), "{}", verdict.report());
    (verdict.similar(), verdict.restated())
}

const OLD_FN: &str = "fn a() {}\nfn f(a: u8) -> u8 {\n    let b = a + 1;\n    b * 2\n}\nfn z() {}\n";

/// A removed function and an added function between the same kept neighbors are in the same
/// gap: class (i-same). The restated form is one `replace` in place of the two statements.
#[test]
fn a_replaced_function_in_its_gap_is_of_the_same_place() {
    let new = "fn a() {}\nfn g(a: u8) -> u8 {\n    let b = a + 1;\n    b * 3\n}\nfn z() {}\n";
    let (all, pairs) = measure(OLD_FN, new, "add fn g\nremove fn f\n");
    let added = all.iter().find(|thing| thing.added).expect("the added function");
    assert_eq!((added.percent(0), added.percent(1), added.group), (Some(90), None, "item"), "{all:?}");
    assert_eq!(added.refused_by(), [true, true, true], "{all:?}");
    assert_eq!(pairs.len(), 1, "{pairs:?}");
    let edits = pairs[0].edits.as_ref().expect("a written form");
    assert_eq!(edits.len(), 2, "{edits:?}");
    assert!(
        edits.iter().any(|(_, text)| text.contains("replace {") && text.contains("b * 3")),
        "{edits:?}"
    );
}

/// An added function at a different place than the removed one is class (i-other); the rule
/// of the same gap does not refuse it, the rule by kind does (an item above 50 %). The form
/// is a move with an inner `replace`.
#[test]
fn a_function_at_a_different_place_is_a_move() {
    let new = "fn a() {}\nfn z() {}\nfn g(a: u8) -> u8 {\n    let b = a + 1;\n    b * 3\n}\n";
    let (all, pairs) = measure(OLD_FN, new, "add fn g\nremove fn f\n");
    let added = all.iter().find(|thing| thing.added).expect("the added function");
    assert_eq!((added.percent(0), added.percent(1)), (None, Some(90)), "{all:?}");
    assert_eq!(added.refused_by(), [true, false, true], "{all:?}");
    let edits = pairs[0].edits.as_ref().expect("a written form");
    assert!(
        edits
            .iter()
            .any(|(_, text)| text.starts_with("\nmove {") && text.contains("to file \"src/lib.rs\"")),
        "{edits:?}"
    );
}

/// A small statement of the same idiom at a different place is refused by each class above
/// 50 %, but the rule by kind lets it pass below 90 %.
#[test]
fn a_statement_of_the_same_idiom_passes_the_rule_by_kind() {
    let old = "fn a() {\n    log(1, \"x\");\n}\nfn b() {\n    run();\n}\n";
    let new = "fn a() {\n}\nfn b() {\n    run();\n    log(2, \"x\");\n}\n";
    let (all, _) = measure(old, new, "remove { log(1, \"x\"); }\nadd { log(2, \"x\"); } after { run(); }\n");
    let added = all.iter().find(|thing| thing.added).expect("the added statement");
    assert_eq!(added.group, "statement", "{all:?}");
    assert!(added.percent(1).is_some_and(|percent| percent > 50 && percent <= 90), "{all:?}");
    assert_eq!(
        [Rule::Each, Rule::SameGap, Rule::ByKind].map(|rule| added.refused(rule).is_some()),
        [true, false, false]
    );
}

/// The group of each kind of thing.
#[test]
fn the_groups_of_the_kinds() {
    use semilla_syntax::rs::SyntaxKind;
    let groups = [
        None,
        Some(SyntaxKind::FN),
        Some(SyntaxKind::USE),
        Some(SyntaxKind::LET_STMT),
        Some(SyntaxKind::VARIANT),
        Some(SyntaxKind::MATCH_ARM),
        Some(SyntaxKind::CALL_EXPR),
        Some(SyntaxKind::PARAM),
    ];
    assert_eq!(
        groups.map(Similar::group_of),
        ["file", "item", "import", "statement", "field", "arm", "expression", "other"]
    );
}

/// A pair whose statement writes more things is cut out of a written `add`, and the loop file
/// of two pairs whose edits overlap keeps the first.
#[test]
fn a_thing_is_cut_out_of_a_written_add() {
    let old = "fn a() {\n    log(1, \"x\");\n}\nfn b() {\n    run();\n}\n";
    let new = "fn a() {\n}\nfn b() {\n    run();\n    log(2, \"x\");\n    stop();\n}\n";
    let text = "remove { log(1, \"x\"); }\nadd { log(2, \"x\");\n    stop(); } after { run(); }\n";
    let (_, pairs) = measure(old, new, text);
    let pair = pairs.iter().find(|pair| pair.class == 1).expect("the pair at a different place");
    let (written, skipped) = crate::Restated::apply(text, &[pair, pair]);
    assert_eq!(skipped, 1);
    assert!(
        written.contains("move { log(1, \"x\"); }") && !written.contains("add { log") && written.contains("stop(); } after"),
        "{written}"
    );
}
