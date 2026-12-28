//! The lowering of the expressions and the types of Go.

use tree_sitter::Node;

use super::super::braces::Braces;
use super::super::lower::Lower;
use super::super::spec::Grammar;
use super::super::{OTHER_EXPR, OTHER_TYPE};
use super::Go;
use crate::rs::SyntaxKind;

impl Grammar for Go {
    fn kind(kind: &str) -> Option<SyntaxKind> {
        Some(match kind {
            "parenthesized_expression" => SyntaxKind::PAREN_EXPR,
            "binary_expression" | "assignment_statement" | "send_statement" | "receive_statement" => SyntaxKind::BIN_EXPR,
            "unary_expression" | "inc_statement" | "dec_statement" | "variadic_argument" => SyntaxKind::PREFIX_EXPR,
            "index_expression" | "slice_expression" => SyntaxKind::INDEX_EXPR,
            "type_conversion_expression" | "type_assertion_expression" => SyntaxKind::CAST_EXPR,
            "type_instantiation_expression" => OTHER_EXPR,
            "argument_list" => SyntaxKind::ARG_LIST,
            "selector_expression" => SyntaxKind::FIELD_EXPR,
            "pointer_type" => SyntaxKind::PTR_TYPE,
            "slice_type" => SyntaxKind::SLICE_TYPE,
            "array_type" | "implicit_length_array_type" => SyntaxKind::ARRAY_TYPE,
            "map_type" | "channel_type" | "negated_type" | "type_elem" | "type_constraint" => OTHER_TYPE,
            "function_type" => SyntaxKind::FN_PTR_TYPE,
            "generic_type" | "qualified_type" => SyntaxKind::PATH_TYPE,
            "parenthesized_type" => SyntaxKind::PAREN_TYPE,
            "type_arguments" => SyntaxKind::GENERIC_ARG_LIST,
            "type_parameter_list" => SyntaxKind::GENERIC_PARAM_LIST,
            _ => return None,
        })
    }

    fn node(low: &mut Lower<'_, Go>, node: Node<'_>) {
        let at = low.start(node);
        match node.kind() {
            "identifier" => low.path(SyntaxKind::PATH_EXPR, node, SyntaxKind::IDENT),
            "type_identifier" => low.path(SyntaxKind::PATH_TYPE, node, SyntaxKind::IDENT),
            "field_identifier" | "package_identifier" => low.name(SyntaxKind::NAME_REF, node, SyntaxKind::IDENT),
            "interpreted_string_literal" | "raw_string_literal" => low.literal(node, SyntaxKind::STRING),
            "rune_literal" => low.literal(node, SyntaxKind::CHAR),
            "int_literal" | "float_literal" | "imaginary_literal" => low.literal(node, SyntaxKind::INT_NUMBER),
            "true" => low.literal(node, SyntaxKind::TRUE_KW),
            "false" => low.literal(node, SyntaxKind::FALSE_KW),
            "nil" => low.literal(node, SyntaxKind::NULL_KW),
            "call_expression" => low.call(node, ("selector_expression", "argument_list"), Lower::inside),
            "func_literal" => low.wrap(SyntaxKind::CLOSURE_EXPR, at, |me| me.signature(node)),
            "composite_literal" => low.composite(node),
            "literal_value" => low.wrap(SyntaxKind::RECORD_EXPR, at, |me| me.elements(node, false)),
            "struct_type" | "interface_type" => low.wrap(OTHER_TYPE, at, |me| me.members(node)),
            "parameter_list" => low.wrap(SyntaxKind::PARAM_LIST, at, |me| me.inside(node)),
            "parameter_declaration" | "variadic_parameter_declaration" => low.wrap(SyntaxKind::PARAM, at, |me| me.bound(node)),
            "type_parameter_declaration" => low.wrap(SyntaxKind::TYPE_PARAM, at, |me| {
                me.each(node, |me, field, child| match field {
                    Some("name") if child.is_named() => me.name(SyntaxKind::NAME, child, SyntaxKind::IDENT),
                    _ => me.any(child),
                });
            }),
            "expression_list" if node.named_child_count() > 1 => low.wrap(SyntaxKind::TUPLE_EXPR, at, |me| me.inside(node)),
            "expression_list" | "literal_element" => low.inside(node),
            _ if at == low.end(node) => {}
            _ if node.child_count() == 0 => low.leaf_word(node),
            kind if kind.ends_with("_statement") || kind.ends_with("_declaration") || kind == "block" => Go::stmt(low, node),
            _ => low.wrap(OTHER_EXPR, at, |me| me.inside(node)),
        }
    }
}

impl Lower<'_, Go> {
    /// The names of a parameter and its type.
    fn bound(&mut self, node: Node<'_>) {
        self.each(node, |me, field, child| match field {
            Some("name") if child.is_named() => me.binding(child),
            _ => me.any(child),
        });
    }

    /// `T{ … }`: a key of a struct is a field, and a key of a map or an array is a value.
    fn composite(&mut self, node: Node<'_>) {
        let named = node
            .child_by_field_name("type")
            .is_some_and(|of| matches!(of.kind(), "type_identifier" | "qualified_type" | "generic_type"));
        self.wrap(SyntaxKind::RECORD_EXPR, self.start(node), |me| {
            me.each(node, |me, field, child| match field {
                Some("body") => me.elements(child, named),
                _ => me.any(child),
            });
        });
    }

    fn elements(&mut self, node: Node<'_>, fields: bool) {
        self.wrap(SyntaxKind::RECORD_EXPR_FIELD_LIST, self.start(node), |me| {
            me.named(node, |me, child| {
                if child.kind() != "keyed_element" {
                    return me.any(child);
                }
                me.wrap(SyntaxKind::RECORD_EXPR_FIELD, me.start(child), |me| {
                    me.each(child, |me, field, part| match (field, part.named_child(0)) {
                        (Some("key"), Some(key)) if fields && key.kind() == "identifier" => me.name(SyntaxKind::NAME_REF, key, SyntaxKind::IDENT),
                        _ => me.any(part),
                    });
                });
            });
        });
    }
}
