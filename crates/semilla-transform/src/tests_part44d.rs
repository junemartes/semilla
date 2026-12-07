//! The tests of the separators in the review data: a `,` that goes or comes with a list element
//! is a part of that element for the kind of a change (a removed, an added, or a moved node).

use crate::files::Files;
use crate::mapping::Mapping;

/// Two trees with one file `src/lib.rs`.
struct Trees {
    old: Files,
    new: Files,
}

impl Trees {
    fn of(old: &str, new: &str) -> Trees {
        let files = |text: &str| Files::from_texts([("src/lib.rs".to_string(), text.to_string())].into_iter().collect());
        Trees {
            old: files(old),
            new: files(new),
        }
    }
}

/// The property of a pair "moved" leaves out a trailing `,`: the `,` at the end of the arms of
/// a match that a `wrap` holds in its `…` is the image of the old `,`, and the compare does not
/// count it, so it is no kept token of the moved match.
#[test]
fn a_moved_pair_with_a_kept_trailing_comma_agrees_with_the_origins() {
    let old = "fn f(x: u8) {\n    match x {\n        0 => a(),\n        _ => b(),\n    }\n}\n";
    let new = "fn f(x: u8) {\n    if c {\n        match x {\n            0 => a(),\n            _ => b(),\n        }\n    }\n}\n";
    let trees = Trees::of(old, new);
    let verdict = Mapping {
        old: &trees.old,
        new: &trees.new,
        text: "wrap { match x { … } } => { if c { … } }\n",
    }
    .check();
    assert!(verdict.accepted(), "{}", verdict.report());
    let properties = verdict.origin_properties().expect("an accepted file has origins");
    assert!(properties.node_images.is_ok(), "{}", properties.line());
}
