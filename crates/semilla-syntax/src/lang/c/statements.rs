//! The lowering of the statements of C and C++.

use tree_sitter::Node;

use super::super::braces::Braces;
use super::super::lower::Lower;
use super::CFamily;
use super::declarations::Place;
use crate::rs::SyntaxKind;

impl Braces for CFamily {
    const BLOCKS: &'static [&'static str] = &["compound_statement"];
    const ATTRIBUTES: &'static [&'static str] = &[];

    fn stmt(low: &mut Lower<'_, CFamily>, node: Node<'_>) {
        low.declared(node, Place::Body, &[]);
    }

    fn item(low: &mut Lower<'_, CFamily>, node: Node<'_>) {
        low.declared(node, Place::Top, &[]);
    }

    fn between(low: &mut Lower<'_, CFamily>, to: usize) {
        low.alone(to);
    }

    fn pattern(low: &mut Lower<'_, CFamily>, node: Node<'_>) {
        match node.kind() {
            // The brackets of a `catch` and its one parameter.
            "parameter_list" => low.each(node, |me, _, child| if child.is_named() { CFamily::pattern(me, child) } else { me.caught(child) }),
            "parameter_declaration" => low.each(node, |me, field, child| if field == Some("declarator") { me.bound(child) } else { me.any(child) }),
            _ => low.any(node),
        }
    }

    fn parts(low: &mut Lower<'_, CFamily>, node: Node<'_>) {
        let switch = node.kind() == "switch_statement";
        low.each(node, |me, field, child| match (field, child.kind()) {
            (Some("body"), "compound_statement") if switch => me.arms(child, Lower::case),
            _ => CFamily::part(me, field, child),
        });
    }

    fn part(low: &mut Lower<'_, CFamily>, field: Option<&str>, node: Node<'_>) {
        match (field, node.kind()) {
            (_, "condition_clause") => low.each(node, |me, field, child| match (field, child.kind()) {
                (Some("value"), "declaration") => me.wrap(SyntaxKind::LET_EXPR, me.start(child), |me| me.typed(child)),
                _ => CFamily::part(me, field, child),
            }),
            (_, "init_statement") => low.each(node, |me, field, child| CFamily::part(me, field, child)),
            (_, "declaration") => CFamily::stmt(low, node),
            (_, "expression_statement") => low.wrap(SyntaxKind::EXPR_STMT, low.start(node), |me| {
                me.each(node, |me, _, child| if !CFamily::is_macro_end(child) { me.any(child) });
            }),
            (Some("declarator"), _) => low.bound(node),
            _ => low.control_part(field, node),
        }
    }
}

impl CFamily {
    /// True for the `;` that a macro as a statement does not need: `for_each(a, list) { … }`.
    fn is_macro_end(node: Node<'_>) -> bool {
        let call = node.prev_sibling().filter(|_| node.is_missing());
        call.is_some_and(|call| matches!(call.kind(), "call_expression" | "identifier"))
    }
}

impl Lower<'_, CFamily> {
    /// The `...` of a handler that takes each error.
    fn caught(&mut self, node: Node<'_>) {
        if node.kind() == "..." {
            self.wrap(SyntaxKind::REST_PAT, self.start(node), |me| me.leaf(node));
        } else {
            self.leaf(node);
        }
    }

    /// The type and the name of a binding.
    fn typed(&mut self, node: Node<'_>) {
        self.each(node, |me, field, child| if field == Some("declarator") { me.bound(child) } else { me.any(child) });
    }

    /// A part of the body of a switch: an arm, a line of a `#if` between the arms, or a statement
    /// before the first arm.
    fn case(&mut self, node: Node<'_>) {
        match node.kind() {
            "case_statement" => self.arm(node),
            kind if kind.starts_with("preproc_") => self.directive(node, Place::Member, Lower::case),
            _ => CFamily::stmt(self, node),
        }
    }
}
