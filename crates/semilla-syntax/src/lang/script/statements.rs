//! The lowering of the statements and the declarations of JavaScript and TypeScript. The
//! expressions, the types, and the patterns are in `expressions.rs`.

use tree_sitter::Node;

use super::super::braces::Braces;
use super::super::lower::Lower;
use super::super::marks::END;
use super::Script;
use crate::rs::SyntaxKind;

impl Braces for Script {
    const BLOCKS: &'static [&'static str] = &["statement_block"];
    const ATTRIBUTES: &'static [&'static str] = &["decorator"];

    fn stmt(low: &mut Lower<'_, Script>, node: Node<'_>) {
        low.led(node, &[]);
    }

    fn pattern(low: &mut Lower<'_, Script>, node: Node<'_>) {
        low.pattern(node);
    }

    fn part(low: &mut Lower<'_, Script>, field: Option<&str>, node: Node<'_>) {
        match (field, node.kind()) {
            (_, "switch_body") => low.arms(node, Lower::arm),
            (Some("left"), _) if node.parent().is_some_and(|parent| parent.child_by_field_name("kind").is_some()) => low.pattern(node),
            (Some("initializer"), "lexical_declaration" | "variable_declaration") => low.variable(node, &[]),
            (Some("initializer" | "condition"), "expression_statement" | "empty_statement") => low.leaf_or_children(node),
            _ => low.control_part(field, node),
        }
    }
}

impl Lower<'_, Script> {
    /// A statement or an item. `lead` holds the nodes of an `export` and the decorators around
    /// it.
    fn led(&mut self, node: Node<'_>, lead: &[Node<'_>]) {
        let at = lead.first().map_or_else(|| self.start(node), |first| self.start(*first));
        match node.kind() {
            "export_statement" => self.export(node, lead),
            "ambient_declaration" => match Self::children(node).split_last() {
                Some(((_, inner), head)) if inner.is_named() => {
                    let lead: Vec<Node<'_>> = lead.iter().copied().chain(head.iter().map(|(_, node)| *node)).collect();
                    self.led(*inner, &lead);
                }
                _ => self.plain(node, lead),
            },
            "function_declaration" | "generator_function_declaration" | "function_signature" => self.function(node, lead),
            "class_declaration" | "abstract_class_declaration" | "interface_declaration" => self.class(node, SyntaxKind::TRAIT, lead),
            "enum_declaration" => self.class(node, SyntaxKind::ENUM, lead),
            "module" | "internal_module" => self.class(node, SyntaxKind::MODULE, lead),
            "type_alias_declaration" => self.alias(node, lead),
            "lexical_declaration" | "variable_declaration" => self.variable(node, lead),
            "import_statement" | "import_alias" => self.import(node, lead),
            "expression_statement" if Self::is_namespace(node) => {
                let inner = Self::children(node)[0].1;
                self.class(inner, SyntaxKind::MODULE, lead);
                self.gap_mark(node);
            }
            "expression_statement" if Self::is_assigned_function(node) => self.assigned_function(node),
            "statement_block" => self.wrap(SyntaxKind::EXPR_STMT, at, |me| me.block(node)),
            // The mark after a block that took the place of a statement is no statement.
            "empty_statement" if self.text[at..].starts_with(END) => self.gap(self.end(node)),
            "empty_statement" => self.wrap(SyntaxKind::EXPR_STMT, at, |me| me.leaf_or_children(node)),
            "hash_bang_line" => self.token(SyntaxKind::SHEBANG, node),
            "ERROR" => self.any(node),
            _ => self.plain(node, lead),
        }
    }

    /// True for the statement `namespace A { … }`, which the grammar reads as an expression.
    fn is_namespace(node: Node<'_>) -> bool {
        node.child(0).is_some_and(|inner| inner.kind() == "internal_module")
    }

    /// True for `exports.run = function () { … }` at the top level of a module: a property with a
    /// function or a class of its own.
    fn is_assigned_function(node: Node<'_>) -> bool {
        let is_function = |inner: Node<'_>| {
            let part = |field: &str| inner.child_by_field_name(field).map_or("", |part| part.kind());
            let is_property = inner.kind() == "assignment_expression" && part("left") == "member_expression";
            is_property && matches!(part("right"), "function_expression" | "generator_function" | "arrow_function" | "class")
        };
        Self::is_top_level(node) && node.child(0).is_some_and(is_function)
    }

    /// The property is a `CONST` with the name after the last `.`, as `const run = function () { … }` is.
    fn assigned_function(&mut self, node: Node<'_>) {
        self.wrap(SyntaxKind::CONST, self.start(node), |me| {
            me.each(node, |me, _, child| match child.kind() {
                "assignment_expression" => me.each(child, |me, field, part| match field {
                    Some("left") => me.each(part, |me, field, name| match field {
                        Some("property") => me.definition(name),
                        _ => me.any(name),
                    }),
                    _ => me.any(part),
                }),
                _ => me.any(child),
            });
        });
    }

    fn gap_mark(&mut self, node: Node<'_>) {
        if Self::children(node).last().is_some_and(|(_, last)| last.kind() == ";") {
            self.gap(self.end(node));
        }
        self.mark(END);
    }

    fn leaf_or_children(&mut self, node: Node<'_>) {
        if node.child_count() == 0 {
            self.leaf(node);
        } else {
            self.each(node, |me, _, child| me.any(child));
        }
    }

    fn export(&mut self, node: Node<'_>, lead: &[Node<'_>]) {
        let all = Self::children(node);
        if let Some(k) = all.iter().position(|(field, _)| *field == Some("declaration")) {
            let words: Vec<Node<'_>> = lead.iter().copied().chain(all[..k].iter().map(|(_, node)| *node)).collect();
            self.led(all[k].1, &words);
            return;
        }
        let names = all
            .iter()
            .any(|(field, child)| *field == Some("source") || matches!(child.kind(), "export_clause" | "namespace_export" | "*"));
        if names {
            self.import(node, lead);
        } else {
            self.plain(node, lead);
        }
    }

    /// A function, a method, or a signature: a `FN`.
    pub(super) fn function(&mut self, node: Node<'_>, lead: &[Node<'_>]) {
        self.open_led(SyntaxKind::FN, node, lead);
        self.signature(node);
        // A mark after a body took the place of an other statement: it ends no function.
        if node.child_by_field_name("body").is_none() {
            self.mark(END);
        }
        self.close();
    }

    pub(super) fn signature(&mut self, node: Node<'_>) {
        self.each(node, |me, field, child| match (field, child.kind()) {
            (Some("name"), _) => me.definition(child),
            (Some("return_type"), _) => me.wrap(SyntaxKind::RET_TYPE, me.start(child), |me| me.inside(child)),
            (Some("body"), "statement_block") => me.block(child),
            (Some("parameter"), _) => me.wrap(SyntaxKind::PARAM_LIST, me.start(child), |me| me.param(child)),
            _ => me.any(child),
        });
    }

    /// The name of a declaration.
    pub(super) fn definition(&mut self, node: Node<'_>) {
        if node.is_error() {
            self.any(node);
        } else if node.child_count() == 0 {
            let kind = if node.kind() == "number" {
                SyntaxKind::INT_NUMBER
            } else {
                SyntaxKind::IDENT
            };
            self.name(SyntaxKind::NAME, node, kind);
        } else {
            self.wrap(SyntaxKind::NAME, self.start(node), |me| match node.kind() {
                "string" => me.token(SyntaxKind::STRING, node),
                "nested_identifier" => me.token(SyntaxKind::IDENT, node),
                _ => me.inside(node),
            });
        }
    }

    /// A class, an interface, an enum, or a namespace.
    pub(super) fn class(&mut self, node: Node<'_>, kind: SyntaxKind, lead: &[Node<'_>]) {
        self.open_led(kind, node, lead);
        self.each(node, |me, field, child| match (field, child.kind()) {
            (Some("name"), _) => me.definition(child),
            (Some("body"), "enum_body") => me.enum_body(child),
            (Some("body"), "statement_block") => me.wrap(SyntaxKind::ITEM_LIST, me.start(child), |me| me.members(child)),
            (Some("body"), _) => me.wrap(SyntaxKind::ASSOC_ITEM_LIST, me.start(child), |me| me.members(child)),
            _ => me.any(child),
        });
        self.close();
    }

    fn enum_body(&mut self, node: Node<'_>) {
        self.wrap(SyntaxKind::VARIANT_LIST, self.start(node), |me| {
            me.each(node, |me, _, child| match child.kind() {
                "enum_assignment" => me.wrap(SyntaxKind::VARIANT, me.start(child), |me| me.signature(child)),
                _ if child.is_named() => me.wrap(SyntaxKind::VARIANT, me.start(child), |me| me.definition(child)),
                _ => me.leaf(child),
            });
        });
    }

    /// The members of a body: each one with its decorators and its separator.
    pub(super) fn members(&mut self, node: Node<'_>) {
        let mut lead: Vec<Node<'_>> = Vec::new();
        self.each(node, |me, _, child| match child.kind() {
            "decorator" => lead.push(child),
            // The mark after a member with a body took the place of an other member.
            ";" if me.text[me.start(child)..].starts_with(END) => me.gap(me.end(child)),
            "{" | "}" | "," | ";" => me.leaf(child),
            _ => me.member(child, &std::mem::take(&mut lead)),
        });
    }

    fn member(&mut self, node: Node<'_>, lead: &[Node<'_>]) {
        let at = lead.first().map_or_else(|| self.start(node), |first| self.start(*first));
        let kind = match node.kind() {
            "method_definition" | "method_signature" | "abstract_method_signature" | "call_signature" | "construct_signature" => SyntaxKind::FN,
            "field_definition" | "public_field_definition" | "property_signature" | "index_signature" => SyntaxKind::RECORD_FIELD,
            "class_static_block" => SyntaxKind::EXPR_STMT,
            _ => return self.led(node, lead),
        };
        self.open(kind, at);
        self.lead_nodes(lead);
        if kind == SyntaxKind::EXPR_STMT {
            self.each(node, |me, _, child| {
                if child.kind() == "statement_block" {
                    me.block(child);
                } else {
                    me.leaf(child);
                }
            });
        } else {
            self.field(node);
        }
        // The `;` after a member with no body, written or given by the layout, is a part of it.
        if node.child_by_field_name("body").is_none() {
            match node.next_sibling().filter(|next| next.kind() == ";") {
                Some(semi) => self.token(SyntaxKind::SEMICOLON, semi),
                None => self.mark(END),
            }
        }
        self.close();
    }

    fn field(&mut self, node: Node<'_>) {
        if node.kind() == "field_definition" {
            self.each(node, |me, field, child| {
                if field == Some("property") {
                    me.definition(child);
                } else {
                    me.any(child);
                }
            });
        } else {
            self.signature(node);
        }
    }

    fn alias(&mut self, node: Node<'_>, lead: &[Node<'_>]) {
        self.open_led(SyntaxKind::TYPE_ALIAS, node, lead);
        self.signature(node);
        self.close();
    }

    /// `const a = …`: at the top level of a module, one name is a `CONST`; each other
    /// declaration is a `LET_STMT`.
    fn variable(&mut self, node: Node<'_>, lead: &[Node<'_>]) {
        let at = lead.first().map_or_else(|| self.start(node), |first| self.start(*first));
        let parts = Self::children(node);
        let single = || {
            let mut all = parts.iter().filter(|(_, child)| child.kind() == "variable_declarator");
            let name = all.next().and_then(|(_, child)| child.child_by_field_name("name"));
            all.next().is_none() && name.is_some_and(|name| name.kind() == "identifier")
        };
        let item = Self::is_top_level(node) && single();
        self.open(if item { SyntaxKind::CONST } else { SyntaxKind::LET_STMT }, at);
        self.lead_nodes(lead);
        self.each(node, |me, _, child| match child.kind() {
            "variable_declarator" => me.each(child, |me, field, part| match field {
                Some("name") if item => me.definition(part),
                Some("name") => me.pattern(part),
                _ => me.any(part),
            }),
            _ => me.any(child),
        });
        self.close();
    }

    /// `import … from "x"` and `export { … } from "x"`: a `USE`.
    fn import(&mut self, node: Node<'_>, lead: &[Node<'_>]) {
        self.open_led(SyntaxKind::USE, node, lead);
        if node.kind() == "import_alias" {
            self.assigned_import(node);
        } else {
            self.each(node, |me, _, child| match child.kind() {
                "import_clause" => me.import_clause(child),
                "import_require_clause" => me.assigned_import(child),
                "export_clause" => me.import_names(child),
                "namespace_export" => me.use_tree(child),
                _ => me.any(child),
            });
        }
        self.close();
    }

    /// `a = require("b")` or `a = b.c` after an `import`: the name before the `=` is the new name.
    fn assigned_import(&mut self, node: Node<'_>) {
        let all = Self::children(node);
        let equals = all.iter().position(|(_, child)| child.kind() == "=").unwrap_or(all.len());
        for (at, (_, child)) in all.iter().enumerate() {
            if at < equals && child.kind() == "identifier" {
                self.import_name(*child);
            } else {
                self.any(*child);
            }
        }
    }

    /// A new name with no old name beside it.
    fn import_name(&mut self, node: Node<'_>) {
        let at = self.start(node);
        self.wrap(SyntaxKind::USE_TREE, at, |me| me.wrap(SyntaxKind::RENAME, at, |me| me.definition(node)));
    }

    fn import_clause(&mut self, node: Node<'_>) {
        self.each(node, |me, _, child| match child.kind() {
            "named_imports" => me.import_names(child),
            "identifier" => me.import_name(child),
            "namespace_import" => me.use_tree(child),
            _ => me.leaf(child),
        });
    }

    fn import_names(&mut self, node: Node<'_>) {
        self.wrap(SyntaxKind::USE_TREE_LIST, self.start(node), |me| {
            me.each(node, |me, _, child| match child.kind() {
                "import_specifier" | "export_specifier" => me.use_tree(child),
                _ => me.leaf(child),
            });
        });
    }

    /// One imported name with its new name: `a`, `a as b`, `* as b`.
    fn use_tree(&mut self, node: Node<'_>) {
        self.wrap(SyntaxKind::USE_TREE, self.start(node), |me| {
            let all = Self::children(node);
            let new = all.iter().position(|(_, child)| child.kind() == "as").unwrap_or(all.len());
            all[..new].iter().for_each(|(_, child)| {
                if child.is_named() {
                    me.import_path(*child);
                } else {
                    me.leaf(*child);
                }
            });
            if let Some((_, first)) = all.get(new) {
                me.wrap(SyntaxKind::RENAME, me.start(*first), |me| {
                    me.leaf(*first);
                    all[new + 1..].iter().for_each(|(_, child)| me.definition(*child));
                });
            }
        });
    }

    fn import_path(&mut self, node: Node<'_>) {
        let kind = if node.kind() == "string" {
            SyntaxKind::STRING
        } else {
            SyntaxKind::IDENT
        };
        self.path_of(node, kind);
    }

    /// True for a declaration of a module: its parents are the program, an `export`, a `declare`,
    /// or the body of a namespace.
    fn is_top_level(node: Node<'_>) -> bool {
        let wrapper = |node: &Node<'_>| matches!(node.kind(), "export_statement" | "ambient_declaration");
        let outer = std::iter::successors(node.parent(), Node::parent).find(|node| !wrapper(node));
        let module = |node: Node<'_>| node.parent().is_some_and(|parent| matches!(parent.kind(), "module" | "internal_module"));
        outer.is_some_and(|outer| outer.kind() == "program" || (outer.kind() == "statement_block" && module(outer)))
    }
}
