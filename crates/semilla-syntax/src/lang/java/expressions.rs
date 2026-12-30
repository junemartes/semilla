//! The lowering of the expressions, the types, and the patterns of Java.

use tree_sitter::Node;

use super::super::braces::Braces;
use super::super::lower::Lower;
use super::super::spec::Grammar;
use super::super::{OTHER_EXPR, OTHER_TYPE};
use super::Java;
use crate::rs::SyntaxKind;

impl Grammar for Java {
    fn kind(kind: &str) -> Option<SyntaxKind> {
        Some(match kind {
            "parenthesized_expression" => SyntaxKind::PAREN_EXPR,
            "binary_expression" | "assignment_expression" => SyntaxKind::BIN_EXPR,
            "unary_expression" | "update_expression" => SyntaxKind::PREFIX_EXPR,
            "cast_expression" => SyntaxKind::CAST_EXPR,
            "array_access" => SyntaxKind::INDEX_EXPR,
            "array_initializer" | "element_value_array_initializer" => SyntaxKind::ARRAY_EXPR,
            "array_creation_expression" | "method_reference" | "class_literal" | "template_expression" => OTHER_EXPR,
            "argument_list" | "annotation_argument_list" => SyntaxKind::ARG_LIST,
            "annotation" | "marker_annotation" => SyntaxKind::ATTR,
            "guard" => SyntaxKind::MATCH_GUARD,
            "formal_parameters" => SyntaxKind::PARAM_LIST,
            "generic_type" | "scoped_type_identifier" => SyntaxKind::PATH_TYPE,
            "array_type" => SyntaxKind::SLICE_TYPE,
            "type_arguments" => SyntaxKind::GENERIC_ARG_LIST,
            "type_parameters" => SyntaxKind::GENERIC_PARAM_LIST,
            "type_bound" | "type_list" => SyntaxKind::TYPE_BOUND_LIST,
            "wildcard" | "annotated_type" | "catch_type" | "superclass" | "super_interfaces" | "extends_interfaces" | "permits" => OTHER_TYPE,
            _ => return None,
        })
    }

    fn node(low: &mut Lower<'_, Java>, node: Node<'_>) {
        let at = low.start(node);
        match node.kind() {
            "identifier" => low.path(SyntaxKind::PATH_EXPR, node, SyntaxKind::IDENT),
            "this" => low.path(SyntaxKind::PATH_EXPR, node, SyntaxKind::SELF_KW),
            "super" => low.path(SyntaxKind::PATH_EXPR, node, SyntaxKind::SUPER_KW),
            "type_identifier" | "integral_type" | "floating_point_type" | "boolean_type" | "void_type" => {
                low.path(SyntaxKind::PATH_TYPE, node, SyntaxKind::IDENT);
            }
            "scoped_identifier" => low.wrap(SyntaxKind::PATH_EXPR, at, |me| me.scoped(node)),
            "throws" => low.wrap(OTHER_TYPE, at, |me| me.clause(node)),
            "string_literal" => low.literal(node, SyntaxKind::STRING),
            "character_literal" => low.literal(node, SyntaxKind::CHAR),
            "true" => low.literal(node, SyntaxKind::TRUE_KW),
            "false" => low.literal(node, SyntaxKind::FALSE_KW),
            "null_literal" => low.literal(node, SyntaxKind::NULL_KW),
            kind if kind.ends_with("_literal") => low.literal(node, SyntaxKind::INT_NUMBER),
            "field_access" => low.wrap(SyntaxKind::FIELD_EXPR, at, |me| me.member(node)),
            "method_invocation" => {
                let method = node.child_by_field_name("object").is_some();
                low.wrap(if method { SyntaxKind::METHOD_CALL_EXPR } else { SyntaxKind::CALL_EXPR }, at, |me| {
                    if method { me.member(node) } else { me.inside(node) }
                });
            }
            "object_creation_expression" => low.wrap(SyntaxKind::CALL_EXPR, at, |me| me.inside(node)),
            "explicit_constructor_invocation" => low.keyword(node, SyntaxKind::CALL_EXPR, |me, _, child| me.any(child)),
            "class_body" => low.wrap(SyntaxKind::ASSOC_ITEM_LIST, at, |me| me.members(node)),
            "ternary_expression" => low.ternary(node),
            "switch_expression" => low.control(node, None),
            "lambda_expression" => low.wrap(SyntaxKind::CLOSURE_EXPR, at, |me| me.lambda(node)),
            "instanceof_expression" => low.wrap(SyntaxKind::BIN_EXPR, at, |me| {
                me.each(node, |me, field, child| match field {
                    Some("name" | "pattern") => me.pattern(child),
                    _ => me.any(child),
                });
            }),
            "element_value_pair" => low.wrap(SyntaxKind::RECORD_EXPR_FIELD, at, |me| {
                me.each(node, |me, field, child| match field {
                    Some("key") => me.name(SyntaxKind::NAME_REF, child, SyntaxKind::IDENT),
                    _ => me.any(child),
                });
            }),
            "formal_parameter" | "spread_parameter" | "receiver_parameter" => low.param(node),
            "type_parameter" => low.wrap(SyntaxKind::TYPE_PARAM, at, |me| {
                me.named(node, |me, child| match child.kind() {
                    "type_identifier" | "identifier" => me.name(SyntaxKind::NAME, child, SyntaxKind::IDENT),
                    _ => me.any(child),
                });
            }),
            "type_list" | "modifiers" | "dimensions" | "dimensions_expr" => low.inside(node),
            _ if at == low.end(node) => {}
            _ if node.child_count() == 0 => low.leaf_word(node),
            kind if kind.ends_with("_statement") || kind.ends_with("_declaration") || kind == "block" => Java::stmt(low, node),
            _ => low.wrap(OTHER_EXPR, at, |me| me.inside(node)),
        }
    }
}

impl Lower<'_, Java> {
    /// `a.b` and `a.b(…)`: the name after the `.` is the name of a member.
    fn member(&mut self, node: Node<'_>) {
        self.each(node, |me, field, child| match (field, child.kind()) {
            (Some("field" | "name"), "identifier") => me.name(SyntaxKind::NAME_REF, child, SyntaxKind::IDENT),
            _ => me.any(child),
        });
    }

    fn lambda(&mut self, node: Node<'_>) {
        self.each(node, |me, field, child| match (field, child.kind()) {
            (Some("parameters"), "identifier") => me.wrap(SyntaxKind::PARAM_LIST, me.start(child), |me| me.param(child)),
            (Some("parameters"), "inferred_parameters") => {
                me.wrap(SyntaxKind::PARAM_LIST, me.start(child), |me| me.named(child, Lower::param));
            }
            (Some("body"), "block") => me.block(child),
            _ => me.any(child),
        });
    }

    fn param(&mut self, node: Node<'_>) {
        self.wrap(SyntaxKind::PARAM, self.start(node), |me| match node.kind() {
            "identifier" => me.binding(node),
            _ => me.each(node, |me, field, child| match (field, child.kind()) {
                (Some("name"), _) | (_, "variable_declarator") => me.pattern(child),
                _ => me.any(child),
            }),
        });
    }

    /// A pattern that binds names.
    pub(super) fn pattern(&mut self, node: Node<'_>) {
        let at = self.start(node);
        match node.kind() {
            "identifier" => self.binding(node),
            "underscore_pattern" => self.wrap(SyntaxKind::WILDCARD_PAT, at, |me| me.leaf_word(node)),
            "variable_declarator" => self.each(node, |me, _, child| me.pattern(child)),
            "type_pattern" | "record_pattern_component" => self.wrap(SyntaxKind::PAREN_PAT, at, |me| me.typed(node)),
            "record_pattern" => self.wrap(SyntaxKind::TUPLE_STRUCT_PAT, at, |me| {
                me.each(node, |me, _, child| match child.kind() {
                    "record_pattern_body" => me.named(child, Lower::pattern),
                    // `Point(var x) p`, and the name of a type with no arguments.
                    "identifier" if me.source(node).trim_end().ends_with(me.source(child)) => me.pattern(child),
                    "identifier" => me.path(SyntaxKind::PATH_TYPE, child, SyntaxKind::IDENT),
                    _ => me.any(child),
                });
            }),
            "catch_formal_parameter" => self.typed(node),
            _ => self.any(node),
        }
    }

    /// The type of a binding and its name.
    fn typed(&mut self, node: Node<'_>) {
        self.each(node, |me, _, child| match child.kind() {
            "identifier" | "underscore_pattern" => me.pattern(child),
            _ => me.any(child),
        });
    }
}
