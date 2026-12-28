//! The tests of the image map of nested nodes of one kind, of an inlined function, and of an
//! extracted function.

use crate::tests_mapping::Trees;
use crate::{Fate, Node, NodeKind, NodeMap, Origin};

/// The image map of an accepted file, with the two texts of its one file.
struct Map<'a> {
    nodes: NodeMap,
    old: &'a str,
    new: &'a str,
}

impl<'a> Map<'a> {
    fn of(old: &'a str, new: &'a str, text: &str) -> Map<'a> {
        let trees = Trees::of(old, new);
        let verdict = trees.mapping(text).check();
        assert!(verdict.accepted(), "{}", verdict.report());
        let map = verdict.node_map().cloned().unwrap_or_default();
        assert_eq!(map.one_to_one(), Ok(()));
        Map { nodes: map, old, new }
    }

    /// The old node of a kind whose text starts with `head`.
    fn old_node(&self, kind: NodeKind, head: &str) -> Node {
        let found = self
            .nodes
            .old
            .iter()
            .find(|(node, _)| node.kind == kind && self.old[node.bytes.0..].starts_with(head));
        found.map_or_else(|| panic!("no old {kind:?} `{head}`: {:?}", self.nodes), |(node, _)| node.clone())
    }

    fn new_node(&self, kind: NodeKind, head: &str) -> Node {
        let found = self
            .nodes
            .new
            .iter()
            .find(|(node, _)| node.kind == kind && self.new[node.bytes.0..].starts_with(head));
        found.map_or_else(|| panic!("no new {kind:?} `{head}`: {:?}", self.nodes), |(node, _)| node.clone())
    }

    fn fate(&self, kind: NodeKind, head: &str) -> Fate {
        let node = self.old_node(kind, head);
        self.nodes
            .old
            .iter()
            .find(|(old, _)| *old == node)
            .map_or(Fate::Removed(Vec::new()), |(_, fate)| fate.clone())
    }

    fn origin(&self, kind: NodeKind, head: &str) -> Origin {
        let node = self.new_node(kind, head);
        self.nodes
            .new
            .iter()
            .find(|(new, _)| *new == node)
            .map_or(Origin::Added(Vec::new()), |(_, origin)| origin.clone())
    }

    /// The old node is the image of the new node, and the new node names it.
    fn pair(&self, kind: NodeKind, (old, new): (&str, &str)) {
        let (old, new) = (self.old_node(kind, old), self.new_node(kind, new));
        assert_eq!(self.fate(kind, &self.old[old.bytes.0..old.bytes.1]), Fate::Image(new.clone()));
        assert_eq!(self.origin(kind, &self.new[new.bytes.0..new.bytes.1]), Origin::Image(old));
    }
}

#[test]
fn a_closure_inside_a_closure_that_a_statement_removes_has_no_image() {
    let old = "fn g() {\n    run(|a, b| { call(a, b).map(|x| Wrap { x }) });\n}\n";
    let new = "fn g() {\n    run(|a, b| { call(a, b).map(Wrap::new) });\n}\n";
    // The inner closure holds `Wrap`, whose image is in the outer closure: the outer closure is
    // at the depth of the new closure, so it keeps its image.
    for text in [
        "rewrite { |x| $w { x } } => { $w::new }",
        "replace { .map(|x| $w { x }) } => { .map($w::new) }",
    ] {
        let map = Map::of(old, new, text);
        map.pair(NodeKind::Closure, ("|a, b|", "|a, b|"));
        assert_eq!(map.fate(NodeKind::Closure, "|x|"), Fate::Removed(vec![1]));
    }
}

#[test]
fn an_inner_closure_whose_head_stays_keeps_its_image_when_the_outer_one_goes() {
    // The outer closure claims the new closure as the pair of its list element; the inner
    // closure claims it by the image of its first token, the stronger rule.
    let old = "fn g() {\n    run(|a| { |x| x + 1 });\n}\n";
    let new = "fn g() {\n    run(|x| x + 1);\n}\n";
    let map = Map::of(old, new, "rewrite { |a| { $c } } => { $c }");
    map.pair(NodeKind::Closure, ("|x|", "|x|"));
    assert_eq!(map.fate(NodeKind::Closure, "|a|"), Fate::Removed(vec![1]));
}

#[test]
fn a_function_or_a_module_inside_one_of_its_kind_that_a_statement_removes_has_no_image() {
    let old = "fn outer() -> u8 {\n    fn inner() -> u8 {\n        1\n    }\n    inner()\n}\n";
    let new = "fn outer() -> u8 {\n    1\n}\n";
    let map = Map::of(old, new, "rewrite { fn inner() -> u8 { $v } inner() } => { $v }");
    map.pair(NodeKind::Fn, ("fn outer", "fn outer"));
    assert_eq!(map.fate(NodeKind::Fn, "fn inner"), Fate::Removed(vec![1]));
    let old = "mod a {\n    mod b {\n        fn x() {}\n    }\n}\n";
    let new = "mod a {\n    fn x() {}\n}\n";
    let map = Map::of(old, new, "rewrite { mod b { $..i } } => { $..i }");
    map.pair(NodeKind::Module, ("mod a", "mod a"));
    map.pair(NodeKind::Fn, ("fn x", "fn x"));
    assert_eq!(map.fate(NodeKind::Module, "mod b"), Fate::Removed(vec![1]));
}

#[test]
fn a_closure_that_is_the_value_of_a_constant_has_the_statement_that_writes_it() {
    let old = "const F: fn(u8) -> u8 = |x| {\n    g(x);\n    x + 1\n};\n";
    let new = old.replace("x + 1", "x + 2");
    let map = Map::of(old, &new, &format!("replace {{ {old} }} => {{ {new} }}"));
    assert_eq!(map.fate(NodeKind::Closure, "|x|"), Fate::Removed(vec![1]));
    assert_eq!(map.origin(NodeKind::Closure, "|x|"), Origin::Added(vec![1]));
}

const STATE_OLD: &str = "struct State;\n\nimpl Debug for State {\n    fn fmt(&self, f: &mut Formatter) -> Result {\n        f.write_str(\"a\")?;\n        f.write_str(\"b\")?;\n    }\n}\n\nimpl Debug for Net {\n    fn fmt(&self, f: &mut Formatter) -> Result {\n        let state = State;\n        state.fmt(f)?;\n        Ok(())\n    }\n}\n";
const STATE_NEW: &str = "struct State;\n\nimpl Debug for Net {\n    fn fmt(&self, f: &mut Formatter) -> Result {\n        let state = State;\n        f.write_str(\"a\")?;\n        f.write_str(\"b\")?;\n        Ok(())\n    }\n}\n";

#[test]
fn a_function_that_an_inline_removes_goes_into_the_node_of_its_call() {
    let map = Map::of(
        STATE_OLD,
        STATE_NEW,
        "remove impl { Debug for State }\ninline fn fmt in impl { Debug for State } into { state.fmt(f)?; }",
    );
    let into = map.new_node(NodeKind::Fn, "fn fmt");
    let inlined = Fate::Inlined { into, statement: 2 };
    let head = "fn fmt(&self, f: &mut Formatter) -> Result {\n        f.write";
    assert_eq!(map.fate(NodeKind::Fn, head), inlined);
    assert_eq!(map.fate(NodeKind::Body, "{\n        f.write"), inlined);
    map.pair(NodeKind::Fn, ("fn fmt(&self, f: &mut Formatter) -> Result {\n        let", "fn fmt"));
    // Negative: a function whose body a statement removes is removed, not inlined.
    let new = STATE_NEW.replace(
        "        f.write_str(\"a\")?;\n        f.write_str(\"b\")?;\n",
        "        f.write_str(\"ab\")?;\n",
    );
    let map = Map::of(
        STATE_OLD,
        &new,
        "remove impl { Debug for State }\nreplace { state.fmt(f)?; } => { f.write_str(\"ab\")?; }",
    );
    assert_eq!(map.fate(NodeKind::Fn, head), Fate::Removed(vec![1]));
}

#[test]
fn an_inline_into_a_closure_goes_into_the_closure() {
    let old = "fn two() {\n    let a = 1;\n    show(a);\n}\n\nfn run() {\n    go(|| {\n        two();\n    });\n}\n";
    let new = "fn run() {\n    go(|| {\n        let a = 1;\n        show(a);\n    });\n}\n";
    let map = Map::of(old, new, "inline fn two into { two(); }");
    let into = map.new_node(NodeKind::Closure, "||");
    assert_eq!(map.fate(NodeKind::Fn, "fn two"), Fate::Inlined { into, statement: 1 });
}

const EXTRACT_OLD: &str = "struct S;\n\nimpl S {\n    fn a(&self) -> u8 {\n        let x = 1;\n        let y = x + 2;\n        y\n    }\n}\n";
const EXTRACT_NEW: &str = "struct S;\n\nimpl S {\n    fn a(&self) -> u8 {\n        let x = 1;\n        Self::b(x)\n    }\n\n    fn b(x: u8) -> u8 {\n        let y = x + 2;\n        y\n    }\n}\n";

#[test]
fn a_function_that_an_extract_makes_comes_from_the_node_of_its_code() {
    let map = Map::of(
        EXTRACT_OLD,
        EXTRACT_NEW,
        "move { let y = x + 2; y } => { Self::b(x) } to fn b in impl { S }",
    );
    let from = map.old_node(NodeKind::Fn, "fn a");
    let extracted = Origin::Extracted { from, statement: 1 };
    assert_eq!(map.origin(NodeKind::Fn, "fn b"), extracted);
    assert_eq!(map.origin(NodeKind::Body, "{\n        let y"), extracted);
    map.pair(NodeKind::Fn, ("fn a", "fn a"));
}

#[test]
fn a_function_that_an_add_makes_is_added_also_when_a_move_fills_it() {
    let text = "add fn b in impl { S }\nmove { let y = x + 2; y } => { Self::b(x) } to fn b in impl { S }";
    let trees = Trees::of(EXTRACT_OLD, EXTRACT_NEW);
    let verdict = trees.mapping(text).check();
    let origin = verdict
        .node_map()
        .and_then(|map| map.new.iter().find(|(node, _)| node.kind == NodeKind::Fn && node.lines.0 == 9).cloned());
    assert!(!matches!(origin, Some((_, Origin::Extracted { .. }))), "{origin:?}\n{}", verdict.report());
}

#[test]
fn two_nested_bodies_that_lose_their_owners_have_only_one_image() {
    let map = Map::of(
        "fn compare() {\n    let read = |x| x.and_then(|unit| unit.macros.as_deref());\n}\n",
        "fn compare() {}\nfn of(unit: Unit) {\n    wrap(unit.macros.as_deref())\n}\n",
        "in fn compare { remove { let read = … ; } }\nadd fn of\nin fn compare { move { unit.macros.as_deref() } to fn of }\n",
    );
    map.pair(NodeKind::Body, ("unit.macros.as_deref()", "{\n    wrap("));
}
