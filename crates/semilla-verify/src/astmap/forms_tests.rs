use super::*;

#[test]
fn the_node_of_a_form_is_the_lowest_common_node_of_the_anchors_of_one_item() {
    let anchor = |item: &str, path: &str| format!("{item}/{path}").parse::<Anchor>().expect("an anchor");
    let (one, two) = (anchor("shop::f", "S0/init/rhs"), anchor("shop::f", "S0/init/lhs"));
    assert_eq!(common(&[&one, &two]).map(|found| found.to_string()), Some("shop::f/S0/init".to_string()));
    assert_eq!(common(&[&one]).map(|found| found.to_string()), Some(one.to_string()));
    // Negative: two items have no common node, and no anchor gives none.
    assert!(common(&[&one, &anchor("shop::g", "S0/init/rhs")]).is_none());
    assert!(common(&[]).is_none());
}

#[test]
fn a_form_has_the_parameters_of_each_closure_and_an_empty_reason() {
    let closures = Closures {
        params: [vec!["x: u32".to_string()], vec!["x: u32".to_string(), "e1: _".to_string()]],
        bodies: ["x * 2".to_string(), "x * e1".to_string()],
    };
    assert_eq!(
        closures.statement(Some("after::shop::total")),
        "s.rewritten_in(after::shop::total, |x: u32| x * 2, |x: u32, e1: _| x * e1, \"\");"
    );
    // With no scope, the form is `s.rewritten`.
    assert_eq!(closures.statement(None), "s.rewritten(|x: u32| x * 2, |x: u32, e1: _| x * e1, \"\");");
    assert_eq!(closures.length(), "x * 2".len() + "x * e1".len());
}

#[test]
fn the_statement_of_a_fact_fits_a_line_of_its_own() {
    // [R132-9] Three parts whose forms are short alone and long together: the longest parts take
    // the new construct of the fact until the statement fits.
    let construct = "s.new_construct(\"shop::total\", \"type 'u32' → 'u64'\", \"\");".to_string();
    let form = |name: &str, size: usize| format!("s.head_changed(after::shop::{name}, \"{}\", \"b\", \"\");", "a".repeat(size));
    let mut parts: Vec<Part> = [("one", 150), ("two", 200), ("three", 120)]
        .into_iter()
        .map(|(name, size)| Part {
            fact: 0,
            edits: BTreeSet::new(),
            forms: vec![form(name, size)],
            fit: 0,
            at: 0,
            construct: construct.clone(),
        })
        .collect();
    // A form longer than a statement is no form of its part.
    assert!(Part::fits(&form("one", 150)) && !Part::fits(&form("one", STATEMENT)));
    let mut list: Vec<&mut Part> = parts.iter_mut().collect();
    assert!(Part::joined(&list).chars().count() > STATEMENT);
    Part::fit_statement(&mut list);
    let statement = Part::joined(&list);
    assert!(statement.chars().count() <= STATEMENT, "{statement}");
    assert!(statement.starts_with(&form("one", 150)) && statement.contains(&construct), "{statement}");
    assert!(!statement.contains("shop::two"), "{statement}");
}
