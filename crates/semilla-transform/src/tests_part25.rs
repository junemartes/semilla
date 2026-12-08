//! The tests of the origin of each token (each case of the definition in `README.md`, the
//! origin of a byte range, and the three properties), of an extract into a new impl block, and
//! of the statements in one gap of a function that an extract makes.

use std::collections::BTreeMap;

use crate::coarse::Checked;
use crate::files::Files;
use crate::mapping::{Mapping, Verdict};
use crate::origins::{Carrier, OriginIndex, Origins, TokenFate, TokenOrigin};

/// A check of a case, for the origin properties of each case whose result equals the new tree.
pub(crate) struct Traced<'a> {
    pub(crate) old: &'a Files,
    pub(crate) new: &'a Files,
    pub(crate) checked: &'a Checked,
}

impl Traced<'_> {
    pub(crate) fn origins_agree(&self) {
        let Some(pairs) = self.checked.pairs.as_ref() else {
            return;
        };
        let index = OriginIndex::of(pairs);
        let origins = Origins {
            pairs,
            trees: (self.old, self.new),
            index: &index,
        };
        let properties = origins.properties(&pairs.node_map());
        let holds = properties.one_answer.is_ok() && properties.two_ways.is_ok() && properties.node_images.is_ok();
        assert!(holds, "{}\n{}", properties.line(), self.checked.text);
    }
}

/// Two trees of files and an intent file that the check accepts.
struct Trees {
    old: Files,
    new: Files,
}

impl Trees {
    fn of(old: &[(&str, &str)], new: &[(&str, &str)]) -> Trees {
        let files = |list: &[(&str, &str)]| {
            Files::from_texts(
                list.iter()
                    .map(|(path, text)| ((*path).to_string(), (*text).to_string()))
                    .collect::<BTreeMap<_, _>>(),
            )
        };
        Trees {
            old: files(old),
            new: files(new),
        }
    }

    /// The bytes of the image of a fate, for a short compare.
    fn image_bytes(fate: &crate::imagemap::Fate) -> Option<(usize, usize)> {
        match fate {
            crate::imagemap::Fate::Image(node) => Some(node.bytes),
            crate::imagemap::Fate::Removed(_) | crate::imagemap::Fate::Inlined { .. } => None,
        }
    }

    fn lib(old: &str, new: &str) -> Trees {
        Trees::of(&[("src/lib.rs", old)], &[("src/lib.rs", new)])
    }

    /// The verdict of an intent file, which must be accepted with the three properties.
    fn verdict<'a>(&'a self, text: &'a str) -> Verdict<'a> {
        let verdict = Mapping {
            old: &self.old,
            new: &self.new,
            text,
        }
        .check();
        assert!(verdict.accepted(), "{}", verdict.report());
        let properties = verdict.origin_properties().expect("an accepted file has origins");
        assert!(
            properties.one_answer.is_ok() && properties.two_ways.is_ok() && properties.node_images.is_ok(),
            "{}",
            properties.line()
        );
        verdict
    }

    /// The byte of the `nth` match of `needle` in `src/lib.rs` of one tree (`true`: old).
    fn byte(&self, old: bool, needle: &str, nth: usize) -> usize {
        let files = if old { &self.old } else { &self.new };
        let text = files.text("src/lib.rs").unwrap_or_default();
        text.match_indices(needle)
            .nth(nth)
            .map(|(byte, _)| byte)
            .expect("the needle is in the text")
    }
}

#[test]
fn a_kept_token_has_its_old_place_and_a_written_token_its_statement() {
    let trees = Trees::lib("fn f() {\n    m!(a, b);\n    g();\n}\n", "fn f() {\n    m!(a, c);\n    g();\n}\n");
    let verdict = trees.verdict("in fn f { replace { b } => { c } }");
    let (_, origin) = verdict.token_origin("src/lib.rs", trees.byte(false, "c)", 0)).expect("a token");
    assert_eq!(origin, TokenOrigin::Made(1));
    let (token, origin) = verdict.token_origin("src/lib.rs", trees.byte(false, "a,", 0)).expect("a token");
    let TokenOrigin::Old {
        token: old,
        carrier,
        file_move,
    } = origin
    else {
        panic!("an old token")
    };
    assert_eq!((old.bytes, carrier, file_move), (token.bytes, Carrier::Kept, None));
    let (_, fate) = verdict.token_fate("src/lib.rs", trees.byte(true, "b)", 0)).expect("a token");
    assert_eq!(fate, TokenFate::Removed(1));
}

#[test]
fn the_range_of_a_macro_call_gives_its_one_old_range_or_its_statements() {
    let trees = Trees::lib("fn f() {\n    m!(a, b);\n    n!(x);\n}\n", "fn f() {\n    m!(a, c);\n    n!(x);\n}\n");
    let verdict = trees.verdict("in fn f { replace { b } => { c } }");
    let new = |needle: &str, len: usize| {
        let start = trees.byte(false, needle, 0);
        (start, start + len)
    };
    let changed = verdict.range_origin("src/lib.rs", new("m!(a, c)", 8)).expect("a range");
    assert_eq!((changed.old, changed.statements), (None, vec![1]));
    let kept = verdict.range_origin("src/lib.rs", new("n!(x)", 5)).expect("a range");
    let start = trees.byte(true, "n!(x)", 0);
    assert_eq!(kept.old, Some(("src/lib.rs".to_string(), (start, start + 5))));
    assert_eq!(kept.statements, Vec::<usize>::new());
}

#[test]
fn a_moved_token_names_its_move_and_a_copied_token_its_copy() {
    let trees = Trees::lib("fn a() {\n    x();\n}\n\nfn b() {}\n", "fn b() {}\n\nfn a() {\n    x();\n}\n");
    let verdict = trees.verdict("move { fn a() { … } } to after { fn b() {} }");
    let (_, origin) = verdict.token_origin("src/lib.rs", trees.byte(false, "x()", 0)).expect("a token");
    assert!(
        matches!(
            origin,
            TokenOrigin::Old {
                carrier: Carrier::Moved(1),
                ..
            }
        ),
        "{origin:?}"
    );
    let (_, fate) = verdict.token_fate("src/lib.rs", trees.byte(true, "x()", 0)).expect("a token");
    assert!(
        matches!(
            fate,
            TokenFate::New {
                carrier: Carrier::Moved(1),
                ..
            }
        ),
        "{fate:?}"
    );
    let start = trees.byte(false, "fn a", 0);
    let range = verdict.range_origin("src/lib.rs", (start, start + 19)).expect("a range");
    let old = trees.byte(true, "fn a", 0);
    assert_eq!(
        (range.old, range.statements),
        (Some(("src/lib.rs".to_string(), (old, old + 19))), vec![1])
    );
    let trees = Trees::lib(
        "fn a() {\n    v.push(2);\n}\n",
        "fn a() {\n    v.push(2);\n}\n\nfn a2() {\n    v.push(2);\n}\n",
    );
    let verdict = trees.verdict("copy fn a to a2");
    let (_, origin) = verdict.token_origin("src/lib.rs", trees.byte(false, "push", 1)).expect("a token");
    assert!(
        matches!(
            origin,
            TokenOrigin::Old {
                carrier: Carrier::Copied(1),
                ..
            }
        ),
        "{origin:?}"
    );
    let (token, fate) = verdict.token_fate("src/lib.rs", trees.byte(true, "push", 0)).expect("a token");
    assert!(
        matches!(fate, TokenFate::New { token: ref new, carrier: Carrier::Kept, .. } if new.bytes == token.bytes),
        "{fate:?}"
    );
}

#[test]
fn a_renamed_file_names_its_file_statement_and_a_new_file_its_add() {
    let trees = Trees::of(
        &[("src/a.rs", "fn f() {}\n")],
        &[("src/b.rs", "fn f() {}\n"), ("src/c.rs", "fn g() {}\n")],
    );
    let verdict = trees.verdict("file \"src/a.rs\" => \"src/b.rs\"\nadd file \"src/c.rs\"");
    let (_, origin) = verdict.token_origin("src/b.rs", 3).expect("a token");
    let TokenOrigin::Old { token, carrier, file_move } = origin else {
        panic!("an old token")
    };
    assert_eq!(
        (token.file.as_str(), token.bytes, carrier, file_move),
        ("src/a.rs", (3, 4), Carrier::Kept, Some(1))
    );
    assert_eq!(verdict.token_origin("src/c.rs", 3).map(|(_, origin)| origin), Some(TokenOrigin::Made(2)));
}

#[test]
fn a_comment_unit_and_a_repeated_hole_have_one_answer() {
    let trees = Trees::lib(
        "fn f() {\n    // Old note.\n    g(a);\n}\n",
        "fn f() {\n    // New note.\n    g(a, a);\n}\n",
    );
    let verdict = trees.verdict("comment \"Old note.\" => \"// New note.\"\nin fn f { replace { g($x) } => { g($x, $x) } }");
    let (token, origin) = verdict.token_origin("src/lib.rs", trees.byte(false, "New", 0)).expect("a unit");
    assert!(token.comment);
    assert_eq!(origin, TokenOrigin::Made(1));
    let first = verdict.token_origin("src/lib.rs", trees.byte(false, "a,", 0)).map(|(_, origin)| origin);
    assert!(matches!(first, Some(TokenOrigin::Old { carrier: Carrier::Kept, .. })), "{first:?}");
    let second = verdict.token_origin("src/lib.rs", trees.byte(false, "a)", 0)).map(|(_, origin)| origin);
    assert_eq!(second, Some(TokenOrigin::Made(2)));
}

#[test]
fn a_trailing_comma_that_the_result_keeps_has_its_old_place() {
    let trees = Trees::lib("fn f() {\n    g(1, 2,);\n    h(3);\n}\n", "fn f() {\n    g(1, 2,);\n    h(4);\n}\n");
    let verdict = trees.verdict("in fn f { replace { 3 } => { 4 } }");
    let byte = trees.byte(false, ",)", 0);
    let origin = verdict.token_origin("src/lib.rs", byte).map(|(_, origin)| origin);
    assert!(matches!(origin, Some(TokenOrigin::Old { carrier: Carrier::Kept, .. })), "{origin:?}");
}

#[test]
fn a_node_map_names_a_node_by_its_head_and_a_hole_that_takes_it_into_a_macro() {
    let trees = Trees::lib("/// Doc of a.\nfn a() {}\n\nfn b() {}\n", "fn a() {}\n\n/// Doc of a.\nfn b() {}\n");
    let verdict = trees.verdict("move { /// Doc of a.\n} to before { fn b() {} }");
    let map = verdict.node_map().expect("a map");
    let fates: Vec<String> = map
        .old
        .iter()
        .map(|(node, fate)| format!("{:?} {:?}", node.bytes, Trees::image_bytes(fate)))
        .collect();
    assert_eq!(
        fates,
        [
            "(0, 23) Some((0, 9))",
            "(21, 23) Some((7, 9))",
            "(25, 34) Some((11, 34))",
            "(32, 34) Some((32, 34))"
        ]
    );
    let trees = Trees::lib(
        "fn f() {\n    let ok = v.iter().all(|x| *x > 0);\n}\n",
        "fn f() {\n    let ok = m!(v.iter().all(|x| *x > 0));\n}\n",
    );
    let verdict = trees.verdict("in fn f { wrap { v.iter().all(|x| *x > 0) } => { m!(…) } }");
    let map = verdict.node_map().expect("a map");
    let closure = map
        .old
        .iter()
        .find(|(node, _)| node.kind == crate::imagemap::NodeKind::Closure)
        .map(|(_, fate)| fate.clone());
    assert_eq!(closure, Some(crate::imagemap::Fate::Removed(vec![1])));
}

#[test]
fn a_body_whose_function_becomes_a_closure_has_the_body_of_the_closure_as_its_image() {
    let trees = Trees::lib(
        "fn f() {\n    fn helper(x: u8) -> u8 {\n        x + 1\n    }\n    g(helper(2));\n}\n",
        "fn f() {\n    let helper = |x: u8| -> u8 {\n        x + 1\n    };\n    g(helper(2));\n}\n",
    );
    let verdict = trees.verdict("in fn f { rewrite { fn helper($p) -> u8 { $..b } } => { let helper = |$p| -> u8 { $..b }; } }");
    let map = verdict.node_map().expect("a map");
    let body = |old: bool| {
        let nodes: Vec<&crate::imagemap::Node> = if old {
            map.old.iter().map(|(node, _)| node).collect()
        } else {
            map.new.iter().map(|(node, _)| node).collect()
        };
        nodes
            .into_iter()
            .filter(|node| node.kind == crate::imagemap::NodeKind::Body)
            .min_by_key(|node| node.bytes.1 - node.bytes.0)
            .cloned()
    };
    let fate = map
        .old
        .iter()
        .find(|(node, _)| Some(node) == body(true).as_ref())
        .map(|(_, fate)| fate.clone());
    assert_eq!(fate, body(false).map(crate::imagemap::Fate::Image));
}

const IMPL_OLD: &str = "struct App;\n\nimpl App {\n    fn a(&self) {}\n}\n\nimpl T {\n    fn check(&self, app: &App) -> u8 {\n        let x = 1;\n        x + 1\n    }\n}\n\nstruct S;\n\nimpl App {\n    fn b(&self) {}\n}\n";
const IMPL_NEW: &str = "struct App;\n\nimpl App {\n    fn a(&self) {}\n}\n\nimpl T {\n    fn check(&self, app: &App) -> u8 {\n        app.f()\n    }\n}\n\nimpl App {\n    fn f(&self) -> u8 {\n        let x = 1;\n        x + 1\n    }\n}\n\nstruct S;\n\nimpl App {\n    fn b(&self) {}\n}\n";

/// An extract into a new impl block that holds only the new function, beside other blocks of
/// the type: the extract makes the block at the place of its anchor, or at its place in the
/// new tree; `add impl { App }` names the one new block.
#[test]
fn an_extract_makes_a_new_impl_block_beside_other_blocks_of_its_type() {
    let case = |intent| crate::tests::Case {
        old: IMPL_OLD,
        new: IMPL_NEW,
        intent,
    };
    case("move { let x = 1; x + 1 } => { app.f() } to fn f in impl { App } after { impl T … }").equal();
    case("move { let x = 1; x + 1 } => { app.f() } to fn f in impl { App }").equal();
    case("add impl { App } after { impl T … }\nmove { let x = 1; x + 1 } => { app.f() } to fn f in impl { App }").equal();
    // Control: a wrong anchor gives a wrong place.
    case("move { let x = 1; x + 1 } => { app.f() } to fn f in impl { App } after { struct S; }")
        .not_equal("the result has it between `struct S` and `impl App`; the new tree has it between `impl T` and `struct S`");
    // Control: a block that holds an old function too is no new block.
    let new = IMPL_NEW.replace("impl App {\n    fn f(", "impl App {\n    fn g(&self) {}\n\n    fn f(");
    let new: &'static str = Box::leak(new.into_boxed_str());
    crate::tests::Case {
        old: IMPL_OLD,
        new,
        intent: "move { let x = 1; x + 1 } => { app.f() } to fn f in impl { App } after { impl T … }",
    }
    .not_equal("FALSE");
}

/// An `add` inside an extract and a moved run of the same function go into one gap: the place
/// of each one in the new tree orders them, also when an inner statement changes the run.
#[test]
fn an_add_in_an_extracted_function_and_a_moved_run_share_one_gap() {
    let old = "struct App;\n\nimpl App {\n    fn a(&self) -> u8 {\n        let x = 1;\n        let w = 3;\n        let y = 2;\n        y + x + w\n    }\n}\n";
    let new = "struct App;\n\nimpl App {\n    fn a(&self) -> u8 {\n        self.f()\n    }\n\n    fn f(&self) -> u8 {\n        let x = 1;\n        let w = 3;\n        let t = 0;\n        let y = 2;\n        y + x + w + t\n    }\n}\n";
    let extract = "move { let y = 2; y + x + w } => { self.f() } to fn f after { fn a … } {\n    replace { y + x + w } => { y + x + w + t }\n    add { let t = 0; }\n}\n";
    let intent: &'static str = Box::leak(format!("{extract}move {{ let x = 1; let w = 3; }} to before {{ let y = 2; }}").into_boxed_str());
    crate::tests::Case { old, new, intent }.equal();
    let changed: &'static str = Box::leak(new.replace("let w = 3;", "let w = 4;").into_boxed_str());
    let intent: &'static str =
        Box::leak(format!("{extract}move {{ let x = 1; let w = 3; }} to before {{ let y = 2; }} {{ replace {{ 3 }} => {{ 4 }} }}").into_boxed_str());
    crate::tests::Case { old, new: changed, intent }.equal();
}

#[test]
fn each_removed_member_of_a_group_names_its_own_statements() {
    let trees = Trees::lib(
        "fn a() {\n    x();\n}\nfn b() {\n    emit(y());\n}\n",
        "fn a() {\n    xx();\n    let z = y();\n}\n",
    );
    let verdict = trees.verdict("replace { fn a() { $s; } fn b() { emit($e); } } => { fn a() { $s; let z = $e; } }\nin fn a { rename x => xx }\n");
    let map = verdict.node_map().expect("a node map");
    let (_, fate) = map
        .old
        .iter()
        .find(|(node, _)| node.kind == crate::NodeKind::Fn && node.lines.0 == 4)
        .expect("the second function");
    assert_eq!(*fate, crate::Fate::Removed(vec![1]));
}
