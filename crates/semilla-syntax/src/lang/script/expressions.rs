//! The lowering of the expressions, the types, the parameters, and the patterns of JavaScript and
//! TypeScript.

use tree_sitter::Node;

use super::super::lower::Lower;
use super::super::spec::Grammar;
use super::super::{OTHER_EXPR, OTHER_TYPE};
use super::Script;
use crate::rs::SyntaxKind;

impl Grammar for Script {
    fn kind(kind: &str) -> Option<SyntaxKind> {
        Some(match kind {
            "parenthesized_expression" => SyntaxKind::PAREN_EXPR,
            "binary_expression" | "assignment_expression" | "augmented_assignment_expression" => SyntaxKind::BIN_EXPR,
            "unary_expression" | "update_expression" | "spread_element" | "non_null_expression" => SyntaxKind::PREFIX_EXPR,
            "as_expression" | "satisfies_expression" => SyntaxKind::CAST_EXPR,
            "await_expression" => SyntaxKind::AWAIT_EXPR,
            "yield_expression" => SyntaxKind::YIELD_EXPR,
            "sequence_expression" | "instantiation_expression" | "meta_property" | "jsx_expression" => OTHER_EXPR,
            "subscript_expression" => SyntaxKind::INDEX_EXPR,
            "array" => SyntaxKind::ARRAY_EXPR,
            "arguments" => SyntaxKind::ARG_LIST,
            _ => return Lower::<Script>::type_kind(kind),
        })
    }

    fn node(low: &mut Lower<'_, Script>, node: Node<'_>) {
        let at = low.start(node);
        match node.kind() {
            "identifier" | "undefined" => low.path(SyntaxKind::PATH_EXPR, node, SyntaxKind::IDENT),
            "this" => low.path(SyntaxKind::PATH_EXPR, node, SyntaxKind::SELF_KW),
            "super" | "import" => low.path(SyntaxKind::PATH_EXPR, node, SyntaxKind::SUPER_KW),
            "type_identifier" | "predefined_type" => low.path(SyntaxKind::PATH_TYPE, node, SyntaxKind::IDENT),
            "property_identifier" | "private_property_identifier" => low.key(node),
            "shorthand_property_identifier" => {
                low.wrap(SyntaxKind::RECORD_EXPR_FIELD, at, |me| {
                    me.path(SyntaxKind::PATH_EXPR, node, SyntaxKind::IDENT);
                });
            }
            "string" | "regex" | "number" | "true" | "false" | "null" => low.literal(node),
            "template_string" => low.template(
                node,
                "template_substitution",
                (|me: &mut Lower<'_, Script>| me.literal(node), Lower::inside),
            ),
            "member_expression" | "nested_identifier" => low.wrap(SyntaxKind::FIELD_EXPR, at, |me| me.inside(node)),
            "call_expression" => low.call(node),
            "new_expression" => low.wrap(SyntaxKind::CALL_EXPR, at, |me| me.inside(node)),
            "ternary_expression" => low.wrap(SyntaxKind::IF_EXPR, at, |me| {
                me.each(node, |me, field, child| match field {
                    Some("consequence" | "alternative") => me.value_block(child),
                    _ => me.any(child),
                });
            }),
            "arrow_function" => low.wrap(SyntaxKind::CLOSURE_EXPR, at, |me| me.signature(node)),
            "function_expression" | "generator_function" | "function" => low.wrap(SyntaxKind::CLOSURE_EXPR, at, |me| me.signature(node)),
            "class" => low.class(node, SyntaxKind::TRAIT, &[]),
            "object" => low.wrap(SyntaxKind::RECORD_EXPR, at, |me| {
                me.wrap(SyntaxKind::RECORD_EXPR_FIELD_LIST, at, |me| {
                    me.each(node, |me, _, child| me.property(child));
                });
            }),
            "formal_parameters" => low.wrap(SyntaxKind::PARAM_LIST, at, |me| {
                me.named(node, |me, child| me.param(child));
            }),
            "object_type" | "interface_body" => low.wrap(OTHER_TYPE, at, |me| {
                me.wrap(SyntaxKind::ASSOC_ITEM_LIST, at, |me| me.members(node));
            }),
            "decorator" => low.wrap(SyntaxKind::ATTR, at, |me| me.inside(node)),
            "type_annotation" | "asserts_annotation" | "type_predicate_annotation" | "omitting_type_annotation" | "opting_type_annotation" => {
                low.inside(node);
            }
            "jsx_element" => low.element(node),
            "jsx_self_closing_element" | "jsx_opening_element" => low.tag(node),
            "jsx_text" | "html_character_reference" => low.text(node),
            _ if at == low.end(node) => {}
            _ if node.child_count() == 0 => low.leaf_word(node),
            _ if Lower::<Script>::is_statement(node) => low.stmt(node),
            _ => low.wrap(OTHER_EXPR, at, |me| me.inside(node)),
        }
    }
}

impl Lower<'_, Script> {
    /// The kind of a type node.
    fn type_kind(kind: &str) -> Option<SyntaxKind> {
        Some(match kind {
            "union_type"
            | "intersection_type"
            | "conditional_type"
            | "literal_type"
            | "lookup_type"
            | "index_type_query"
            | "type_query"
            | "template_literal_type"
            | "infer_type"
            | "readonly_type"
            | "optional_type"
            | "rest_type"
            | "existential_type"
            | "flow_maybe_type"
            | "type_predicate"
            | "asserts"
            | "this_type"
            | "constructor_type" => OTHER_TYPE,
            "parenthesized_type" => SyntaxKind::PAREN_TYPE,
            "array_type" => SyntaxKind::SLICE_TYPE,
            "tuple_type" => SyntaxKind::TUPLE_TYPE,
            "function_type" => SyntaxKind::FN_PTR_TYPE,
            "generic_type" | "nested_type_identifier" => SyntaxKind::PATH_TYPE,
            "type_arguments" => SyntaxKind::GENERIC_ARG_LIST,
            "type_parameters" => SyntaxKind::GENERIC_PARAM_LIST,
            "type_parameter" => SyntaxKind::TYPE_PARAM,
            "constraint" => SyntaxKind::TYPE_BOUND_LIST,
            _ => return None,
        })
    }

    /// A parameter: its pattern, its type, and its default value.
    pub(super) fn param(&mut self, node: Node<'_>) {
        if !matches!(node.kind(), "required_parameter" | "optional_parameter") {
            self.wrap(SyntaxKind::PARAM, self.start(node), |me| me.pattern(node));
            return;
        }
        self.wrap(SyntaxKind::PARAM, self.start(node), |me| {
            let all = Self::children(node);
            let words: Vec<Node<'_>> = all
                .iter()
                .map(|(_, child)| *child)
                .take_while(|child| matches!(child.kind(), "decorator" | "accessibility_modifier" | "override_modifier" | "readonly"))
                .collect();
            me.lead_nodes(&words);
            all[words.len()..].iter().for_each(|(field, child)| match field {
                Some("pattern" | "name") => me.pattern(*child),
                _ => me.any(*child),
            });
        });
    }

    /// A pattern that binds names.
    pub(super) fn pattern(&mut self, node: Node<'_>) {
        let at = self.start(node);
        match node.kind() {
            "identifier" | "shorthand_property_identifier_pattern" => self.binding(node),
            "assignment_pattern" | "object_assignment_pattern" => {
                let named = node.child_by_field_name("left").is_some_and(|left| left.child_count() == 0);
                self.wrap(if named { SyntaxKind::IDENT_PAT } else { SyntaxKind::PAREN_PAT }, at, |me| {
                    me.each(node, |me, field, child| match field {
                        Some("left") if named => me.definition(child),
                        Some("left") => me.pattern(child),
                        _ => me.any(child),
                    });
                });
            }
            "object_pattern" => self.wrap(SyntaxKind::RECORD_PAT, at, |me| {
                me.wrap(SyntaxKind::RECORD_PAT_FIELD_LIST, at, |me| {
                    me.named(node, |me, child| me.pattern_field(child));
                });
            }),
            "array_pattern" => self.wrap(SyntaxKind::SLICE_PAT, at, |me| {
                me.named(node, |me, child| me.pattern(child));
            }),
            "rest_pattern" => self.wrap(SyntaxKind::REST_PAT, at, |me| {
                me.named(node, |me, child| me.pattern(child));
            }),
            _ => self.any(node),
        }
    }

    fn pattern_field(&mut self, node: Node<'_>) {
        if node.kind() == "rest_pattern" {
            return self.pattern(node);
        }
        self.wrap(SyntaxKind::RECORD_PAT_FIELD, self.start(node), |me| {
            if node.kind() == "pair_pattern" {
                me.each(node, |me, field, child| match field {
                    Some("key") => me.key(child),
                    Some("value") => me.pattern(child),
                    _ => me.leaf(child),
                });
            } else {
                me.pattern(node);
            }
        });
    }

    /// The name of a property at its use.
    fn key(&mut self, node: Node<'_>) {
        match node.kind() {
            "property_identifier" | "private_property_identifier" | "identifier" => self.name(SyntaxKind::NAME_REF, node, SyntaxKind::IDENT),
            _ => self.any(node),
        }
    }

    fn literal(&mut self, node: Node<'_>) {
        let kind = match node.kind() {
            "number" => SyntaxKind::INT_NUMBER,
            "true" => SyntaxKind::TRUE_KW,
            "false" => SyntaxKind::FALSE_KW,
            "null" => SyntaxKind::NULL_KW,
            _ => SyntaxKind::STRING,
        };
        self.wrap(SyntaxKind::LITERAL, self.start(node), |me| me.token(kind, node));
    }

    fn call(&mut self, node: Node<'_>) {
        let at = self.start(node);
        let method = node.child_by_field_name("function").filter(|callee| callee.kind() == "member_expression");
        if let Some(callee) = method.filter(|_| node.child_by_field_name("arguments").is_some_and(|args| args.kind() == "arguments")) {
            return self.wrap(SyntaxKind::METHOD_CALL_EXPR, at, |me| {
                me.inside(callee);
                Self::children(node)
                    .into_iter()
                    .filter(|(field, _)| *field != Some("function"))
                    .for_each(|(_, child)| me.any(child));
            });
        }
        self.wrap(SyntaxKind::CALL_EXPR, at, |me| me.inside(node));
    }

    /// A property of an object literal.
    fn property(&mut self, node: Node<'_>) {
        let at = self.start(node);
        match node.kind() {
            "pair" => self.wrap(SyntaxKind::RECORD_EXPR_FIELD, at, |me| {
                me.each(node, |me, field, child| if field == Some("key") { me.key(child) } else { me.any(child) });
            }),
            "method_definition" => self.function(node, &[]),
            _ => self.any(node),
        }
    }

    /// True for a node that is a statement or a declaration.
    fn is_statement(node: Node<'_>) -> bool {
        node.kind().ends_with("_statement") || node.kind().ends_with("_declaration") || node.kind() == "statement_block"
    }
}
