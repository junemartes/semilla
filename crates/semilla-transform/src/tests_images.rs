//! The tests of the mapping as data: the partner of a node at a different depth, the image
//! map, the statements, and the lines of a pair.

use crate::tests_mapping::Trees;
use crate::{Fate, LineKind, NodeKind, Origin, Pair, PairKind, Verdict};

const FLAT: &str = "pub struct Tool {\n    pub n: u32,\n}\n\nimpl Tool {\n    pub fn b(&self) -> u32 {\n        self.n.wrapping_add(1)\n    }\n}\n";
const NESTED: &str = "pub struct Tool {\n    pub n: u32,\n}\n\nmod ops {\n    impl super::Tool {\n        pub fn b(&self) -> u32 {\n            self.n.wrapping_add(2)\n        }\n    }\n}\n";

/// The pairs of a file whose result equals the new tree.
struct Pairs {
    list: Vec<Pair>,
}

impl Pairs {
    fn of(verdict: &Verdict) -> Pairs {
        assert!(verdict.accepted(), "{}", verdict.report());
        Pairs {
            list: verdict.pairs().unwrap_or_default(),
        }
    }

    /// The pair whose old side and new side end with the labels.
    fn find(&self, old: &str, new: &str) -> Option<&Pair> {
        let ends = |places: &[crate::Place], label: &str| places.first().is_some_and(|place| place.path.ends_with(label));
        self.list.iter().find(|pair| ends(&pair.old, old) && ends(&pair.new, new))
    }

    /// The method `b` is one pair with itself, moved and changed (its chain of parent items
    /// changes), and its changed statement is one pair line for line; its old side is never
    /// paired with the impl.
    fn method_is_one_pair(&self, (old_line, new_line): (usize, usize)) {
        let method = self.find("fn b", "fn b");
        assert!(method.is_some_and(|pair| pair.kind == PairKind::Moved && pair.changed), "{:?}", self.list);
        let literal = self.find("expr `self.n.wrapping_add( …`", "expr `self.n.wrapping_add( …`");
        assert!(
            literal.is_some_and(|pair| (pair.old[0].lines.0, pair.new[0].lines.0) == (old_line, new_line)),
            "{:?}",
            self.list
        );
        assert!(self.find("fn b", "impl super::Tool").is_none() && self.find("impl super::Tool > fn b", "impl Tool").is_none());
    }
}

#[test]
fn a_wrap_with_inner_statements_pairs_each_inner_node_with_its_image() {
    let trees = Trees::of(FLAT, NESTED);
    let text =
        "wrap { impl Tool … } => { mod ops { … } }\nin impl { Tool } {\n    replace { Tool } => { super::Tool }\n    replace { 1 } => { 2 }\n}\n";
    let verdict = trees.mapping(text).check();
    let pairs = Pairs::of(&verdict);
    pairs.method_is_one_pair((7, 8));
    let impls = pairs.find("impl Tool", "impl super::Tool");
    assert!(impls.is_some_and(|pair| pair.kind == PairKind::Moved && pair.changed), "{:?}", pairs.list);
}

#[test]
fn code_that_leaves_its_block_with_a_change_pairs_each_node_with_its_image() {
    let trees = Trees::of(NESTED, FLAT);
    let text = "rewrite { mod ops { $..b } } => { $..b }\nreplace { super::Tool } => { Tool }\nreplace { 2 } => { 1 }\n";
    Pairs::of(&trees.mapping(text).check()).method_is_one_pair((8, 7));
}

#[test]
fn a_move_into_a_new_module_pairs_each_node_with_its_image() {
    let trees = Trees::of(FLAT, NESTED);
    let text = "add mod ops\nmove { impl Tool … } to mod ops {\n    replace { Tool } => { super::Tool }\n    replace { 1 } => { 2 }\n}\n";
    Pairs::of(&trees.mapping(text).check()).method_is_one_pair((7, 8));
}

#[test]
fn a_head_that_a_statement_writes_again_keeps_its_pair_at_its_depth() {
    let old = "fn f(o: Option<u8>) -> u8 {\n    let n = match o.map(g) { Some(v) => v, None => 0 };\n    n\n}\n";
    let new = "fn f(o: Option<u8>) -> u8 {\n    let n = { let r = o.map(g); r.unwrap_or(0) };\n    n\n}\n";
    let text = "replace { let n = match $e { Some(v) => v, None => 0 }; } => { let n = { let r = $e; r.unwrap_or(0) }; }";
    let trees = Trees::of(old, new);
    let pairs = Pairs::of(&trees.mapping(text).check());
    let outer = pairs.find("stmt `let n = match o. …`", "stmt `let n = { let r …`");
    assert!(outer.is_some_and(|pair| pair.kind == PairKind::Changed), "{:?}", pairs.list);
    // Negative: the old statement is no pair with the inner statement.
    assert!(
        pairs.find("stmt `let n = match o. …`", "stmt `let r = o.map …`").is_none(),
        "{:?}",
        pairs.list
    );
}

#[test]
fn the_image_map_gives_each_body_its_image_and_names_each_statement() {
    let trees = Trees::of(FLAT, NESTED);
    let text =
        "wrap { impl Tool … } => { mod ops { … } }\nin impl { Tool } {\n    replace { Tool } => { super::Tool }\n    replace { 1 } => { 2 }\n}\n";
    let verdict = trees.mapping(text).check();
    let map = verdict.node_map().cloned().unwrap_or_default();
    assert_eq!(map.one_to_one(), Ok(()));
    let body = map.old.iter().find(|(node, _)| node.kind == NodeKind::Body);
    let Some((old_body, Fate::Image(new_body))) = body else {
        panic!("no body with an image: {map:?}");
    };
    assert_eq!((old_body.lines, new_body.lines), ((6, 8), (7, 9)));
    assert_eq!(
        &NESTED[new_body.bytes.0..new_body.bytes.1],
        "{\n            self.n.wrapping_add(2)\n        }"
    );
    assert_eq!(verdict.origin(new_body), Some(Origin::Image(old_body.clone())));
    // The new module is added by the wrap.
    let module = map.new.iter().find(|(node, _)| node.kind == NodeKind::Module);
    assert!(module.is_some_and(|(_, origin)| *origin == Origin::Added(vec![1])), "{map:?}");
}

#[test]
fn the_image_map_names_a_removed_node_and_the_source_of_a_copy() {
    let old = "fn keep() -> u8 {\n    1\n}\n\nfn gone() -> u8 {\n    2\n}\n";
    let new = "fn keep() -> u8 {\n    1\n}\n\nfn keep_two() -> u8 {\n    1\n}\n";
    let trees = Trees::of(old, new);
    let verdict = trees.mapping("remove fn gone\ncopy fn keep to keep_two").check();
    let map = verdict.node_map().cloned().unwrap_or_default();
    assert_eq!(map.one_to_one(), Ok(()));
    let gone = map.old.iter().find(|(node, _)| node.kind == NodeKind::Fn && node.lines.0 == 5);
    assert!(gone.is_some_and(|(_, fate)| *fate == Fate::Removed(vec![1])), "{map:?}");
    let copy = map.new.iter().find(|(node, _)| node.kind == NodeKind::Fn && node.lines.0 == 5);
    let Some((_, Origin::Copy { source, statement })) = copy else {
        panic!("no copy: {map:?}");
    };
    assert_eq!((source.lines.0, *statement), (1, 2));
    // The kept function is its own image.
    let keep = map.old.iter().find(|(node, _)| node.kind == NodeKind::Fn && node.lines.0 == 1);
    assert!(keep.is_some_and(|(node, fate)| *fate == Fate::Image(node.clone())), "{map:?}");
}

/// The number, the kind, the step, the scopes, the outer statement, and the line.
type Row<'a> = (usize, &'a str, &'a str, Vec<String>, Option<usize>, usize);

#[test]
fn the_statements_are_data_with_their_scopes_and_the_statement_that_holds_them() {
    let trees = Trees::of(FLAT, NESTED);
    let text = "step \"Nest.\" {\n    wrap { impl Tool … } => { mod ops { … } }\n    file \"src/lib.rs\" {\n        in impl { Tool } {\n            replace { Tool } => { super::Tool }\n            replace { 1 } => { 2 }\n        }\n    }\n}\n";
    let statements = trees.mapping(text).check().statements();
    let found: Vec<Row> = statements
        .iter()
        .map(|s| (s.number, s.kind.as_str(), s.step.as_str(), s.scopes.clone(), s.outer, s.line))
        .collect();
    let scopes = vec!["file \"src/lib.rs\"".to_string(), "impl { Tool }".to_string()];
    assert_eq!(found[0], (1, "wrap", "Nest.", Vec::new(), None, 2));
    assert_eq!(found[2], (3, "replace", "Nest.", scopes, None, 6));
    // An inner statement names the statement that holds it.
    let inner = trees
        .mapping("move { impl Tool … } to mod ops { replace { 1 } => { 2 } }\nadd mod ops")
        .check()
        .statements();
    assert_eq!(inner.iter().map(|s| s.outer).collect::<Vec<_>>(), vec![None, Some(1), None]);
}

#[test]
fn the_lines_of_a_pair_are_kept_changed_added_or_removed_as_the_view_prints_them() {
    let old = "fn f() -> u8 {\n    let a = 1;\n    let b = 2;\n    a + b\n}\n";
    let new = "fn f() -> u8 {\n    let a = 1;\n    let b = 3;\n    let c = 4;\n    a + b + c\n}\n";
    let trees = Trees::of(old, new);
    let text = "replace fn f";
    let verdict = trees.mapping(text).check();
    let pairs = verdict.pairs().unwrap_or_default();
    let Some(pair) = pairs.iter().find(|pair| pair.kind == PairKind::Changed) else {
        panic!("no changed pair: {}", verdict.report());
    };
    let lines: Vec<(LineKind, Option<usize>, Option<usize>)> = verdict.pair_lines(pair).iter().map(|l| (l.kind, l.old, l.new)).collect();
    let wanted = vec![
        (LineKind::Kept, Some(1), Some(1)),
        (LineKind::Kept, Some(2), Some(2)),
        (LineKind::Changed, Some(3), Some(3)),
        (LineKind::Changed, Some(4), Some(4)),
        (LineKind::Added, None, Some(5)),
        (LineKind::Kept, Some(5), Some(6)),
    ];
    assert_eq!(lines, wanted);
    // A kept pair has only kept lines.
    let nested = Trees::of(FLAT, NESTED);
    let kept = nested
        .mapping("wrap { impl Tool … } => { mod ops { … } }\nin impl { Tool } { replace { Tool } => { super::Tool } replace { 1 } => { 2 } }")
        .check();
    let all: Vec<Pair> = kept
        .pairs()
        .unwrap_or_default()
        .into_iter()
        .filter(|pair| pair.kind == PairKind::Kept)
        .collect();
    assert!(!all.is_empty() && all.iter().all(|pair| kept.pair_lines(pair).iter().all(|l| l.kind == LineKind::Kept)));
    // An added pair has only added lines.
    let added = kept.pairs().unwrap_or_default().into_iter().find(|pair| pair.kind == PairKind::Added);
    assert!(added.is_some_and(|pair| kept.pair_lines(&pair).iter().all(|l| l.kind == LineKind::Added && l.old.is_none())));
}
