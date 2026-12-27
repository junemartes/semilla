//! The lowering of the statements and the declarations of Go.

use tree_sitter::Node;

use super::super::braces::Braces;
use super::super::lower::Lower;
use super::super::marks::END;
use super::Go;
use crate::rs::SyntaxKind;

impl Braces for Go {
    const BLOCKS: &'static [&'static str] = &["block"];
    const ATTRIBUTES: &'static [&'static str] = &[];

    fn item(low: &mut Lower<'_, Go>, node: Node<'_>) {
        low.declared(node, true);
    }

    fn stmt(low: &mut Lower<'_, Go>, node: Node<'_>) {
        low.declared(node, false);
    }

    fn pattern(low: &mut Lower<'_, Go>, node: Node<'_>) {
        let names: Vec<Node<'_>> = Lower::<Go>::children(node).into_iter().map(|(_, child)| child).collect();
        low.names(if node.kind() == "expression_list" {
            &names
        } else {
            std::slice::from_ref(&node)
        });
    }

    fn control(node: Node<'_>) -> Option<SyntaxKind> {
        match node.kind() {
            "for_statement" => Some(Go::loop_kind(node)),
            "expression_switch_statement" | "type_switch_statement" | "select_statement" => Some(SyntaxKind::MATCH_EXPR),
            _ => Lower::<Go>::control_kind(node),
        }
    }

    /// The cases of a switch are its own children, so its list of arms starts at its `{`.
    fn parts(low: &mut Lower<'_, Go>, node: Node<'_>) {
        let all = Lower::<Go>::children(node);
        let switch = Go::control(node) == Some(SyntaxKind::MATCH_EXPR);
        let open = all.iter().position(|(_, child)| switch && child.kind() == "{").unwrap_or(all.len());
        all[..open].iter().for_each(|(field, child)| Go::part(low, *field, *child));
        if let Some((_, first)) = all.get(open) {
            low.wrap(SyntaxKind::MATCH_ARM_LIST, low.start(*first), |me| {
                all[open..]
                    .iter()
                    .for_each(|(_, child)| if child.is_named() { me.arm(*child) } else { me.leaf(*child) });
            });
        }
    }

    fn part(low: &mut Lower<'_, Go>, field: Option<&str>, node: Node<'_>) {
        match (field, node.kind()) {
            (_, "for_clause" | "range_clause") => {
                let binds = Lower::<Go>::children(node).iter().any(|(_, child)| child.kind() == ":=");
                low.each(node, |me, field, child| match field {
                    Some("left") if binds => Go::pattern(me, child),
                    _ => Go::part(me, field, child),
                });
            }
            (Some("initializer" | "communication"), "short_var_declaration") => low.short_variable(node, false),
            (Some("initializer"), _) => low.wrap(SyntaxKind::EXPR_STMT, low.start(node), |me| me.any(node)),
            (Some("alias"), _) => Go::pattern(low, node),
            _ => low.control_part(field, node),
        }
    }
}

impl Lower<'_, Go> {
    /// A statement or a declaration with its end; `top` is true at the top level of a file.
    fn declared(&mut self, node: Node<'_>, top: bool) {
        let at = self.start(node);
        match node.kind() {
            "statement_list" => self.each(node, |me, _, child| me.declared(child, false)),
            "function_declaration" | "method_declaration" => self.function(node),
            "import_declaration" => self.import(node),
            "const_declaration" | "var_declaration" | "type_declaration" => self.declaration(node, top),
            "short_var_declaration" => self.short_variable(node, true),
            "block" => self.wrap(SyntaxKind::EXPR_STMT, at, |me| {
                me.block(node);
                me.semicolon();
            }),
            "ERROR" => self.any(node),
            // The mark of a statement that needs none: an edit put a block in the place of a line.
            ";" if self.text[at..].starts_with(END) => self.gap(self.end(node)),
            _ if !node.is_named() => self.leaf(node),
            _ => self.wrap(SyntaxKind::EXPR_STMT, at, |me| {
                me.plain_parts(node);
                me.semicolon();
            }),
        }
    }

    /// A function, a method, or the method of an interface: a `FN`.
    pub(super) fn function(&mut self, node: Node<'_>) {
        self.wrap(SyntaxKind::FN, self.start(node), |me| {
            me.signature(node);
            me.semicolon();
        });
    }

    pub(super) fn signature(&mut self, node: Node<'_>) {
        self.each(node, |me, field, child| match field {
            Some("name") => me.name(SyntaxKind::NAME, child, SyntaxKind::IDENT),
            Some("receiver") => me.wrap(SyntaxKind::SELF_PARAM, me.start(child), |me| me.inside(child)),
            Some("result") => me.wrap(SyntaxKind::RET_TYPE, me.start(child), |me| me.any(child)),
            Some("body") => me.block(child),
            _ => me.any(child),
        });
    }

    /// `import "a"` and `import ( … )`: a `USE` with a tree for each package.
    fn import(&mut self, node: Node<'_>) {
        self.wrap(SyntaxKind::USE, self.start(node), |me| {
            me.named(node, |me, child| match child.kind() {
                "import_spec_list" => me.wrap(SyntaxKind::USE_TREE_LIST, me.start(child), |me| {
                    me.named(child, |me, spec| me.package(spec, true));
                }),
                _ => me.package(child, false),
            });
            me.semicolon();
        });
    }

    /// A package of an import with its name: `f "fmt"`; `end` is true for one of a list.
    fn package(&mut self, node: Node<'_>, end: bool) {
        self.wrap(SyntaxKind::USE_TREE, self.start(node), |me| {
            me.each(node, |me, field, child| {
                let at = me.start(child);
                if field == Some("name") {
                    me.wrap(SyntaxKind::RENAME, at, |me| me.name(SyntaxKind::NAME, child, SyntaxKind::IDENT));
                } else {
                    me.path_of(child, SyntaxKind::STRING);
                }
            });
            if end {
                me.semicolon();
            }
        });
    }

    /// `const`, `var`, or `type` with one declaration, or with a list of them in brackets: a
    /// module with no name.
    fn declaration(&mut self, node: Node<'_>, top: bool) {
        let all = Self::children(node);
        let list = all.iter().find(|(_, child)| child.kind() == "var_spec_list").map(|(_, list)| *list);
        let parts = list.map_or_else(|| all[1..].to_vec(), Self::children);
        let Some((_, first)) = parts.first().filter(|(_, first)| first.kind() == "(") else {
            return parts.iter().for_each(|(_, spec)| self.spec(*spec, Some(all[0].1), top));
        };
        self.wrap(SyntaxKind::MODULE, self.start(node), |me| {
            me.leaf(all[0].1);
            me.wrap(SyntaxKind::ITEM_LIST, me.start(*first), |me| {
                for (_, spec) in &parts {
                    if spec.is_named() {
                        me.spec(*spec, None, top);
                    } else {
                        me.leaf(*spec);
                    }
                }
            });
            me.semicolon();
        });
    }

    /// One constant, variable, or type, with the word before it. A variable of a file with one
    /// name is a `STATIC`, and a type with members is a class.
    fn spec(&mut self, node: Node<'_>, word: Option<Node<'_>>, top: bool) {
        let all = Self::children(node);
        let names: Vec<Node<'_>> = all.iter().filter(|(field, _)| *field == Some("name")).map(|(_, name)| *name).collect();
        let members = node
            .child_by_field_name("type")
            .filter(|of| node.kind() == "type_spec" && matches!(of.kind(), "struct_type" | "interface_type"));
        let kind = match node.kind() {
            "type_spec" if members.is_some() => SyntaxKind::TRAIT,
            "type_spec" | "type_alias" => SyntaxKind::TYPE_ALIAS,
            "const_spec" if names.len() == 1 => SyntaxKind::CONST,
            "var_spec" if names.len() == 1 && top => SyntaxKind::STATIC,
            "const_spec" | "var_spec" => SyntaxKind::LET_STMT,
            _ => return self.any(node),
        };
        self.open(kind, self.start(word.unwrap_or(node)));
        if let Some(word) = word {
            self.leaf(word);
        }
        if kind == SyntaxKind::LET_STMT {
            self.names(&names);
        } else {
            for name in &names {
                self.name(SyntaxKind::NAME, *name, SyntaxKind::IDENT);
            }
        }
        let rest = all.iter().filter(|(field, _)| *field != Some("name"));
        for (_, child) in rest {
            if Some(*child) == members {
                self.members(*child);
            } else {
                self.any(*child);
            }
        }
        self.semicolon();
        self.close();
    }

    /// The names of a declaration with the `,` between them.
    fn names(&mut self, names: &[Node<'_>]) {
        let one = |me: &mut Self, node: Node<'_>| match node.kind() {
            "identifier" => me.binding(node),
            _ => me.any(node),
        };
        match names {
            [] => {}
            [name] => one(self, *name),
            [first, ..] => self.wrap(SyntaxKind::TUPLE_PAT, self.start(*first), |me| {
                for name in names {
                    one(me, *name);
                }
            }),
        }
    }

    /// `a, b := f()`; `end` is true for a statement of its own.
    fn short_variable(&mut self, node: Node<'_>, end: bool) {
        self.wrap(SyntaxKind::LET_STMT, self.start(node), |me| {
            me.each(
                node,
                |me, field, child| if field == Some("left") { Go::pattern(me, child) } else { me.any(child) },
            );
            if end {
                me.semicolon();
            }
        });
    }

    /// The word and the members of a `struct` or an `interface`.
    pub(super) fn members(&mut self, node: Node<'_>) {
        let all = Self::children(node);
        let (word, rest) = all.split_first().map_or((None, &[][..]), |(word, rest)| (Some(word.1), rest));
        if let Some(word) = word {
            self.leaf(word);
        }
        let fields = rest
            .iter()
            .find(|(_, list)| list.kind() == "field_declaration_list")
            .map(|(_, list)| *list);
        let rest = fields.map_or_else(|| rest.to_vec(), Self::children);
        if let Some((_, first)) = rest.first() {
            self.wrap(SyntaxKind::ASSOC_ITEM_LIST, self.start(*first), |me| {
                for (_, child) in &rest {
                    if child.is_named() {
                        me.member(*child);
                    } else {
                        me.leaf(*child);
                    }
                }
            });
        }
    }

    fn member(&mut self, node: Node<'_>) {
        match node.kind() {
            "method_elem" => self.function(node),
            "ERROR" => self.any(node),
            _ => self.wrap(SyntaxKind::RECORD_FIELD, self.start(node), |me| {
                me.each(node, |me, field, child| match field {
                    Some("name") if child.is_named() => me.name(SyntaxKind::NAME, child, SyntaxKind::IDENT),
                    _ => me.any(child),
                });
                me.semicolon();
            }),
        }
    }
}
