//! The tests of part 43: a true statement changes each site of its pattern, and the view of a
//! line with more than one statement.

use crate::files::Files;
use crate::mapping::Mapping;

/// Two trees with one file `src/lib.rs`.
pub(crate) struct Pair {
    old: Files,
    new: Files,
}

impl Pair {
    pub(crate) fn of(old: &str, new: &str) -> Pair {
        let files = |text: &str| Files::from_texts([("src/lib.rs".to_string(), text.to_string())].into_iter().collect());
        Pair {
            old: files(old),
            new: files(new),
        }
    }

    /// The counts of the full map of an accepted file.
    pub(crate) fn map(&self, text: &str) -> Option<crate::MapCount> {
        Mapping {
            old: &self.old,
            new: &self.new,
            text,
        }
        .check()
        .map_count()
    }

    /// True when the file is accepted, and the report of the check.
    pub(crate) fn check(&self, text: &str) -> (bool, String) {
        let verdict = Mapping {
            old: &self.old,
            new: &self.new,
            text,
        }
        .check();
        (verdict.accepted(), verdict.report().to_string())
    }

    /// True when the file is accepted, and the report of the check with the converted forms of
    /// `refine`.
    pub(crate) fn check_forms(&self, text: &str) -> (bool, String) {
        let verdict = Mapping {
            old: &self.old,
            new: &self.new,
            text,
        }
        .check_forms();
        (verdict.accepted(), verdict.report().to_string())
    }

    /// The result text of `src/lib.rs`, or the old text when the result does not change it.
    pub(crate) fn result(&self, text: &str) -> String {
        let mapping = Mapping {
            old: &self.old,
            new: &self.new,
            text,
        };
        let old = self.old.texts.get("src/lib.rs").cloned().unwrap_or_default();
        mapping.result().remove("src/lib.rs").unwrap_or(old)
    }

    /// A file with one function whose body has one `let` of the expression `expr`.
    pub(crate) fn body(expr: &str) -> String {
        format!("fn a() {{\n    let x = {expr};\n}}\n")
    }

    /// A text with no white space: the tokens of a result in a form that a test can read.
    pub(crate) fn tight(text: &str) -> String {
        text.split_whitespace().collect()
    }
}

/// A `rewrite` inside a `copy` changes the site in the input of `assert!` too: there a hole
/// binds a node of the parse of the macro element (`&e()`), as it binds a node outside a
/// macro input.
#[test]
fn a_rewrite_changes_the_site_in_a_macro_input() {
    let old = "fn a() {\n    let x = m::render(&d(), false);\n    assert!(!m::render(&e(), false).contains(\"x\"));\n}\n";
    let new = format!("{old}\nfn b() {{\n    let x = m::show(&d());\n    assert!(!m::show(&e()).contains(\"x\"));\n}}\n");
    let pair = Pair::of(old, &new);
    let (accepted, report) = pair.check("copy fn a to b {\n    rewrite { m::render($d, false) } => { m::show($d) }\n}\n");
    assert!(accepted, "{report}");
    assert!(report.contains("rewrite: true at \"src/lib.rs\" lines 2, 3"), "{report}");
}

/// The control of the macro input: a hole there binds one node, so `f($a)` fits no call
/// `f(a, b)` in a macro input, as it fits none outside.
#[test]
fn a_hole_in_a_macro_input_binds_one_node() {
    let old = "fn a() {\n    let v = vec![f(1, 2), f(&x.y())];\n}\n";
    let new = "fn a() {\n    let v = vec![f(1, 2), h(&x.y())];\n}\n";
    let pair = Pair::of(old, new);
    let (accepted, report) = pair.check("rewrite { f($a) } => { h($a) }\n");
    assert!(accepted, "{report}");
    assert!(report.contains("rewrite: true at \"src/lib.rs\" line 2\n"), "{report}");
}

/// The second control of the macro input: a hole binds a node with the precedence of Rust, so
/// `h($a.b)` fits no `h(x + y.b)` in a macro input: `x + y` is no node there.
#[test]
fn a_hole_in_a_macro_input_binds_a_node_with_the_precedence_of_rust() {
    let old = "fn a() {\n    assert!(h(x + y.b));\n    let v = h((x + y).b);\n}\n";
    let new = "fn a() {\n    assert!(h(x + y.b));\n    let v = k((x + y).b);\n}\n";
    let pair = Pair::of(old, new);
    let (accepted, report) = pair.check("rewrite { h($a.b) } => { k($a.b) }\n");
    assert!(accepted, "{report}");
    assert!(report.contains("rewrite: true at \"src/lib.rs\" line 3\n"), "{report}");
}

/// A site in the code of a hole of a different site is a site: `rewrite { f($a) } => { g($a) }`
/// changes both calls of `f(f(1))`, also in a macro input.
#[test]
fn a_rewrite_changes_a_site_inside_a_hole_of_a_different_site() {
    let old = "fn a() {\n    let x = f(f(1));\n    let v = vec![f(g(1)), f(f(2))];\n}\n";
    let new = "fn a() {\n    let x = h(h(1));\n    let v = vec![h(g(1)), h(h(2))];\n}\n";
    let pair = Pair::of(old, new);
    let (accepted, report) = pair.check("rewrite { f($a) } => { h($a) }\n");
    assert!(accepted, "{report}");
    assert!(report.contains("lines 2, 2, 3, 3, 3"), "{report}");
}

/// The control of the nested sites: a statement for one site that fits a site inside a hole
/// of its other site fits two sites, and the message names both.
#[test]
fn a_replace_with_a_site_inside_its_hole_fits_two_sites() {
    let old = "fn a() {\n    let x = f(f(1));\n}\n";
    let new = "fn a() {\n    let x = h(f(1));\n}\n";
    let pair = Pair::of(old, new);
    let (accepted, report) = pair.check("replace { f($a) } => { h($a) }\n");
    assert!(!accepted, "{report}");
    assert!(report.contains("fits 2 sites"), "{report}");
    let (accepted, report) = pair.check("replace { f(f($a)) } => { h(f($a)) }\n");
    assert!(accepted, "{report}");
}

/// A struct expression `T { a: 1, view: Vec::new(), }`.
const RECORD: &str = "fn a() -> T {\n    T {\n        a: 1,\n        view: Vec::new(),\n    }\n}\n";

/// A `replace` of the last field of a struct expression by the base of the struct takes the
/// `,` after the field away: the grammar takes no `,` after the base.
#[test]
fn a_field_that_becomes_the_base_of_a_struct_takes_its_comma_away() {
    let pair = Pair::of(RECORD, &RECORD.replace("view: Vec::new(),", "..T::default()"));
    let (accepted, report) = pair.check("replace { view: Vec::new() } => { ..T::default() }\n");
    assert!(accepted, "{report}");
}

/// The control: a field of a struct expression that stays a field keeps its `,`.
#[test]
fn a_field_that_stays_a_field_keeps_its_comma() {
    let pair = Pair::of(RECORD, &RECORD.replace("view: Vec::new(),", "view: vec![],"));
    let intent = "replace { view: Vec::new() } => { view: vec![] }\n";
    let (accepted, report) = pair.check(intent);
    assert!(accepted, "{report}");
    assert!(Pair::tight(&pair.result(intent)).contains("view:vec![],}"), "{}", pair.result(intent));
}

/// A `//!` list whose second item has a line with an indent of three spaces.
const LIST: &str = "//! Intro:\n//! - one\n//!   that is x.\n//! - two\n\nfn a() {}\n";

/// A line of a `text` after a line break is the comment line as written, on both sides: a
/// line with its marker keeps its spaces (`//! - y`, not the three spaces of the old line),
/// and a FROM line with its marker fits only an old line with those spaces.
#[test]
fn a_line_of_a_text_with_its_marker_is_the_comment_line_as_written() {
    let pair = Pair::of(LIST, &LIST.replace("x.\n", "x.\n//! - y\n"));
    for text in [
        "text \"that is x.\\n\" => \"that is x.\\n//! - y\\n\"\n",
        "text \"that is x.\\n- two\" => \"that is x.\\n//! - y\\n//! - two\"\n",
        "text \"that is x.\\n//! - two\" => \"that is x.\\n//! - y\\n- two\"\n",
    ] {
        // The `text` writes a whole new doc line, so it is coarse; the result is the new tree.
        let (_, report) = pair.check(text);
        assert!(report.contains(" 0 false") && report.contains(" 0 files differ"), "{text}\n{report}");
    }
    let (accepted, report) = pair.check("text \"x.\\n//!  - two\" => \"x.\\n//! - y\\n- two\"\n");
    assert!(!accepted && report.contains("holds the text"), "{report}");
}

/// The control: a line with no marker gets the marker and the spaces of the old line.
#[test]
fn a_line_of_a_text_with_no_marker_takes_the_marker_and_the_spaces_of_the_old_line() {
    let pair = Pair::of(LIST, &LIST.replace("x.\n", "x.\n//!   y\n"));
    let (_, report) = pair.check("text \"x.\\n\" => \"x.\\ny\\n\"\n");
    assert!(report.contains(" 0 false") && report.contains(" 0 files differ"), "{report}");
}

/// Two calls with a longer path and one with the short path.
const PATHS: &str = "fn a() {\n    let x = f::F::split(b);\n}\n\nfn c() {\n    let y = g::F::split(b);\n}\n\nfn d() {\n    let z = F::split(b);\n}\n";

/// A path of a pattern fits only a whole path: when no site fits, the message names each
/// site where the pattern fits the end of a longer path, with its full path.
#[test]
fn a_pattern_with_a_short_path_names_the_sites_with_a_longer_path() {
    let old = &PATHS[..PATHS.find("fn d").unwrap_or_default()];
    let pair = Pair::of(old, &old.replace("F::split", "F::divide"));
    let (accepted, report) = pair.check("rewrite { F::split(b) } => { F::divide(b) }\n");
    assert!(!accepted, "{report}");
    assert!(
        report.contains("longer path at `f::F::split(b)` (\"src/lib.rs\" line 2), `g::F::split(b)` (\"src/lib.rs\" line 6)"),
        "{report}"
    );
    // A hole for the path fits each site.
    let (accepted, report) = pair.check("rewrite { $p::split(b) } => { $p::divide(b) }\n");
    assert!(accepted, "{report}");
}

/// The control: a pattern whose path is whole at its site is true, with no such message.
#[test]
fn a_pattern_with_a_whole_path_fits_its_site() {
    let pair = Pair::of(PATHS, &PATHS.replace("    let z = F::split", "    let z = F::divide"));
    let (accepted, report) = pair.check("rewrite { F::split(b) } => { F::divide(b) }\n");
    assert!(accepted && !report.contains("longer path"), "{report}");
}

/// A renamed function whose docs, comment, parameters, and body change.
const TAX_OLD: &str = "/// Gives the price.\npub fn price(x: u32) -> u32 { x }\n/// Gives the old tax.\n// It is 10 percent.\npub fn old_tax(x: u32) -> u32 { x / 10 }\n";
const TAX_NEW: &str = "/// Gives the price.\npub fn price(x: u32) -> u32 { x }\n/// Gives the new tax.\n// It is 20 percent.\npub fn new_tax(x: u32, y: u32) -> u32 { x / 5 + y }\n";

/// A line that a `rename`, an `add`, and a `replace` change prints under the `rename`, the
/// first statement that changes a token of it, with the marks of the three; the other two
/// print it too, each with the marks of its own tokens.
#[test]
fn a_line_of_several_statements_prints_under_the_first_one_that_changes_a_token_of_it() {
    let lib = crate::tests_view37::Lib::of(TAX_OLD, TAX_NEW);
    let intent = "rename fn old_tax => new_tax\ntext \"old tax\" => \"new tax\"\ncomment \"It is 10 percent.\" => \"// It is 20 percent.\"\nin fn old_tax {\n    add { y: u32 }\n    replace { x / 10 } => { x / 5 + y }\n}\n";
    let view = lib.view(intent, crate::viewfold::ViewFold::Removed);
    assert!(view.contains("[1] rename fn old_tax => new_tax\n    src/lib.rs:3-5"), "{view}");
    assert!(view.contains("+    5 [1][4][5]  pub fn «new_tax»"), "{view}");
    assert!(
        view.contains("[4] add { y: u32 }\n      src/lib.rs:5\n      +    5 [1][4][5]  pub fn new_tax(x: u32«, y: u32»)"),
        "{view}"
    );
    assert!(!view.contains("no own lines"), "{view}");
}

/// The controls: a `rename` alone prints its lines, and a `rename` whose name token no line
/// of the view changes (a statement that changes no line of code) can print "no own lines".
#[test]
fn a_rename_alone_prints_its_lines() {
    let lib = crate::tests_view37::Lib::of(TAX_OLD, &TAX_OLD.replace("old_tax", "new_tax"));
    let view = lib.view("rename fn old_tax => new_tax\n", crate::viewfold::ViewFold::Removed);
    assert!(view.contains("+    5  pub fn «new_tax»(x: u32) -> u32 { x / 10 }"), "{view}");
    let old = [("src/lib.rs", "fn a() {}\n"), ("docs/a.md", "x\n")];
    let lib = crate::tests_view37::Lib::trees(&old, &[("src/lib.rs", "fn a() {}\n"), ("docs/b.md", "x\n")]);
    let view = lib.view("file \"docs/a.md\" => \"docs/b.md\"\n", crate::viewfold::ViewFold::Removed);
    assert!(view.contains("no own lines"), "{view}");
}

/// The print of one statement and of one block of the review data is the run of the text of
/// the view that the statement and the block have, with the escapes of the view; the indent
/// of a statement is the place of the second line of its head.
#[test]
fn a_statement_and_a_block_of_the_review_data_print_alone() {
    let lib = crate::tests_view37::Lib::of(TAX_OLD, &TAX_NEW.replace("new tax", "new\u{1b} tax"));
    let intent = "step \"A\" {\n    rename fn old_tax => new_tax\n    text \"old tax\" => \"new\\u{1b} tax\"\n    comment \"It is 10 percent.\" => \"// It is 20 percent.\"\n    in fn old_tax {\n        add { y: u32 }\n        replace { x / 10 } => { x / 5 + y }\n    }\n}\n";
    let (verdict, _) = lib.verdict(intent, crate::viewfold::ViewFold::Removed);
    let data = verdict.review_data(crate::viewfold::ViewFold::Removed).unwrap_or_default();
    let text = verdict.review_with(crate::viewfold::ViewFold::Removed).unwrap_or_default();
    assert_eq!(text, crate::view_escape(&data.text()));
    let body: String = data.steps[0].statements.iter().map(crate::ReviewStatement::print).collect();
    assert!(text.ends_with(&body), "{text}\n---\n{body}");
    let statement = &data.steps[0].statements[1];
    assert!(statement.print().contains("new\\u{1b} tax"), "{}", statement.print());
    let blocks: String = statement.blocks.iter().map(crate::ReviewBlock::print).collect();
    assert!(statement.print().ends_with(&blocks), "{blocks}");
    let inner = &data.steps[0].statements[3];
    assert_eq!((inner.number, inner.depth, inner.indent()), (4, 2, 4 + "[4] ".len()));
    assert_eq!(verdict.notes_head(), verdict.notes_text().lines().next().unwrap_or_default());
}

/// The statements of a moved pair name the `move` that carries its code, also when a later
/// `rename` changes its name (`move { fn a … } to file "src/b.rs"`); the control: a pair that only the `rename` changes names only it.
#[test]
fn the_statements_of_a_moved_pair_name_the_move() {
    let old = [("src/lib.rs", "mod b;\n\nfn a() -> u8 {\n    1\n}\n"), ("src/b.rs", "fn z() {}\n")];
    let new = [("src/lib.rs", "mod b;\n"), ("src/b.rs", "fn z() {}\n\nfn c() -> u8 {\n    1\n}\n")];
    let lib = crate::tests_view37::Lib::trees(&old, &new);
    let (verdict, _) = lib.verdict(
        "move { fn a … } to file \"src/b.rs\"\nrename fn a => c\n",
        crate::viewfold::ViewFold::Removed,
    );
    let pairs = verdict.pairs().unwrap_or_default();
    let moved = pairs
        .iter()
        .find(|pair| pair.kind == crate::PairKind::Moved)
        .map(|pair| pair.statements.iter().map(|s| s.number).collect::<Vec<_>>());
    assert_eq!(moved, Some(vec![1, 2]), "{pairs:?}");
    let lib = crate::tests_view37::Lib::of("fn a() -> u8 {\n    1\n}\n", "fn c() -> u8 {\n    1\n}\n");
    let (verdict, _) = lib.verdict("rename fn a => c\n", crate::viewfold::ViewFold::Removed);
    let pairs = verdict.pairs().unwrap_or_default();
    assert!(pairs.iter().all(|pair| pair.statements.iter().all(|s| s.number == 1)), "{pairs:?}");
}
