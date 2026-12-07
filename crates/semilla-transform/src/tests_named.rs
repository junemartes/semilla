//! The property of the pairs of an accepted file: each pair that is not kept names a
//! statement. The harnesses of the tests (`Case`, `Tree`) check it on each accepted case.

use crate::coarse::Checked;
use crate::pairs::Kind;

/// The result of a check, for the property.
pub(crate) struct Named<'a> {
    pub(crate) checked: &'a Checked,
}

impl Named<'_> {
    /// Panics when a pair of an accepted file is not kept and names no statement.
    pub(crate) fn each_pair_names_a_statement(&self) {
        self.images_one_to_one();
        let Some(pairs) = self.checked.pairs.as_ref().filter(|_| self.checked.accepted) else {
            return;
        };
        let lone = pairs.records.iter().find(|record| record.kind != Kind::Kept && record.stmts.is_empty());
        assert!(lone.is_none(), "a pair names no statement: {lone:?}\n{}", self.checked.text);
    }

    /// The image map of a file whose result equals the new tree is one to one.
    pub(crate) fn images_one_to_one(&self) {
        if let Some(pairs) = &self.checked.pairs {
            let property = pairs.node_map().one_to_one();
            assert!(property.is_ok(), "{property:?}\n{}", self.checked.text);
        }
    }
}

const OLD: &str = "fn c() {\n    // old text\n    k();\n}\n\nfn a() {\n    h(1);\n    g(2);\n}\n\nimpl P {\n    fn t(&self) -> u8 {\n        let out = 0;\n        self.flush(out);\n        out\n    }\n}\n";
const NEW: &str = "fn c() {\n    // new text\n    k();\n}\n\nfn a() {\n    g(2);\n    h(1);\n}\n\nimpl P {\n    fn t(&self) -> u8 {\n        Q::t()\n    }\n}\n\nstruct Q;\n\nimpl Q {\n    fn t() -> u8 {\n        let out = 0;\n        Q::flush(out);\n        out\n    }\n}\n";
const INTENT: &str = "comment \"old\" => \"// new text\"\nin fn a { replace { $a:stmt $b:stmt } => { $b $a } }\nadd { struct Q; }\nadd impl { Q }\nmove { let out … out } => { Q::t() } to fn t in impl { Q } { rewrite { self.flush } => { Q::flush } }";

#[test]
fn a_swap_by_holes_a_moved_statement_with_a_new_first_token_and_a_new_comment_name_their_statements() {
    let tree = crate::tests_map::Tree {
        old: &[("src/lib.rs", OLD)],
        new: &[("src/lib.rs", NEW)],
        intent: INTENT,
    };
    tree.equal();
    let text = tree.pairs();
    for line in [
        "changed (in parts) src/lib.rs:1-4 fn c -> src/lib.rs:1-4 fn c by 1",
        "changed (in parts) src/lib.rs:6-9 fn a -> src/lib.rs:6-9 fn a by 2",
        "moved and changed src/lib.rs:14 impl P > fn t > stmt `self.flush(out) …` -> src/lib.rs:22 impl Q > fn t > stmt `Q::flush(out …` by 5,6",
        "added - -> src/lib.rs:20-24 impl Q > fn t by 4,5,6",
    ] {
        assert!(text.contains(line), "`{line}` is not in:\n{text}");
    }
    assert!(!text.lines().any(|line| line.trim_start().starts_with("removed")), "{text}");
}

/// The two trees, the intent file, and the check on each file, for the property of the
/// files that a check reads.
pub(crate) struct Narrowed<'a> {
    pub(crate) old: &'a crate::files::Files,
    pub(crate) new: &'a crate::files::Files,
    pub(crate) text: &'a str,
    pub(crate) checked: &'a Checked,
}

impl Narrowed<'_> {
    /// Panics when the check of only the files that it reads gives a different text than the
    /// check of each file.
    pub(crate) fn same_result(&self) {
        let (old, new) = crate::narrow::Narrow {
            old: self.old,
            new: self.new,
            text: self.text,
        }
        .files();
        let narrow = crate::coarse::Checker {
            old: &old,
            new: &new,
            text: self.text,
        }
        .run();
        assert_eq!(
            narrow.text, self.checked.text,
            "the check of the files that it reads differs for:\n{}",
            self.text
        );
    }
}

const SITE_A: &str = "fn a() {\n    g(1);\n}\n";
const SITE_B: &str = "fn b() {\n    g(1);\n    h(1);\n}\n";
const SITE_C: &str = "fn c() {\n    k(1);\n}\n";

/// A site in a file that is equal in the two trees: the check reads that file, so the file
/// differs and the answer names it. A file with no site is not read and changes nothing.
#[test]
fn a_site_in_an_equal_file_makes_that_file_differ() {
    let tree = |intent| crate::tests_map::Tree {
        old: &[("src/a.rs", SITE_A), ("src/b.rs", SITE_B), ("src/c.rs", SITE_C)],
        new: &[("src/a.rs", "fn a() {\n    g(2);\n}\n"), ("src/b.rs", SITE_B), ("src/c.rs", SITE_C)],
        intent,
    };
    tree("rewrite { g(1) } => { g(2) }").not_equal("file \"src/b.rs\" DIFFERS");
    tree("rewrite { g(1) } => { g(2) } except in fn b").equal();
    tree("file \"src/a.rs\" { rewrite { g(1) } => { g(2) } }").equal();
    tree("in fn a { rewrite { $f(1) } => { $f(2) } }").equal();
    tree("rewrite { $f(1) } => { $f(2) }").not_equal("file \"src/b.rs\" DIFFERS");
}

/// The two trees, the intent file, and the check, for the property of the review view.
pub(crate) struct Viewed<'a> {
    pub(crate) old: &'a crate::files::Files,
    pub(crate) new: &'a crate::files::Files,
    pub(crate) text: &'a str,
    pub(crate) checked: &'a Checked,
}

impl Viewed<'_> {
    /// Panics when the review view of an accepted file does not print each changed line of
    /// its pairs exactly one time (see `viewcover.rs`).
    pub(crate) fn each_changed_line_prints(&self) {
        let Some(pairs) = self.checked.pairs.as_ref().filter(|_| self.checked.accepted) else {
            return;
        };
        let review = crate::review::Review {
            pairs,
            entries: &self.checked.entries,
            text: self.text,
            old: self.old,
            new: self.new,
            warnings: &[],
        };
        let input = crate::viewdiff::DiffInput::new((self.old, self.new), (&pairs.map.old, &pairs.map.new));
        let diff = input.check(&review.data(crate::ViewFold::default()));
        assert!(diff.complete(), "{}\n{}", diff.text(), review.text());
    }
}
