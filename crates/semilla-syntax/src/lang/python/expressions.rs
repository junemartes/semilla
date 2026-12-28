//! The lowering of the expressions, the parameters, and the patterns of Python.

use tree_sitter::Node;

use super::super::lower::Lower;
use super::super::marks::END;
use super::super::spec::Grammar;
use super::super::{OTHER_EXPR, OTHER_TYPE, THROW};
use super::Python;
use super::statements::Place;
use crate::rs::SyntaxKind;

impl Grammar for Python {
    fn kind(kind: &str) -> Option<SyntaxKind> {
        Some(match kind {
            "parenthesized_expression" => SyntaxKind::PAREN_EXPR,
            "binary_operator" | "comparison_operator" | "boolean_operator" | "augmented_assignment" => SyntaxKind::BIN_EXPR,
            "not_operator" | "unary_operator" | "list_splat" | "dictionary_splat" | "parenthesized_list_splat" => SyntaxKind::PREFIX_EXPR,
            "await" => SyntaxKind::AWAIT_EXPR,
            "yield" => SyntaxKind::YIELD_EXPR,
            "subscript" => SyntaxKind::INDEX_EXPR,
            "list" | "set" => SyntaxKind::ARRAY_EXPR,
            "tuple" | "expression_list" => SyntaxKind::TUPLE_EXPR,
            "argument_list" => SyntaxKind::ARG_LIST,
            "slice" => SyntaxKind::RANGE_EXPR,
            "type_parameter" => SyntaxKind::GENERIC_PARAM_LIST,
            "union_type" | "generic_type" | "member_type" | "constrained_type" | "splat_type" => OTHER_TYPE,
            "return_statement" => SyntaxKind::RETURN_EXPR,
            "raise_statement" => THROW,
            "break_statement" => SyntaxKind::BREAK_EXPR,
            "continue_statement" => SyntaxKind::CONTINUE_EXPR,
            "if_clause" => SyntaxKind::MATCH_GUARD,
            _ => return None,
        })
    }

    fn node(low: &mut Lower<'_, Python>, node: Node<'_>) {
        let at = low.start(node);
        match node.kind() {
            "identifier" => low.path(SyntaxKind::PATH_EXPR, node, SyntaxKind::IDENT),
            "integer" | "float" | "true" | "false" | "none" | "ellipsis" => low.wrap(SyntaxKind::LITERAL, at, |me| {
                let kind = if matches!(node.kind(), "integer" | "float" | "ellipsis") {
                    SyntaxKind::INT_NUMBER
                } else {
                    Lower::<Python>::kind_of(node.kind())
                };
                me.token(kind, node);
            }),
            "decorator" => low.wrap(SyntaxKind::ATTR, at, |me| {
                me.inside(node);
                me.mark(END);
            }),
            "string" => low.string(node),
            "conditional_expression" => low.wrap(SyntaxKind::IF_EXPR, at, |me| {
                let all = Lower::<Python>::children(node);
                all.iter().enumerate().for_each(|(i, (_, child))| match i {
                    0 | 4 => me.wrap(SyntaxKind::BLOCK_EXPR, me.start(*child), |me| {
                        me.wrap(SyntaxKind::STMT_LIST, me.start(*child), |me| me.any(*child));
                    }),
                    _ => me.any(*child),
                });
            }),
            "type" => low.wrap(OTHER_TYPE, at, |me| me.inside(node)),
            "attribute" => low.wrap(SyntaxKind::FIELD_EXPR, at, |me| me.attribute(node)),
            "call" => low.call(node),
            "keyword_argument" => low.wrap(SyntaxKind::RECORD_EXPR_FIELD, at, |me| {
                me.each(node, |me, field, child| match field {
                    Some("name") => me.name(SyntaxKind::NAME_REF, child, SyntaxKind::IDENT),
                    _ => me.any(child),
                });
            }),
            "dictionary" => low.wrap(SyntaxKind::RECORD_EXPR, at, |me| {
                me.wrap(SyntaxKind::RECORD_EXPR_FIELD_LIST, at, |me| me.inside(node));
            }),
            "pair" => low.wrap(SyntaxKind::RECORD_EXPR_FIELD, at, |me| me.inside(node)),
            "lambda" => low.lambda(node),
            "parameters" => low.wrap(SyntaxKind::PARAM_LIST, at, |me| {
                me.named(node, |me, child| me.param(child));
            }),
            "named_expression" => low.wrap(SyntaxKind::LET_EXPR, at, |me| {
                me.each(
                    node,
                    |me, field, child| if field == Some("name") { me.binding(child) } else { me.any(child) },
                );
            }),
            "assignment" => low.wrap(SyntaxKind::BIN_EXPR, at, |me| me.inside(node)),
            "for_in_clause" => low.each(node, |me, field, child| match (field, child.kind()) {
                (Some("left"), _) => me.target(child),
                (_, "async") => me.token(SyntaxKind::BUILTIN_KW, child),
                _ => me.any(child),
            }),
            "as_pattern" | "with_item" => low.each(node, |me, field, child| match field {
                Some("alias") => me.target(child),
                _ => me.any(child),
            }),
            "pattern_list" | "tuple_pattern" | "list_pattern" | "list_splat_pattern" | "dictionary_splat_pattern" => low.target(node),
            "case_clause" => low.wrap(SyntaxKind::MATCH_ARM, at, |me| {
                me.each(node, |me, _, child| match child.kind() {
                    "case_pattern" => me.case_pattern(child),
                    "block" => me.block_expr(child),
                    _ => me.any(child),
                });
            }),
            "block" => low.block_expr(node),
            kind if node.child_count() == 0 => {
                let word = kind.starts_with(|c: char| c.is_alphabetic());
                low.token(if word { SyntaxKind::IDENT } else { Lower::<Python>::kind_of(kind) }, node);
            }
            kind if kind.ends_with("_statement") || kind.ends_with("_definition") => low.statement(node, (&[], None), Place::Block),
            // In an error, the grammar gives a part of a statement with no statement around it.
            "else_clause" | "finally_clause" | "except_clause" | "except_group_clause" => low.compound_part(None, node),
            "elif_clause" | "with_clause" => low.inside(node),
            _ => low.wrap(OTHER_EXPR, at, |me| me.inside(node)),
        }
    }
}

impl Lower<'_, Python> {
    /// A pattern that binds names: the target of an assignment, of a `for`, or of a `with`.
    pub(super) fn target(&mut self, node: Node<'_>) {
        let at = self.start(node);
        let kind = match node.kind() {
            "identifier" => return self.binding(node),
            "pattern_list" | "tuple_pattern" | "tuple" => SyntaxKind::TUPLE_PAT,
            "list_pattern" | "list" => SyntaxKind::SLICE_PAT,
            "list_splat_pattern" | "dictionary_splat_pattern" => SyntaxKind::REST_PAT,
            "as_pattern_target" => return self.each(node, |me, _, child| me.target(child)),
            _ => return self.any(node),
        };
        self.wrap(kind, at, |me| {
            me.named(node, |me, child| me.target(child));
        });
    }

    fn param(&mut self, node: Node<'_>) {
        self.wrap(SyntaxKind::PARAM, self.start(node), |me| match node.kind() {
            "typed_parameter" | "default_parameter" | "typed_default_parameter" => {
                me.each(node, |me, field, child| match field {
                    Some("type" | "value") => me.any(child),
                    _ if child.is_named() => me.target(child),
                    _ => me.leaf(child),
                });
            }
            "keyword_separator" | "positional_separator" => me.tokens(node),
            _ => me.target(node),
        });
    }

    /// The pattern of a `case`.
    fn case_pattern(&mut self, node: Node<'_>) {
        let at = self.start(node);
        let kind = match node.kind() {
            "case_pattern" => {
                let all = Self::children(node);
                if self.source(node) == "_" {
                    return self.wrap(SyntaxKind::WILDCARD_PAT, at, |me| me.token(SyntaxKind::UNDERSCORE, node));
                }
                return match all.as_slice() {
                    [(_, one)] => self.case_pattern(*one),
                    _ => self.wrap(SyntaxKind::PAREN_PAT, at, |me| all.iter().for_each(|(_, child)| me.case_pattern(*child))),
                };
            }
            // One name with no `.` binds the value.
            "dotted_name" if node.child_count() == 1 => {
                return self.each(node, |me, _, child| me.binding(child));
            }
            "identifier" => return self.binding(node),
            "union_pattern" => SyntaxKind::OR_PAT,
            "list_pattern" => SyntaxKind::SLICE_PAT,
            "tuple_pattern" => SyntaxKind::TUPLE_PAT,
            "class_pattern" => SyntaxKind::TUPLE_STRUCT_PAT,
            "splat_pattern" => SyntaxKind::REST_PAT,
            "dict_pattern" => {
                return self.wrap(SyntaxKind::RECORD_PAT, at, |me| {
                    me.wrap(SyntaxKind::RECORD_PAT_FIELD_LIST, at, |me| me.case_parts(node));
                });
            }
            "keyword_pattern" => SyntaxKind::RECORD_PAT_FIELD,
            "as_pattern" => SyntaxKind::PAREN_PAT,
            _ if node.is_named() => return self.wrap(SyntaxKind::LITERAL_PAT, at, |me| me.any(node)),
            _ => return self.leaf(node),
        };
        self.wrap(kind, at, |me| {
            if matches!(node.kind(), "class_pattern" | "keyword_pattern") {
                // The class and the name of the field are uses, not bindings.
                let all = Self::children(node);
                all.iter().enumerate().for_each(|(i, (_, child))| match (i, child.kind()) {
                    (0, "identifier") => me.name(SyntaxKind::NAME_REF, *child, SyntaxKind::IDENT),
                    (0, _) => me.wrap(SyntaxKind::PATH, me.start(*child), |me| me.dotted(*child)),
                    _ => me.case_pattern(*child),
                });
            } else {
                me.case_parts(node);
            }
        });
    }

    fn case_parts(&mut self, node: Node<'_>) {
        self.each(node, |me, _, child| me.case_pattern(child));
    }

    /// A string: one literal, or a template when it has embedded expressions.
    fn string(&mut self, node: Node<'_>) {
        let (at, end) = (self.start(node), self.end(node));
        let plain = |me: &mut Self| me.wrap(SyntaxKind::LITERAL, at, |me| me.literal_gap(end));
        self.template(node, "interpolation", (plain, Self::interpolation));
    }

    /// `{x!r:>{width}}`: the text after the expression is text of the string. The debug form
    /// `{x = }` prints its own text, so all its bytes are text.
    fn interpolation(&mut self, node: Node<'_>) {
        let all = Self::children(node);
        if all.iter().any(|(_, child)| child.kind() == "=") {
            return self.literal_gap(self.end(node));
        }
        for (_, child) in all {
            if matches!(child.kind(), "format_specifier" | "type_conversion") {
                self.literal_gap(self.end(child));
            } else {
                self.any(child);
            }
        }
    }

    /// `a.b`: the name after the `.` is the name of a member.
    fn attribute(&mut self, node: Node<'_>) {
        self.each(node, |me, field, child| match field {
            Some("attribute") => me.name(SyntaxKind::NAME_REF, child, SyntaxKind::IDENT),
            _ => me.any(child),
        });
    }

    fn call(&mut self, node: Node<'_>) {
        let at = self.start(node);
        let callee = node.child_by_field_name("function").filter(|callee| callee.kind() == "attribute");
        let list = node.child_by_field_name("arguments").is_some_and(|args| args.kind() == "argument_list");
        match callee.filter(|_| list) {
            Some(callee) => self.wrap(SyntaxKind::METHOD_CALL_EXPR, at, |me| {
                me.attribute(callee);
                Self::children(node)
                    .into_iter()
                    .filter(|(field, _)| *field != Some("function"))
                    .for_each(|(_, child)| me.any(child));
            }),
            None => self.wrap(SyntaxKind::CALL_EXPR, at, |me| me.inside(node)),
        }
    }

    /// `lambda a: e`: the word is in the list of the parameters, so the list is never empty.
    fn lambda(&mut self, node: Node<'_>) {
        let at = self.start(node);
        self.wrap(SyntaxKind::CLOSURE_EXPR, at, |me| {
            let all = Self::children(node);
            me.wrap(SyntaxKind::PARAM_LIST, at, |me| {
                all.iter().take_while(|(_, child)| child.kind() != ":").for_each(|(_, child)| {
                    if child.is_named() {
                        me.named(*child, |me, child| me.param(child));
                    } else {
                        me.leaf(*child);
                    }
                });
            });
            all.iter()
                .skip_while(|(_, child)| child.kind() != ":")
                .for_each(|(_, child)| me.any(*child));
        });
    }
}
