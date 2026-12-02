use super::*;

fn tree(manifest: &str) -> Workspace {
    let mut tree = Workspace::default();
    tree.other_files.insert("Cargo.toml".to_string(), manifest.to_string());
    tree
}

const OLD: &str = "[package]\nname = \"shop\"\n\n[dependencies]\nserde = \"1\"\nlog = { version = \"0.4\", optional = true }\n\n[dependencies.colors]\nversion = \"2\"\nfeatures = [\"a\"]\n\n[features]\nfast = []\n";

const NEW: &str = "[package]\nname = \"shop\"\n\n[dependencies]\nserde = \"1\"\nlog = { version = \"0.4\", optional = false }\nrand = \"0.8\"\n\n[dev-dependencies]\ncolors = \"2\"\n\n[features]\nfast = [\"log\"]\nslow = []\n";

#[test]
fn the_facts_of_two_manifests_name_each_added_removed_and_changed_dependency_and_feature() {
    let (old, new) = (tree(OLD), tree(NEW));
    let found = facts([&old, &new]);
    let texts: Vec<String> = found.iter().map(Fact::text).collect();
    assert_eq!(
        texts,
        [
            "the dependency `colors` is changed in `Cargo.toml` (kind dev: version none → \"2\", kind normal: features [\"a\"] → none, kind normal: version \"2\" → none)",
            "the dependency `log` is changed in `Cargo.toml` (kind normal: optional true → false)",
            "the dependency `rand` is added in `Cargo.toml`",
            "the feature `fast` is changed in `Cargo.toml` (value [] → [\"log\"])",
            "the feature `slow` is added in `Cargo.toml`",
        ]
    );
    // The lines of a fact are the lines of its values in the two texts.
    let rand = found.iter().find(|fact| fact.name == "rand").unwrap();
    assert_eq!(rand.lines.iter().map(|p| (p.old, p.start, p.end)).collect::<Vec<_>>(), [(false, 7, 7)]);
    let log = found.iter().find(|fact| fact.name == "log").unwrap();
    assert_eq!(
        log.lines.iter().map(|p| (p.old, p.start, p.end)).collect::<Vec<_>>(),
        [(false, 6, 6), (true, 6, 6)]
    );
    // A dependency of a table with a header (`[dependencies.colors]`) has the lines of the table.
    let colors = found.iter().find(|fact| fact.name == "colors").unwrap();
    assert_eq!(
        colors.lines.iter().map(|p| (p.old, p.start, p.end)).collect::<Vec<_>>(),
        [(false, 10, 10), (true, 8, 10)]
    );
    // Negative: a dependency with the same value has no fact.
    assert!(found.iter().all(|fact| fact.name != "serde"));
}

#[test]
fn a_statement_of_a_manifest_fact_holds_only_for_its_change() {
    let (old, new) = (tree(OLD), tree(NEW));
    let found = facts([&old, &new]);
    let check = |method: &str, name: &str| Statement { method, name }.check(&found).map(|facts| facts.len());
    assert_eq!(check("s.dependency_added", "rand"), Ok(1));
    assert_eq!(check("s.dependency_changed", "log"), Ok(1));
    assert_eq!(check("s.feature_added", "slow"), Ok(1));
    assert_eq!(check("s.dependency_added", "Cargo.toml: rand"), Ok(1));
    // Negative: another change of the same name, no such name, another manifest.
    assert_eq!(
        check("s.dependency_removed", "rand"),
        Err("the dependency `rand` is added in `Cargo.toml` (not removed) (R130-3)".to_string())
    );
    assert!(
        check("s.dependency_added", "serde")
            .unwrap_err()
            .contains("no manifest of the step has a added dependency `serde`")
    );
    assert!(check("s.dependency_added", "shop/Cargo.toml: rand").is_err());
    assert!(check("s.feature_added", "rand").is_err());
}
