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
