//! The unit tests of design 106 (the statements first, the parts that Semilla derives after).

use semilla_core::report::EntryKind;

use crate::diffmap::NodeKind;
use crate::transforms::Plan;

fn kind(rule: &'static str) -> NodeKind {
    NodeKind {
        kind: EntryKind::Replace,
        syntax_only: false,
        rule,
        check: String::new(),
        order: None,
    }
}

#[test]
fn a_statement_takes_a_node_of_a_derived_part_and_a_derived_part_takes_no_node_of_a_statement() {
    let mut plan = Plan::default();
    // A part that Semilla derives (a group of repeated edits) holds the nodes 1 and 3.
    plan.nodes.insert(1, kind("R97.7-1"));
    plan.nodes.insert(3, kind("R97.7-1"));
    plan.joins.push((3, 1));
    plan.possible.insert(3, "a possible move".into());
    // R106.1-1 (positive): the statement takes node 3; the node leaves the join and the
    // possible moves of the derived part.
    plan.take(3, kind("R97.3-1"));
    assert_eq!(plan.nodes[&3].rule, "R97.3-1");
    assert!(plan.stated.contains(&3) && !plan.stated.contains(&1));
    assert!(plan.joins.is_empty() && plan.possible.is_empty());
    // A second statement takes the node again only by `take`; the join of the first statement
    // stays when a statement takes a node that a statement has.
    plan.joins.push((4, 3));
    plan.take(3, kind("R101.1-1"));
    assert_eq!(plan.joins, vec![(4, 3)]);
    // R106.1-1 (negative): node 1 of the derived part is no node of a statement.
    assert!(!plan.stated.contains(&1));
}

#[test]
fn a_member_of_a_stated_type_is_a_field_or_a_variant_and_not_the_type() {
    use crate::typepair::member_of_type;
    assert!(member_of_type("shop::Pos.line", "shop::Pos"));
    assert!(member_of_type("shop::Kind::Small", "shop::Kind"));
    assert!(member_of_type("shop::Kind::Small.0", "shop::Kind"));
    // Negative: the type itself, a type with a longer name, a function of a module.
    assert!(!member_of_type("shop::Pos", "shop::Pos"));
    assert!(!member_of_type("shop::Posture.line", "shop::Pos"));
    assert!(!member_of_type("shop::Pos::new", "shop::Pos"));
}

#[test]
fn a_type_covers_each_impl_block_of_the_type_in_its_crate() {
    let dir = tempfile::tempdir().unwrap();
    for (path, text) in [
        ("Cargo.toml", "[package]\nname = \"shop\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"),
        ("src/lib.rs", "pub mod a;\npub mod b;\n"),
        ("src/a.rs", "pub struct Core {\n    pub n: u32,\n}\n\npub struct Other;\n"),
        (
            "src/b.rs",
            "impl crate::a::Core {\n    pub fn get(&self) -> u32 {\n        self.n\n    }\n}\n\nimpl crate::a::Other {\n    pub fn one(&self) -> u32 {\n        1\n    }\n}\n",
        ),
    ] {
        let file = dir.path().join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    }
    let tree = semilla_syntax::Workspace::load_for_tests(dir.path()).unwrap();
    let root = tree.items.get("shop::a::Core").unwrap();
    let covered = crate::remaining::type_blocks(&tree, root);
    // R106.7-1 (positive): the impl block in another module and its method.
    assert!(
        covered.iter().any(|path| path.ends_with("::get")),
        "{covered:?} {:?}",
        tree.items.keys().collect::<Vec<_>>()
    );
    // Negative: the impl block of another type, and a function is no type.
    assert!(!covered.iter().any(|path| path.ends_with("::one")), "{covered:?}");
    assert_eq!(
        crate::remaining::type_blocks(
            &tree,
            tree.items
                .get("shop::a::Core")
                .map(|_| tree.items.values().find(|item| item.path.ends_with("::get")).unwrap())
                .unwrap()
        ),
        [] as [&str; 0]
    );
}
