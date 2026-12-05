//! The tests of a rename with a kind in the scope of a local binding of the name, and of a
//! token that two statements of one step write.

use crate::tests_map::Tree;

/// One file in each tree, with an intent file.
fn tree(old: &str, new: &str, intent: &'static str) -> Tree {
    Tree {
        old: Box::leak(vec![("src/lib.rs", &*Box::leak(old.into()))].into_boxed_slice()),
        new: Box::leak(vec![("src/lib.rs", &*Box::leak(new.into()))].into_boxed_slice()),
        intent,
    }
}

#[test]
fn a_rename_of_a_fn_leaves_a_closure_parameter_of_the_name() {
    let old = "pub fn places(n: u32) -> u32 {\n    n + 1\n}\n\npub fn sum(v: &[u32]) -> u32 {\n    v.iter().map(|places| places + 1).sum::<u32>() + places(1)\n}\n";
    let new = old.replace("fn places", "fn all_places").replace("places(1)", "all_places(1)");
    tree(old, &new, "rename fn places => all_places").equal();
    // Control: with no binding of the name, the use in the closure names the function.
    let old = "pub fn places(n: u32) -> u32 {\n    n + 1\n}\n\npub fn sum(v: &[u32]) -> u32 {\n    v.iter().map(|x| places(*x)).sum()\n}\n";
    tree(old, &old.replace("places", "all_places"), "rename fn places => all_places").equal();
}

#[test]
fn a_rename_of_a_method_leaves_a_local_of_the_name() {
    let old = "pub struct S;\n\nimpl S {\n    fn ops(&self) -> Vec<u32> {\n        vec![1]\n    }\n\n    fn total(&self) -> usize {\n        let ops = self.ops();\n        ops.iter().count() + vec![ops].len()\n    }\n}\n";
    let new = old.replace("fn ops(", "fn ops_by(").replace("self.ops()", "self.ops_by()");
    tree(old, &new, "rename fn ops => ops_by").equal();
    // Control: a use before the `let` is out of its scope.
    let old = "pub fn ops() -> u32 {\n    1\n}\n\npub fn total() -> u32 {\n    let first = ops();\n    let ops = first;\n    ops\n}\n";
    let new = old.replace("fn ops(", "fn count(").replace("= ops()", "= count()");
    tree(old, &new, "rename fn ops => count").equal();
}

#[test]
fn a_nested_item_does_not_see_the_locals_around_it() {
    let old = "pub fn places(n: u32) -> u32 {\n    n\n}\n\npub fn outer() -> u32 {\n    let places = 1;\n    fn inner() -> u32 {\n        places(2)\n    }\n    inner() + places\n}\n";
    let new = old.replace("fn places", "fn all_places").replace("places(2)", "all_places(2)");
    tree(old, &new, "rename fn places => all_places").equal();
}

#[test]
fn a_match_arm_and_an_if_let_bind_in_their_scope_only() {
    let old = "pub fn level(n: u32) -> u32 {\n    n\n}\n\npub fn f(x: Option<u32>) -> u32 {\n    let a = match x {\n        Some(level) => level,\n        None => level(0),\n    };\n    if let Some(level) = x { level } else { level(1) + a }\n}\n";
    let new = old
        .replace("fn level", "fn depth")
        .replace("level(0)", "depth(0)")
        .replace("level(1)", "depth(1)");
    tree(old, &new, "rename fn level => depth").equal();
}

#[test]
fn a_rename_of_a_const_leaves_a_parameter_of_the_name() {
    let old = "pub const fee: u32 = 2;\n\npub fn a(fee: u32) -> u32 {\n    fee + 1\n}\n\npub fn b() -> u32 {\n    fee\n}\n";
    let new = "pub const base_fee: u32 = 2;\n\npub fn a(fee: u32) -> u32 {\n    fee + 1\n}\n\npub fn b() -> u32 {\n    base_fee\n}\n";
    tree(old, new, "rename const fee => base_fee").equal();
}

#[test]
fn a_type_or_a_module_path_is_never_a_local() {
    let old = "pub type Gauge = u8;\n\npub fn f(g: Gauge) -> u8 {\n    let Gauge: Gauge = g;\n    Gauge\n}\n";
    let new = "pub type Meter = u8;\n\npub fn f(g: Meter) -> u8 {\n    let Gauge: Meter = g;\n    Gauge\n}\n";
    tree(old, new, "rename type Gauge => Meter").equal();
    let old = "mod ops {\n    pub fn one() -> u8 {\n        1\n    }\n}\n\npub fn f() -> u8 {\n    let ops = 2;\n    ops::one() + ops\n}\n";
    let new = old.replace("mod ops", "mod tools").replace("ops::one", "tools::one");
    tree(old, &new, "rename mod ops => tools").equal();
}

#[test]
fn a_plain_rename_renames_a_local_too() {
    let old = "pub fn f(v: &[u32]) -> u32 {\n    v.iter().map(|places| places + 1).sum()\n}\n";
    tree(old, &old.replace("places", "at"), "rename places => at").equal();
}

const HOLD: &str = "pub struct S {\n    pub statements: Vec<u32>,\n}\n\nimpl S {\n    pub fn f(&self, v: &[u32]) -> Vec<u32> {\n        let numbers: Vec<u32> = v.to_vec();\n        numbers.into_iter().map(|n| n + 1).collect()\n    }\n}\n";

#[test]
fn a_rename_goes_with_code_that_a_replace_in_a_hole_writes() {
    // The hole `$r` of the rewrite holds the replaced code with the same range: the rename of
    // `numbers` there goes with the replaced code, not into the hole.
    let new = HOLD
        .replace("let numbers", "let coded")
        .replace("numbers.into_iter().map(|n|", "self.statements.iter().map(|&n|");
    let intent = "step \"a\" {\n  rename numbers => coded\n  replace { numbers.into_iter() } => { self.statements.iter() }\n  rewrite { $r.map(|n| $b) } => { $r.map(|&n| $b) }\n}\n";
    tree(HOLD, &new, intent).equal();
    // Control: with no replace, the rename applies inside the hole.
    let new = HOLD.replace("numbers", "coded").replace("map(|n|", "map(|&n|");
    tree(HOLD, &new, "rename numbers => coded\nrewrite { $r.map(|n| $b) } => { $r.map(|&n| $b) }").equal();
    // Control: with no hole, the replace takes the token as before.
    let new = HOLD
        .replace("let numbers", "let coded")
        .replace("numbers.into_iter()", "self.statements.iter()");
    tree(
        HOLD,
        &new,
        "rename numbers => coded\nreplace { numbers.into_iter() } => { self.statements.iter() }",
    )
    .equal();
}

const ARMS: &str = "pub fn f(x: u8) -> u8 {\n    match x {\n        0 => 1,\n        1 => 2,\n        _ => 0,\n    }\n}\n";

#[test]
fn an_added_arm_with_a_block_body_takes_no_comma() {
    let new = ARMS.replace("        _ => 0,", "        2 => {\n            3\n        }\n        _ => 0,");
    tree(ARMS, &new, "add { 2 => { 3 } }").equal();
    let (text, _) = tree(ARMS, &new, "add { 2 => { 3 } }").check();
    assert!(!text.contains("DIFFERS"), "{text}");
    // Control: an added arm with an expression body takes its `,`.
    let new = ARMS.replace("        _ => 0,", "        2 => 3,\n        _ => 0,");
    tree(ARMS, &new, "add { 2 => 3, }").equal();
}

#[test]
fn an_arm_body_that_becomes_a_block_or_an_expression_keeps_a_true_separator() {
    let block = ARMS.replace("        1 => 2,", "        1 => {\n            2\n        }");
    tree(ARMS, &block, "replace { 2 } => { { 2 } }").equal();
    tree(&block, ARMS, "replace { { 2 } } => { 2 }").equal();
    tree(&block, ARMS, "rewrite { $p => { $e } } => { $p => $e, }").equal();
    // Control: the `,` after an arm whose body is no block counts.
    let missing = ARMS.replace("        1 => 2,", "        1 => 2,\n        3 => 4,");
    tree(ARMS, &missing, "add { 3 => 4, }").equal();
    // The `,` after an arm whose body is a block does not count, as an end `,` of a list.
    let (text, accepted) = tree(&block, &block.replace("        }\n        _", "        },\n        _"), "").check();
    assert!(accepted, "{text}");
}

#[test]
fn two_fields_that_two_steps_add_at_one_gap_take_their_separators() {
    let old = "pub struct S {\n    a: u8,\n}\n";
    let new = "pub struct S {\n    a: u8,\n    b: u8,\n    c: u8,\n}\n";
    tree(
        old,
        new,
        "step \"x\" {\n    add { b: u8 } after { a: u8 }\n}\nstep \"y\" {\n    add { c: u8 }\n}\n",
    )
    .equal();
    tree(
        old,
        new,
        "step \"x\" {\n    add { b: u8 } after { a: u8 }\n}\nstep \"y\" {\n    add { c: u8 } after { a: u8 }\n}\n",
    )
    .equal();
    // With no end `,`, with docs and attributes.
    let old = "pub struct S {\n    /// A.\n    #[serde(default)]\n    pub a: u8\n}\n";
    let new = "pub struct S {\n    /// A.\n    #[serde(default)]\n    pub a: u8,\n    /// B.\n    #[serde(default)]\n    pub b: u8,\n    /// C.\n    #[serde(default)]\n    pub c: u8\n}\n";
    tree(
        old,
        new,
        "step \"x\" {\n    add { pub b: u8 } after { pub a: u8 }\n}\nstep \"y\" {\n    add { pub c: u8 }\n}\n",
    )
    .equal();
    // In a struct literal.
    let old = "pub fn g() -> S {\n    S { a: 1 }\n}\n";
    let new = "pub fn g() -> S {\n    S { a: 1, b: 2, c: 3 }\n}\n";
    tree(
        old,
        new,
        "step \"x\" {\n    add { b: 2 } after { a: 1 }\n}\nstep \"y\" {\n    add { c: 3 }\n}\n",
    )
    .equal();
}

#[test]
fn equal_fields_of_a_struct_expression_are_parts_of_one_element() {
    // The fields of a struct expression are parts of an expression, which is no list element:
    // the unit of the rewrite is the statement, and it is not coarse.
    let old = "pub fn a() {\n    let none = B { k: 1, places: Vec::new(), elements: None };\n    use_it(none);\n}\n";
    let new = old.replace("places: Vec::new(), elements", "places: Vec::new(), names: Vec::new(), elements");
    let intent = "rewrite { places: Vec::new(), elements: None } => { places: Vec::new(), names: Vec::new(), elements: None }";
    tree(old, &new, intent).equal();
    // Control: equal fields of a struct definition are equal elements of one unit.
    let old = "pub struct B {\n    k: u8,\n    places: Vec<u8>,\n    elements: Option<u8>,\n}\n";
    let new = old.replace("    elements", "    names: Vec<u8>,\n    elements");
    let intent = "rewrite { places: Vec<u8>, elements: Option<u8> } => { places: Vec<u8>, names: Vec<u8>, elements: Option<u8> }";
    tree(old, &new, intent).not_equal("COARSE: it pairs 2 old element(s)");
    // Control: an equal statement in a new block is coarse.
    let old = "pub fn f(v: &mut Vec<u8>, w: u8) {\n    v.push(1);\n}\n";
    let new = "pub fn f(v: &mut Vec<u8>, w: u8) {\n    if w > 0 {\n        v.push(1);\n    }\n}\n";
    tree(old, new, "replace { v.push(1); } => { if w > 0 { v.push(1); } }").not_equal("COARSE");
}

#[test]
fn a_hole_of_a_new_text_with_a_run_takes_the_edit_of_an_inner_statement() {
    let old = "pub fn f() -> u8 {\n    let a = g(1);\n    h(a)\n}\n";
    let new = "pub fn f() -> u8 {\n    let b = g(2);\n    k();\n    h(b)\n}\n";
    tree(
        old,
        new,
        "replace { let a = $e; h(a) } => { let b = $e; … h(b) } {\n    replace { 1 } => { 2 }\n}\n",
    )
    .equal();
    // Control: with no inner statement, the hole keeps its old code, and the file differs.
    tree(old, new, "replace { let a = $e; h(a) } => { let b = $e; … h(b) }").not_equal("DIFFERS");
    // Control: with an equal hole, the plain text fits as before.
    let new = new.replace("g(2)", "g(1)");
    tree(old, &new, "replace { let a = $e; h(a) } => { let b = $e; … h(b) }").equal();
}
