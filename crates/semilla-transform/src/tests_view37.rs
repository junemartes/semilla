//! The tests of the review view: each new line prints, each changed line prints under the
//! statement that changes it, and each place of a statement prints its lines.

use crate::files::Files;
use crate::mapping::Mapping;
use crate::viewfold::ViewFold;

/// Two trees: one file `src/lib.rs` (`of`), or the files of a list (`trees`).
pub(crate) struct Lib {
    old: Files,
    new: Files,
}

impl Lib {
    pub(crate) fn of(old: &str, new: &str) -> Lib {
        Lib::trees(&[("src/lib.rs", old)], &[("src/lib.rs", new)])
    }

    /// Two trees with the files of each list: the path and the text of each file.
    pub(crate) fn trees(old: &[(&str, &str)], new: &[(&str, &str)]) -> Lib {
        let files = |list: &[(&str, &str)]| Files::from_texts(list.iter().map(|(path, text)| ((*path).to_string(), (*text).to_string())).collect());
        Lib {
            old: files(old),
            new: files(new),
        }
    }

    /// The view of an accepted file with the folds of `fold`; the properties of the view lines
    /// and of the view statements hold.
    pub(crate) fn view(&self, text: &str, fold: ViewFold) -> String {
        self.verdict(text, fold).1
    }

    /// The verdict of an accepted file and its view with the folds of `fold`; the property
    /// of the view lines holds.
    pub(crate) fn verdict<'a>(&'a self, text: &'a str, fold: ViewFold) -> (crate::Verdict<'a>, String) {
        let verdict = Mapping {
            old: &self.old,
            new: &self.new,
            text,
        }
        .check();
        assert!(verdict.accepted(), "{}", verdict.report());
        let diff = verdict.view_diff().unwrap_or_default();
        let view = verdict.review_with(fold).unwrap_or_default();
        assert!(diff.complete(), "{}\n{view}", diff.text());
        (verdict, view)
    }
}

#[test]
fn the_text_of_a_statement_prints_in_full() {
    let lib = Lib::of(
        "fn a() -> u8 {\n    x()\n}\n",
        "fn a() -> u8 {\n    match y {\n        1 => 2,\n        _ => 3,\n    }\n}\n",
    );
    let view = lib.view(
        "step \"s\" {\n    replace { x() } => {\n        match y {\n            1 => 2,\n            _ => 3,\n        }\n    }\n}\n",
        ViewFold::Removed,
    );
    assert!(view.contains("_ => 3,\n") && !view.contains("{ … }"), "{view}");
}
