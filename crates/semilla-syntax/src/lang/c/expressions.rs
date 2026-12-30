//! The lowering of the expressions and the types of C and C++.

use tree_sitter::Node;

use super::super::braces::Braces;
use super::super::lower::Lower;
use super::super::spec::Grammar;
use super::super::{OTHER_EXPR, OTHER_TYPE};
use super::CFamily;
use crate::rs::SyntaxKind;

impl Grammar for CFamily {
    /// A macro as a statement needs no `;`: `for_each(a, list) { … }`.
    fn allows(node: Node<'_>) -> bool {
        let call = node.prev_sibling().filter(|_| node.is_missing() && node.kind() == ";");
        call.is_some_and(|call| matches!(call.kind(), "call_expression" | "identifier"))
    }

    fn kind(kind: &str) -> Option<SyntaxKind> {
        Some(match kind {
            "parenthesized_expression" => SyntaxKind::PAREN_EXPR,
            "binary_expression" | "assignment_expression" => SyntaxKind::BIN_EXPR,
            "unary_expression" | "update_expression" | "pointer_expression" | "delete_expression" => SyntaxKind::PREFIX_EXPR,
            "cast_expression" => SyntaxKind::CAST_EXPR,
            "subscript_expression" => SyntaxKind::INDEX_EXPR,
            "field_expression" => SyntaxKind::FIELD_EXPR,
            "new_expression" => SyntaxKind::CALL_EXPR,
            "sizeof_expression" | "comma_expression" | "concatenated_string" | "fold_expression" | "preproc_defined" => OTHER_EXPR,
            "co_await_expression" => SyntaxKind::AWAIT_EXPR,
            "argument_list" | "lambda_capture_specifier" => SyntaxKind::ARG_LIST,
            "initializer_pair" => SyntaxKind::RECORD_EXPR_FIELD,
            "parameter_list" => SyntaxKind::PARAM_LIST,
            "template_argument_list" => SyntaxKind::GENERIC_ARG_LIST,
            "template_parameter_list" => SyntaxKind::GENERIC_PARAM_LIST,
            "type_descriptor" | "decltype" | "placeholder_type_specifier" | "sized_type_specifier" | "dependent_type" => OTHER_TYPE,
            "attribute_declaration" | "attribute_specifier" => SyntaxKind::ATTR,
            _ => return None,
        })
    }

    fn node(low: &mut Lower<'_, CFamily>, node: Node<'_>) {
        let at = low.start(node);
        match node.kind() {
            "identifier" => low.path(SyntaxKind::PATH_EXPR, node, SyntaxKind::IDENT),
            "this" => low.path(SyntaxKind::PATH_EXPR, node, SyntaxKind::SELF_KW),
            "type_identifier" | "primitive_type" => low.path(SyntaxKind::PATH_TYPE, node, SyntaxKind::IDENT),
            "field_identifier" | "namespace_identifier" => low.name(SyntaxKind::NAME_REF, node, SyntaxKind::IDENT),
            "qualified_identifier" | "template_function" => low.wrap(SyntaxKind::PATH_EXPR, at, |me| me.scoped(node)),
            "template_type" => low.wrap(SyntaxKind::PATH_TYPE, at, |me| me.scoped(node)),
            "string_literal" | "raw_string_literal" | "system_lib_string" => low.literal(node, SyntaxKind::STRING),
            "char_literal" => low.literal(node, SyntaxKind::CHAR),
            "number_literal" | "user_defined_literal" => low.literal(node, SyntaxKind::INT_NUMBER),
            "true" => low.literal(node, SyntaxKind::TRUE_KW),
            "false" => low.literal(node, SyntaxKind::FALSE_KW),
            "null" => low.literal(node, SyntaxKind::NULL_KW),
            "storage_class_specifier" | "type_qualifier" | "virtual_specifier" if node.named_child_count() == 0 => {
                low.token(SyntaxKind::BUILTIN_KW, node);
            }
            "call_expression" => low.call(node, ("field_expression", "argument_list"), Lower::inside),
            "conditional_expression" => low.ternary(node),
            "base_class_clause" | "field_initializer_list" => low.wrap(OTHER_TYPE, at, |me| me.clause(node)),
            "lambda_expression" => low.wrap(SyntaxKind::CLOSURE_EXPR, at, |me| me.lambda(node)),
            "compound_literal_expression" => low.wrap(SyntaxKind::RECORD_EXPR, at, |me| {
                me.each(
                    node,
                    |me, field, child| if field == Some("value") { me.elements(child) } else { me.any(child) },
                );
            }),
            "initializer_list" => low.wrap(SyntaxKind::RECORD_EXPR, at, |me| me.elements(node)),
            "struct_specifier" | "class_specifier" | "union_specifier" | "enum_specifier" => {
                if node.child_by_field_name("body").is_some() {
                    low.class(node, &[], false);
                } else {
                    low.wrap(OTHER_TYPE, at, |me| me.inside(node));
                }
            }
            "parameter_declaration" | "optional_parameter_declaration" | "variadic_parameter_declaration" => low.wrap(SyntaxKind::PARAM, at, |me| {
                me.each(node, |me, field, child| match field {
                    Some("declarator") if !child.kind().starts_with("abstract_") => me.bound(child),
                    _ => me.any(child),
                });
            }),
            "type_parameter_declaration" | "optional_type_parameter_declaration" | "variadic_type_parameter_declaration" => {
                low.wrap(SyntaxKind::TYPE_PARAM, at, |me| me.type_param(node));
            }
            "init_declarator" | "structured_binding_declarator" => low.bound(node),
            _ if at == low.end(node) => {}
            _ if node.child_count() == 0 => low.leaf_word(node),
            kind if kind.ends_with("_statement") || kind.ends_with("_declaration") || kind == "declaration" || kind.starts_with("preproc_") => {
                CFamily::stmt(low, node);
            }
            _ => low.wrap(OTHER_EXPR, at, |me| me.inside(node)),
        }
    }
}

impl Lower<'_, CFamily> {
    fn elements(&mut self, node: Node<'_>) {
        self.wrap(SyntaxKind::RECORD_EXPR_FIELD_LIST, self.start(node), |me| me.inside(node));
    }

    /// `[a](int b) { … }`: the declarator holds the parameters.
    fn lambda(&mut self, node: Node<'_>) {
        self.each(node, |me, field, child| match field {
            Some("declarator") => me.inside(child),
            Some("body") => me.block(child),
            _ => me.any(child),
        });
    }

    fn type_param(&mut self, node: Node<'_>) {
        self.each(node, |me, field, child| match (field, child.kind()) {
            (Some("default_type"), _) => me.any(child),
            (_, "type_identifier") => me.name(SyntaxKind::NAME, child, SyntaxKind::IDENT),
            _ => me.any(child),
        });
    }
}
