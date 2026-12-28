//! The lowering of the declarations and the members of C and C++. A declaration of C has its name
//! inside its declarator (`int *a[3]`, `void (*f)(int)`): the parts around the name are parts of
//! the declaration.

use tree_sitter::Node;

use super::super::braces::Braces;
use super::super::lower::Lower;
use super::CFamily;
use crate::rs::SyntaxKind;

/// Where a declaration is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Place {
    /// At the top level of a file or of a namespace.
    Top,
    /// In a class.
    Member,
    /// In a function.
    Body,
}

/// How a declarator writes its name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Name {
    /// The name of an item.
    Item,
    /// The name of a local.
    Local,
}

impl Lower<'_, CFamily> {
    /// A declaration, a directive, or a statement. `lead` holds the parts before it: the
    /// parameters of a template, and `extern "C"`.
    pub(super) fn declared(&mut self, node: Node<'_>, place: Place, lead: &[Node<'_>]) {
        let at = self.led(self.start(node));
        match node.kind() {
            kind if kind.starts_with("preproc_") => self.directive(node, place, move |me, child| me.declared(child, place, &[])),
            "function_definition" => self.declaration(SyntaxKind::FN, node, lead),
            "declaration" | "field_declaration" => self.declaration(CFamily::kind_of_declaration(node, place), node, lead),
            "type_definition" | "alias_declaration" | "concept_definition" => self.declaration(SyntaxKind::TYPE_ALIAS, node, lead),
            "struct_specifier" | "class_specifier" | "union_specifier" | "enum_specifier" => self.class(node, lead, true),
            "namespace_definition" => self.namespace(node, lead),
            "template_declaration" | "linkage_specification" => self.wrapped(node, place, lead),
            "using_declaration" => self.wrap(SyntaxKind::USE, at, |me| {
                me.each(node, |me, _, child| {
                    if child.is_named() {
                        me.wrap(SyntaxKind::USE_TREE, me.start(child), |me| me.scoped(child));
                    } else {
                        me.leaf(child);
                    }
                });
            }),
            "compound_statement" => self.wrap(SyntaxKind::EXPR_STMT, at, |me| me.block(node)),
            "case_statement" => self.arm(node),
            "ERROR" => self.any(node),
            _ if !node.is_named() => self.leaf(node),
            "access_specifier" => self.wrap(SyntaxKind::EXPR_STMT, at, |me| {
                me.wrap(SyntaxKind::VISIBILITY, at, |me| me.leaf_word(node));
                node.next_sibling()
                    .filter(|next| next.kind() == ":")
                    .into_iter()
                    .for_each(|colon| me.leaf(colon));
            }),
            "expression_statement" if lead.is_empty() => CFamily::part(self, None, node),
            _ => {
                self.open_item(SyntaxKind::EXPR_STMT, node, lead);
                self.plain_parts(node);
                self.close();
            }
        }
    }

    fn open_item(&mut self, kind: SyntaxKind, node: Node<'_>, lead: &[Node<'_>]) {
        self.open(kind, self.led(self.start(*lead.first().unwrap_or(&node))));
        for part in lead {
            self.any(*part);
        }
    }

    /// `template <…> D` and `extern "C" D`: the parts before the declaration D belong to it. The
    /// form `extern "C" { … }` is a module with no name.
    fn wrapped(&mut self, node: Node<'_>, place: Place, lead: &[Node<'_>]) {
        let all = Self::children(node);
        let last = all.iter().rposition(|(_, child)| child.is_named()).unwrap_or(0);
        if all[last].1.kind() == "declaration_list" {
            return self.namespace(node, lead);
        }
        let parts: Vec<Node<'_>> = lead.iter().copied().chain(all[..last].iter().map(|(_, part)| *part)).collect();
        self.declared(all[last].1, place, &parts);
        all[last + 1..].iter().for_each(|(_, child)| self.leaf(*child));
    }

    fn namespace(&mut self, node: Node<'_>, lead: &[Node<'_>]) {
        self.open_item(SyntaxKind::MODULE, node, lead);
        self.each(node, |me, field, child| match (field, child.kind()) {
            (Some("name"), _) => me.name(SyntaxKind::NAME, child, SyntaxKind::IDENT),
            (_, "declaration_list") => me.wrap(SyntaxKind::ITEM_LIST, me.start(child), |me| {
                me.list(child, CFamily::item);
            }),
            _ => me.any(child),
        });
        self.close();
    }

    /// A class, a struct, a union, or an enum. `alone` is true for a declaration of its own, whose
    /// `;` is a part of it.
    pub(super) fn class(&mut self, node: Node<'_>, lead: &[Node<'_>], alone: bool) {
        let items = node.kind() == "enum_specifier";
        self.open_item(if items { SyntaxKind::ENUM } else { SyntaxKind::TRAIT }, node, lead);
        self.each(node, |me, field, child| match (field, child.kind()) {
            (Some("name"), _) => me.definition(child, Name::Item),
            (Some("body"), "enumerator_list") => me.wrap(SyntaxKind::VARIANT_LIST, me.start(child), |me| me.named(child, Lower::variant)),
            (Some("body"), _) => me.wrap(SyntaxKind::ASSOC_ITEM_LIST, me.start(child), |me| {
                me.list(child, |me, child| me.declared(child, Place::Member, &[]));
            }),
            _ => me.any(child),
        });
        if alone {
            self.semicolon();
        }
        self.close();
    }

    fn variant(&mut self, node: Node<'_>) {
        if node.kind().starts_with("preproc_") {
            return self.directive(node, Place::Member, Lower::variant);
        }
        if node.kind() != "enumerator" {
            return self.any(node);
        }
        self.wrap(SyntaxKind::VARIANT, self.start(node), |me| {
            me.each(node, |me, field, child| match field {
                Some("name") => me.name(SyntaxKind::NAME, child, SyntaxKind::IDENT),
                _ => me.any(child),
            });
        });
    }

    /// A function, a variable, a member, or a name for a type, of the kind `kind`.
    fn declaration(&mut self, kind: SyntaxKind, node: Node<'_>, lead: &[Node<'_>]) {
        self.open_item(kind, node, lead);
        let name = if kind == SyntaxKind::LET_STMT { Name::Local } else { Name::Item };
        let alias = matches!(node.kind(), "alias_declaration" | "concept_definition");
        self.each(node, |me, field, child| match (field, child.kind()) {
            (Some("declarator" | "name"), _) if child.is_named() => me.declarator(child, name),
            (Some("type"), _) if kind == SyntaxKind::FN => me.wrap(SyntaxKind::RET_TYPE, me.start(child), |me| me.any(child)),
            (Some("type"), _) if alias => me.any(child),
            (Some("body"), "compound_statement") => me.block(child),
            _ => me.any(child),
        });
        self.close();
    }

    /// The name of a declaration with the parts of its declarator around it.
    fn declarator(&mut self, node: Node<'_>, name: Name) {
        match node.kind() {
            "function_declarator" => self.each(node, |me, field, child| match field {
                Some("declarator") => me.declarator(child, name),
                _ => me.any(child),
            }),
            "init_declarator" => self.each(node, |me, field, child| match field {
                Some("declarator") => me.declarator(child, name),
                _ => me.any(child),
            }),
            "structured_binding_declarator" => self.wrap(SyntaxKind::SLICE_PAT, self.start(node), |me| {
                me.named(node, |me, child| me.definition(child, Name::Local));
            }),
            kind if kind.ends_with("_declarator") => self.each(node, |me, field, child| {
                let inner = field == Some("declarator") || child.kind().ends_with("declarator") || child.kind().ends_with("identifier");
                if inner { me.declarator(child, name) } else { me.any(child) }
            }),
            _ => self.definition(node, name),
        }
    }

    /// The name of a declaration. The classes before the name of a member (`A::b`) are a path
    /// before it.
    fn definition(&mut self, node: Node<'_>, name: Name) {
        match (node.kind(), name) {
            ("qualified_identifier", _) => {
                let all = Self::children(node);
                let last = all.iter().rposition(|(field, _)| *field == Some("name")).unwrap_or(all.len());
                self.wrap(SyntaxKind::PATH, self.start(node), |me| {
                    all[..last].iter().for_each(|(_, child)| me.scoped(*child));
                });
                all[last..].iter().for_each(|(_, child)| self.definition(*child, name));
            }
            ("operator_cast", _) => {
                // The parameters of `operator bool()` are in the declarator of its type.
                let list = node.child_by_field_name("declarator");
                let end = list.map_or_else(|| self.end(node), |list| self.start(list));
                let at = self.start(node);
                self.wrap(SyntaxKind::NAME, at, |me| me.raw(SyntaxKind::IDENT, me.text[..end].trim_end().len()));
                if let Some(list) = list {
                    self.any(list);
                }
            }
            ("template_function" | "template_type" | "template_method", _) => self.each(node, |me, field, child| match field {
                Some("name") => me.definition(child, name),
                _ => me.any(child),
            }),
            (_, Name::Item) => self.name(SyntaxKind::NAME, node, SyntaxKind::IDENT),
            (_, Name::Local) => self.binding(node),
        }
    }

    /// The declarator of a parameter, a `catch`, or a loop.
    pub(super) fn bound(&mut self, node: Node<'_>) {
        self.declarator(node, Name::Local);
    }

    /// The parts of a name with `::` between them.
    pub(super) fn scoped(&mut self, node: Node<'_>) {
        let at = self.start(node);
        match node.kind() {
            "qualified_identifier" | "nested_namespace_specifier" => self.wrap(SyntaxKind::PATH, at, |me| {
                me.each(node, |me, _, child| me.scoped(child));
            }),
            "identifier" | "namespace_identifier" | "type_identifier" | "field_identifier" => {
                self.wrap(SyntaxKind::PATH_SEGMENT, at, |me| me.name(SyntaxKind::NAME_REF, node, SyntaxKind::IDENT));
            }
            "template_type" | "template_function" => self.wrap(SyntaxKind::PATH_SEGMENT, at, |me| {
                me.each(node, |me, field, child| match field {
                    Some("name") => me.name(SyntaxKind::NAME_REF, child, SyntaxKind::IDENT),
                    _ => me.any(child),
                });
            }),
            _ => self.any(node),
        }
    }
}

impl CFamily {
    /// A declaration with parameters is a function, except in a body: there it is a local.
    fn kind_of_declaration(node: Node<'_>, place: Place) -> SyntaxKind {
        let function = node.child_by_field_name("declarator").is_some_and(CFamily::is_function);
        match place {
            Place::Body => SyntaxKind::LET_STMT,
            _ if function => SyntaxKind::FN,
            Place::Top => SyntaxKind::STATIC,
            Place::Member => SyntaxKind::RECORD_FIELD,
        }
    }

    /// True for the declarator of a function: `*f(int)`, but not the pointer `(*f)(int)`.
    fn is_function(node: Node<'_>) -> bool {
        let inner = node
            .child_by_field_name("declarator")
            .or_else(|| node.named_child(u32::try_from(node.named_child_count()).unwrap_or(1).saturating_sub(1)));
        match node.kind() {
            "function_declarator" => inner.is_some_and(|inner| inner.kind() != "parenthesized_declarator"),
            "operator_cast" => true,
            "pointer_declarator" | "reference_declarator" | "attributed_declarator" => inner.is_some_and(CFamily::is_function),
            _ => false,
        }
    }
}
