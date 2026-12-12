//! The filters compose with the existing fold options of the review command.

use super::{Command, ViewFold};

fn parse(flags: &str) -> Result<Command, String> {
    let line = format!("review {flags} old new example.intent");
    Command::parse(&line.split_whitespace().map(str::to_string).collect::<Vec<_>>())
}

#[test]
fn the_review_accepts_the_filter_and_the_fold_in_either_order() {
    let full = parse("--flow --step 2 --full").unwrap().review;
    assert!(full.flow);
    assert_eq!(full.step, Some(2));
    assert_eq!(full.fold, ViewFold::Carried);
    let folded = parse("--folded --step 1").unwrap().review;
    assert!(!folded.flow);
    assert_eq!(folded.step, Some(1));
    assert_eq!(folded.fold, ViewFold::Large);
}

#[test]
fn malformed_filters_and_conflicting_folds_fail() {
    for flags in [
        "--step",
        "--step one",
        "--step 1 --step 2",
        "--flow --flow",
        "--full --folded",
        "--unknown",
    ] {
        assert!(parse(flags).is_err(), "{flags}");
    }
}
