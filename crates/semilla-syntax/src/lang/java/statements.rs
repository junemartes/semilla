//! The lowering of the statements and the declarations of Java.

use tree_sitter::Node;

use super::super::braces::Braces;
use super::super::lower::Lower;
use super::Java;
use crate::rs::SyntaxKind;

impl Braces for Java {
    const BLOCKS: &'static [&'static str] = &["block", "constructor_body"];
    const ATTRIBUTES: &'static [&'static str] = &["annotation", "marker_annotation"];

    fn stmt(low: &mut Lower<'_, Java>, node: Node<'_>) {
        low.declared(node);
    }

    fn pattern(low: &mut Lower<'_, Java>, node: Node<'_>) {
        low.pattern(node);
    }

    fn part(low: &mut Lower<'_, Java>, field: Option<&str>, node: Node<'_>) {
        match (field, node.kind()) {
            (_, "switch_block") => low.arms(node, Lower::case),
            (Some("name"), _) => low.pattern(node),
            (Some("init"), "local_variable_declaration") => low.declared(node),
            (_, "resource_specification") => low.named(node, Lower::resource),
            _ => low.control_part(field, node),
        }
    }
}

impl Lower<'_, Java> {
    /// A statement, a declaration, or a member.
    pub(super) fn declared(&mut self, node: Node<'_>) {
        let kind = match node.kind() {
            "class_declaration" | "interface_declaration" | "record_declaration" | "annotation_type_declaration" => SyntaxKind::TRAIT,
            "enum_declaration" => SyntaxKind::ENUM,
            "method_declaration" | "constructor_declaration" | "compact_constructor_declaration" | "annotation_type_element_declaration" => {
                SyntaxKind::FN
            }
            "field_declaration" | "constant_declaration" => SyntaxKind::RECORD_FIELD,
            "local_variable_declaration" => SyntaxKind::LET_STMT,
            "import_declaration" => return self.import(node),
            "block" => return self.wrap(SyntaxKind::EXPR_STMT, self.start(node), |me| me.block(node)),
            "static_initializer" => {
                return self.wrap(SyntaxKind::EXPR_STMT, self.start(node), |me| {
                    me.each(node, |me, _, child| if child.is_named() { me.block(child) } else { me.leaf(child) });
                });
            }
            "ERROR" => return self.any(node),
            _ if !node.is_named() => return self.leaf(node),
            _ => return self.plain(node, &[]),
        };
        let all = Self::children(node);
        let words = all.first().filter(|(_, first)| first.kind() == "modifiers").map(|(_, words)| *words);
        let lead: Vec<Node<'_>> = words.map_or_else(Vec::new, |words| Self::children(words).into_iter().map(|(_, word)| word).collect());
        self.open_led(kind, node, &lead);
        let rest = &all[usize::from(words.is_some())..];
        for (field, child) in rest {
            self.declaration_part(kind, *field, *child);
        }
        self.close();
    }

    fn declaration_part(&mut self, kind: SyntaxKind, field: Option<&str>, node: Node<'_>) {
        let at = self.start(node);
        match (field, node.kind()) {
            (Some("name"), _) => self.name(SyntaxKind::NAME, node, SyntaxKind::IDENT),
            (Some("type"), _) if kind == SyntaxKind::FN => self.wrap(SyntaxKind::RET_TYPE, at, |me| me.any(node)),
            (Some("body"), "block" | "constructor_body") => self.block(node),
            (Some("body"), "enum_body") => self.wrap(SyntaxKind::VARIANT_LIST, at, |me| me.members(node)),
            (Some("body"), _) => self.wrap(SyntaxKind::ASSOC_ITEM_LIST, at, |me| me.members(node)),
            (Some("declarator"), _) if kind == SyntaxKind::LET_STMT => self.variable(node),
            (Some("declarator"), _) => self.each(node, |me, field, child| match field {
                Some("name") => me.name(SyntaxKind::NAME, child, SyntaxKind::IDENT),
                _ => me.any(child),
            }),
            _ => self.any(node),
        }
    }

    /// The members of a class, an interface, or an enum.
    pub(super) fn members(&mut self, node: Node<'_>) {
        self.each(node, |me, _, child| match child.kind() {
            "enum_constant" => me.wrap(SyntaxKind::VARIANT, me.start(child), |me| {
                me.each(child, |me, field, part| match part.kind() {
                    "modifiers" => me.lead_nodes(&Self::children(part).into_iter().map(|(_, word)| word).collect::<Vec<_>>()),
                    _ => me.declaration_part(SyntaxKind::VARIANT, field, part),
                });
            }),
            "enum_body_declarations" => me.members(child),
            _ => me.declared(child),
        });
    }

    /// The name of a local with its value.
    fn variable(&mut self, node: Node<'_>) {
        self.each(node, |me, field, child| match field {
            Some("name") => me.pattern(child),
            _ => me.any(child),
        });
    }

    /// `import a.b.C;` and `import static a.b.*;`: a `USE`.
    fn import(&mut self, node: Node<'_>) {
        self.wrap(SyntaxKind::USE, self.start(node), |me| {
            let all = Self::children(node);
            let tree = |child: &Node<'_>| child.is_named() || child.kind() == ".";
            let first = all.iter().position(|(_, child)| tree(child)).unwrap_or(all.len());
            let last = all.iter().rposition(|(_, child)| tree(child)).map_or(first, |last| last + 1);
            all[..first].iter().for_each(|(_, child)| me.leaf(*child));
            if let Some((_, path)) = all.get(first) {
                me.wrap(SyntaxKind::USE_TREE, me.start(*path), |me| {
                    all[first..last].iter().for_each(|(_, child)| me.scoped(*child));
                });
            }
            all[last..].iter().for_each(|(_, child)| me.leaf(*child));
        });
    }

    /// A name with the packages before it: each part is a segment of the path around it.
    pub(super) fn scoped(&mut self, node: Node<'_>) {
        let at = self.start(node);
        match node.kind() {
            "scoped_identifier" => self.wrap(SyntaxKind::PATH, at, |me| {
                me.each(node, |me, field, child| match field {
                    Some("name") => me.wrap(SyntaxKind::PATH_SEGMENT, me.start(child), |me| {
                        me.name(SyntaxKind::NAME_REF, child, SyntaxKind::IDENT);
                    }),
                    _ => me.scoped(child),
                });
            }),
            "identifier" => self.path_of(node, SyntaxKind::IDENT),
            _ => self.leaf_word(node),
        }
    }

    /// A resource of a `try`: a local of the statement, or the name of one.
    fn resource(&mut self, node: Node<'_>) {
        if node.child_by_field_name("name").is_none() {
            return self.any(node);
        }
        self.wrap(SyntaxKind::LET_STMT, self.start(node), |me| me.variable(node));
    }

    /// An arm of a switch: `case a -> b`, or a group of statements after its labels.
    fn case(&mut self, node: Node<'_>) {
        if !matches!(node.kind(), "switch_rule" | "switch_block_statement_group") {
            return self.any(node);
        }
        self.wrap(SyntaxKind::MATCH_ARM, self.start(node), |me| {
            let all = Self::children(node);
            let head = |child: &Node<'_>| matches!(child.kind(), "switch_label" | ":" | "->");
            let body = all.iter().position(|(_, child)| !head(child)).unwrap_or(all.len());
            all[..body].iter().for_each(|(_, child)| {
                if child.is_named() {
                    me.each(*child, |me, _, part| me.label_part(part));
                } else {
                    me.leaf(*child);
                }
            });
            match &all[body..] {
                [(_, one)] if node.kind() == "switch_rule" => me.block(*one),
                rest => me.arm_body(rest),
            }
        });
    }

    fn label_part(&mut self, node: Node<'_>) {
        match node.kind() {
            "pattern" => self.each(node, |me, _, child| me.pattern(child)),
            "guard" => self.any(node),
            _ => self.arm_head(node),
        }
    }
}
