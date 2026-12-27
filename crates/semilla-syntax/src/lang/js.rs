//! The lowering of the statements and the declarations of JavaScript and TypeScript. The
//! expressions, the types, and the patterns are in `jsexpr.rs`.

use tree_sitter::Node;

use super::lower::Lower;
use super::marks::{self, END};
use super::{Lang, OTHER_EXPR, Parsed, THROW, TRY_STMT};
use crate::rs::SyntaxKind;

impl Lower<'_> {
    /// The tree of a marked JavaScript or TypeScript text.
    pub(super) fn script(lang: Lang, marked: &str) -> Parsed {
        // A mark has the length of its character, so each byte keeps its place.
        let text = if marks::has_mark(marked) {
            marked.replace(END, ";   ")
        } else {
            marked.to_string()
        };
        let tree = lang.tree(&text);
        let mut low = Lower::new(lang, marked, None);
        // The root starts at the first byte: it holds the comments above the first node.
        low.wrap(SyntaxKind::SOURCE_FILE, 0, |low| {
            low.each(tree.root_node(), |low, _, child| low.stmt(child));
            low.gap(marked.len());
        });
        low.finish()
    }

    /// A statement or an item. `lead` holds the nodes of an `export` and the decorators around
    /// it.
    pub(super) fn stmt(&mut self, node: Node<'_>) {
        self.led(node, &[]);
    }

    fn led(&mut self, node: Node<'_>, lead: &[Node<'_>]) {
        let at = lead.first().map_or_else(|| self.start(node), |first| self.start(*first));
        match node.kind() {
            "export_statement" => self.export(node, lead),
            "ambient_declaration" => match Lower::children(node).split_last() {
                Some(((_, inner), head)) if inner.is_named() => {
                    let lead: Vec<Node<'_>> = lead.iter().copied().chain(head.iter().map(|(_, node)| *node)).collect();
                    self.led(*inner, &lead);
                }
                _ => self.plain(node, SyntaxKind::EXPR_STMT, lead),
            },
            "function_declaration" | "generator_function_declaration" | "function_signature" => self.function(node, lead),
            "class_declaration" | "abstract_class_declaration" | "interface_declaration" => self.class(node, SyntaxKind::TRAIT, lead),
            "enum_declaration" => self.class(node, SyntaxKind::ENUM, lead),
            "module" | "internal_module" => self.class(node, SyntaxKind::MODULE, lead),
            "type_alias_declaration" => self.alias(node, lead),
            "lexical_declaration" | "variable_declaration" => self.variable(node, lead),
            "import_statement" | "import_alias" => self.import(node, lead),
            "expression_statement" if Lower::is_namespace(node) => {
                let inner = Lower::children(node)[0].1;
                self.class(inner, SyntaxKind::MODULE, lead);
                self.gap_mark(node);
            }
            "statement_block" => self.wrap(SyntaxKind::EXPR_STMT, at, |me| me.block(node)),
            // The mark after a block that took the place of a statement is no statement.
            "empty_statement" if self.text[at..].starts_with(END) => self.gap(self.end(node)),
            "empty_statement" => self.wrap(SyntaxKind::EXPR_STMT, at, |me| me.leaf_or_children(node)),
            "hash_bang_line" => self.token(SyntaxKind::SHEBANG, node),
            "ERROR" => self.any(node),
            _ => self.plain(node, SyntaxKind::EXPR_STMT, lead),
        }
    }

    /// True for the statement `namespace A { … }`, which the grammar reads as an expression.
    fn is_namespace(node: Node<'_>) -> bool {
        node.child(0).is_some_and(|inner| inner.kind() == "internal_module")
    }

    fn gap_mark(&mut self, node: Node<'_>) {
        if Lower::children(node).last().is_some_and(|(_, last)| last.kind() == ";") {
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

    /// A statement of a keyword and its parts, or an expression with its `;`.
    fn plain(&mut self, node: Node<'_>, outer: SyntaxKind, lead: &[Node<'_>]) {
        self.open_led(outer, node, lead);
        let kind = match node.kind() {
            "return_statement" => Some(SyntaxKind::RETURN_EXPR),
            "throw_statement" => Some(THROW),
            "break_statement" => Some(SyntaxKind::BREAK_EXPR),
            "continue_statement" => Some(SyntaxKind::CONTINUE_EXPR),
            "debugger_statement" => Some(OTHER_EXPR),
            _ => None,
        };
        match (kind, node.kind()) {
            (Some(kind), _) => self.keyword(node, kind, |me, field, child| match field {
                Some("label") => me.label(child),
                _ => me.any(child),
            }),
            (None, "expression_statement" | "export_statement") => self.each(node, |me, _, child| me.any(child)),
            (None, "do_statement") => self.do_while(node),
            (None, _) => self.control(node, None),
        }
        self.close();
    }

    fn label(&mut self, node: Node<'_>) {
        self.name(SyntaxKind::LIFETIME, node, SyntaxKind::LIFETIME_IDENT);
    }

    /// Opens a node of a declaration, and writes the decorators and the words before it.
    fn open_led(&mut self, kind: SyntaxKind, node: Node<'_>, lead: &[Node<'_>]) {
        self.open(kind, self.start(*lead.first().unwrap_or(&node)));
        self.lead_nodes(lead);
    }

    pub(super) fn lead_nodes(&mut self, lead: &[Node<'_>]) {
        let runs = lead.chunk_by(|a, b| (a.kind() == "decorator") == (b.kind() == "decorator"));
        runs.for_each(|run| self.lead_run(run));
    }

    /// The words of a run are the visibility of the declaration, and each decorator is an
    /// attribute.
    fn lead_run(&mut self, run: &[Node<'_>]) {
        if run[0].kind() == "decorator" {
            return run.iter().copied().for_each(|node| self.any(node));
        }
        self.wrap(SyntaxKind::VISIBILITY, self.start(run[0]), |me| {
            run.iter().copied().for_each(|node| me.leaf(node));
        });
    }

    fn export(&mut self, node: Node<'_>, lead: &[Node<'_>]) {
        let all = Lower::children(node);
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
            self.plain(node, SyntaxKind::EXPR_STMT, lead);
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
        if node.child_count() == 0 {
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
        let parts = Lower::children(node);
        let single = || {
            let mut all = parts.iter().filter(|(_, child)| child.kind() == "variable_declarator");
            let name = all.next().and_then(|(_, child)| child.child_by_field_name("name"));
            all.next().is_none() && name.is_some_and(|name| name.kind() == "identifier")
        };
        let item = Lower::is_top_level(node) && single();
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
        self.each(node, |me, _, child| match child.kind() {
            "import_clause" => me.import_clause(child),
            "export_clause" => me.import_names(child),
            "namespace_export" => me.use_tree(child),
            _ => me.any(child),
        });
        self.close();
    }

    fn import_clause(&mut self, node: Node<'_>) {
        self.each(node, |me, _, child| match child.kind() {
            "named_imports" => me.import_names(child),
            "identifier" => me.wrap(SyntaxKind::USE_TREE, me.start(child), |me| {
                me.wrap(SyntaxKind::RENAME, me.start(child), |me| me.definition(child));
            }),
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
            let all = Lower::children(node);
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
        self.wrap(SyntaxKind::PATH, self.start(node), |me| {
            me.wrap(SyntaxKind::PATH_SEGMENT, me.start(node), |me| me.name(SyntaxKind::NAME_REF, node, kind));
        });
    }

    /// A block `{ … }`, or one statement in the place of a block.
    fn block(&mut self, node: Node<'_>) {
        let at = self.start(node);
        self.wrap(SyntaxKind::BLOCK_EXPR, at, |me| {
            me.wrap(SyntaxKind::STMT_LIST, at, |me| {
                if node.kind() == "statement_block" {
                    me.named(node, |me, child| me.stmt(child));
                } else {
                    me.stmt(node);
                }
            });
        });
    }

    /// The value of a branch of `a ? b : c`: a block of one expression.
    pub(super) fn value_block(&mut self, node: Node<'_>) {
        let at = self.start(node);
        self.wrap(SyntaxKind::BLOCK_EXPR, at, |me| me.wrap(SyntaxKind::STMT_LIST, at, |me| me.any(node)));
    }

    /// The parts of a node that has `( … )` around its head: the brackets are tokens of the
    /// outer node, so the head is its condition.
    fn head(&mut self, node: Node<'_>) {
        self.each(node, |me, _, child| me.any(child));
    }

    fn do_while(&mut self, node: Node<'_>) {
        self.keyword(node, SyntaxKind::LOOP_EXPR, |me, field, child| match field {
            Some("body") => me.block(child),
            Some("condition") => me.head(child),
            _ => me.leaf(child),
        });
    }

    /// A statement as an expression of the kind `kind`, with its `;` after it. `visit` writes each
    /// other part.
    fn keyword<'t>(&mut self, node: Node<'t>, kind: SyntaxKind, mut visit: impl FnMut(&mut Self, Option<&'t str>, Node<'t>)) {
        let (semi, parts): (Vec<_>, Vec<_>) = Lower::children(node).into_iter().partition(|(_, child)| child.kind() == ";");
        self.wrap(kind, self.start(node), |me| {
            for (field, child) in parts {
                visit(me, field, child);
            }
        });
        for (_, child) in semi {
            self.leaf(child);
        }
    }

    /// A statement with bodies: each body is a block. `label` is the label before it.
    fn control(&mut self, node: Node<'_>, label: Option<Node<'_>>) {
        let at = self.start(label.unwrap_or(node));
        let kind = match node.kind() {
            "if_statement" => SyntaxKind::IF_EXPR,
            "while_statement" => SyntaxKind::WHILE_EXPR,
            "for_statement" | "for_in_statement" => SyntaxKind::FOR_EXPR,
            "switch_statement" => SyntaxKind::MATCH_EXPR,
            "do_statement" => SyntaxKind::LOOP_EXPR,
            "try_statement" => TRY_STMT,
            "with_statement" => SyntaxKind::BLOCK_EXPR,
            "labeled_statement" if label.is_none() => {
                return match node.child_by_field_name("body") {
                    Some(body) => self.control(body, Some(node)),
                    None => self.inside(node),
                };
            }
            _ if label.is_some() => {
                self.open(SyntaxKind::BLOCK_EXPR, at);
                self.label_of(label);
                self.wrap(SyntaxKind::STMT_LIST, self.start(node), |me| match node.kind() {
                    "statement_block" => me.named(node, |me, child| me.stmt(child)),
                    _ => me.stmt(node),
                });
                self.close();
                return;
            }
            // A statement with no body, in an error.
            _ => return self.inside(node),
        };
        self.open(kind, at);
        self.label_of(label);
        self.each(node, |me, field, child| me.control_part(field, child));
        self.close();
    }

    fn label_of(&mut self, node: Option<Node<'_>>) {
        if let Some(node) = node {
            self.wrap(SyntaxKind::LABEL, self.start(node), |me| {
                Lower::children(node)
                    .into_iter()
                    .filter(|(field, _)| *field != Some("body"))
                    .for_each(|(field, child)| {
                        if field == Some("label") {
                            me.label(child);
                        } else {
                            me.leaf(child);
                        }
                    });
            });
        }
    }

    fn control_part(&mut self, field: Option<&str>, node: Node<'_>) {
        match (field, node.kind()) {
            (_, "switch_body") => self.wrap(SyntaxKind::MATCH_ARM_LIST, self.start(node), |me| {
                me.named(node, |me, child| me.case(child));
            }),
            (_, "else_clause") => self.each(node, |me, _, child| match child.kind() {
                "else" => me.leaf(child),
                "if_statement" => me.control(child, None),
                _ => me.block(child),
            }),
            (_, "catch_clause") => self.wrap(SyntaxKind::MATCH_ARM, self.start(node), |me| {
                me.each(node, |me, field, child| match field {
                    Some("parameter") => me.pattern(child),
                    Some("body") => me.block(child),
                    _ => me.any(child),
                });
            }),
            (_, "finally_clause") => self.each(node, |me, _, child| {
                if child.kind() == "statement_block" {
                    me.block(child);
                } else {
                    me.leaf(child);
                }
            }),
            (Some("body" | "consequence"), _) => self.block(node),
            (Some("condition" | "value" | "object"), "parenthesized_expression") => self.head(node),
            (Some("left"), _) if node.parent().is_some_and(|parent| parent.child_by_field_name("kind").is_some()) => self.pattern(node),
            (Some("initializer"), "lexical_declaration" | "variable_declaration") => self.variable(node, &[]),
            (Some("initializer" | "condition"), "expression_statement" | "empty_statement") => self.leaf_or_children(node),
            _ => self.any(node),
        }
    }

    /// `case v: …` and `default: …`: an arm whose body is a block with no braces.
    fn case(&mut self, node: Node<'_>) {
        self.wrap(SyntaxKind::MATCH_ARM, self.start(node), |me| {
            let all = Lower::children(node);
            let colon = all.iter().position(|(_, child)| child.kind() == ":").map_or(all.len(), |at| at + 1);
            all[..colon].iter().for_each(|(field, child)| match (field, child.kind()) {
                (Some("value"), _) => me.wrap(SyntaxKind::LITERAL_PAT, me.start(*child), |me| me.any(*child)),
                (_, "default") => me.wrap(SyntaxKind::WILDCARD_PAT, me.start(*child), |me| me.leaf(*child)),
                _ => me.leaf(*child),
            });
            let at = all.get(colon).map_or(me.at, |(_, first)| me.start(*first));
            me.wrap(SyntaxKind::BLOCK_EXPR, at, |me| {
                me.wrap(SyntaxKind::STMT_LIST, at, |me| all[colon..].iter().for_each(|(_, child)| me.stmt(*child)));
            });
        });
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
