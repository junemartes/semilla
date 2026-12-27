//! The lowering of the statements and the declarations of Python. The expressions and the patterns
//! are in `pyexpr.rs`.

use tree_sitter::Node;

use super::lower::Lower;
use super::marks::{CLOSE, END, Laid, OPEN};
use super::{Lang, OTHER_EXPR, Parsed, TRY_STMT};
use crate::rs::SyntaxKind;

/// Where a statement stands: an assignment is a constant in a module, a field in a class, and
/// a local variable in a block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Place {
    Module,
    Class,
    Block,
}

impl Lower<'_> {
    /// The tree of a marked Python text.
    pub(super) fn python_module(marked: &str) -> Parsed {
        let laid = Laid::of(marked);
        let tree = Lang::Python.tree(&laid.text);
        let mut low = Lower::new(Lang::Python, marked, Some(&laid));
        for at in &laid.stray {
            low.error(*at, "the indent fits no open block".to_string());
        }
        low.wrap(SyntaxKind::SOURCE_FILE, 0, |low| {
            low.statements(tree.root_node(), Place::Module);
            low.gap(marked.len());
        });
        low.finish()
    }

    /// The statements of a block or a module, each one with the `;` or the mark that ends it.
    fn statements(&mut self, node: Node<'_>, place: Place) {
        let all = Lower::children(node);
        for (i, (_, child)) in all.iter().enumerate() {
            let semi = all.get(i + 1).map(|(_, next)| *next).filter(|next| next.kind() == ";");
            if child.kind() == ";" {
                self.leaf(*child);
            } else {
                self.python_statement(*child, (&[], semi), place);
            }
        }
    }

    /// Writes the end of a simple statement: a `;`, the mark of the end of a line, or the two.
    fn ended(&mut self, semi: Option<Node<'_>>) {
        if let Some(semi) = semi {
            self.leaf(semi);
        }
        self.mark(END);
    }

    pub(super) fn python_statement(&mut self, node: Node<'_>, (lead, semi): (&[Node<'_>], Option<Node<'_>>), place: Place) {
        let at = lead.first().map_or_else(|| self.start(node), |first| self.start(*first));
        match node.kind() {
            "decorated_definition" => {
                let all = Lower::children(node);
                let lead: Vec<Node<'_>> = all.iter().map(|(_, child)| *child).filter(|child| child.kind() == "decorator").collect();
                all.iter()
                    .filter(|(field, _)| *field == Some("definition"))
                    .for_each(|(_, child)| self.python_statement(*child, (&lead, semi), place));
            }
            "function_definition" => self.definition_node(node, SyntaxKind::FN, (at, lead)),
            "class_definition" => self.definition_node(node, SyntaxKind::TRAIT, (at, lead)),
            "import_statement" | "import_from_statement" | "future_import_statement" => {
                self.wrap(SyntaxKind::USE, at, |me| {
                    me.import_parts(node);
                    me.ended(semi);
                });
            }
            "type_alias_statement" => self.wrap(SyntaxKind::TYPE_ALIAS, at, |me| {
                me.each(node, |me, field, child| {
                    if field == Some("left") {
                        me.wrap(SyntaxKind::NAME, me.start(child), |me| me.tokens(child));
                    } else {
                        me.python(child);
                    }
                });
                me.ended(semi);
            }),
            "expression_statement" if Lower::children(node).first().is_some_and(|(_, first)| first.kind() == "assignment") => {
                self.assignment(Lower::children(node)[0].1, semi, place);
            }
            "if_statement" | "for_statement" | "while_statement" | "try_statement" | "with_statement" | "match_statement" => {
                self.wrap(SyntaxKind::EXPR_STMT, at, |me| me.compound(node));
            }
            _ if node.is_error() => self.python(node),
            _ => self.wrap(SyntaxKind::EXPR_STMT, at, |me| {
                match Lower::python_kind(node.kind()) {
                    Some(kind) => me.wrap(kind, at, |me| me.parts(node)),
                    None if node.kind() == "expression_statement" => me.parts(node),
                    None => me.wrap(OTHER_EXPR, at, |me| me.parts(node)),
                }
                me.ended(semi);
            }),
        }
    }

    /// Writes each child of a node with no node around them.
    pub(super) fn parts(&mut self, node: Node<'_>) {
        if node.child_count() == 0 {
            return self.leaf(node);
        }
        self.each(node, |me, _, child| me.python(child));
    }

    /// Writes each token of a node with no nodes.
    pub(super) fn tokens(&mut self, node: Node<'_>) {
        if node.child_count() == 0 {
            let kind = if node.kind() == "identifier" {
                SyntaxKind::IDENT
            } else {
                Lower::kind_of(node.kind())
            };
            return self.token(kind, node);
        }
        self.each(node, |me, _, child| me.tokens(child));
    }

    /// A function or a class.
    fn definition_node(&mut self, node: Node<'_>, kind: SyntaxKind, (at, lead): (usize, &[Node<'_>])) {
        self.open(kind, at);
        for decorator in lead {
            self.wrap(SyntaxKind::ATTR, self.start(*decorator), |me| {
                me.parts(*decorator);
                me.mark(END);
            });
        }
        let all = Lower::children(node);
        let arrow = all.iter().position(|(_, child)| child.kind() == "->");
        for (i, (field, child)) in all.iter().enumerate() {
            match field {
                Some("name") => self.name(SyntaxKind::NAME, *child, SyntaxKind::IDENT),
                Some("body") if kind == SyntaxKind::TRAIT => self.body(*child, SyntaxKind::ASSOC_ITEM_LIST, Place::Class),
                Some("body") => self.block_expr(*child),
                Some("return_type") => {}
                _ if Some(i) == arrow => self.wrap(SyntaxKind::RET_TYPE, self.start(*child), |me| {
                    me.leaf(*child);
                    all.iter()
                        .filter(|(field, _)| *field == Some("return_type"))
                        .for_each(|(_, ty)| me.python(*ty));
                }),
                _ => self.python(*child),
            }
        }
        self.close();
    }

    /// The statements after a `:`, as a list node with the marks of the block in it.
    fn body(&mut self, node: Node<'_>, kind: SyntaxKind, place: Place) {
        let first = Lower::children(node).first().map_or(self.at, |(_, first)| self.start(*first));
        let gap = &self.text[self.at..first.max(self.at)];
        let at = gap.find(OPEN).map_or(first, |mark| self.at + mark);
        self.wrap(kind, at, |me| {
            me.mark(OPEN);
            me.statements(node, place);
            me.close_mark(CLOSE);
        });
    }

    pub(super) fn block_expr(&mut self, node: Node<'_>) {
        let first = Lower::children(node).first().map_or(self.at, |(_, first)| self.start(*first));
        let gap = &self.text[self.at..first.max(self.at)];
        let at = gap.find(OPEN).map_or(first, |mark| self.at + mark);
        self.wrap(SyntaxKind::BLOCK_EXPR, at, |me| me.body(node, SyntaxKind::STMT_LIST, Place::Block));
    }

    /// `import a.b as c` and `from a import b, c`.
    fn import_parts(&mut self, node: Node<'_>) {
        let all = Lower::children(node);
        let from = node.kind() != "import_statement";
        let names = all
            .iter()
            .position(|(_, child)| from && child.kind() == "import")
            .map_or(all.len(), |at| at + 1);
        all[..names].iter().for_each(|(field, child)| match field {
            Some("name") => self.imported(*child),
            _ if child.is_named() => self.wrap(SyntaxKind::PATH, self.start(*child), |me| me.dotted(*child)),
            _ => self.leaf(*child),
        });
        if let Some((_, first)) = all.get(names) {
            self.wrap(SyntaxKind::USE_TREE_LIST, self.start(*first), |me| {
                all[names..]
                    .iter()
                    .for_each(|(_, child)| if child.is_named() { me.imported(*child) } else { me.leaf(*child) });
            });
        }
    }

    fn imported(&mut self, node: Node<'_>) {
        let at = self.start(node);
        self.wrap(SyntaxKind::USE_TREE, at, |me| {
            if node.kind() != "aliased_import" {
                return me.wrap(SyntaxKind::PATH, at, |me| me.dotted(node));
            }
            let all = Lower::children(node);
            all.iter()
                .filter(|(field, _)| *field == Some("name"))
                .for_each(|(_, child)| me.wrap(SyntaxKind::PATH, at, |me| me.dotted(*child)));
            if let Some(k) = all.iter().position(|(_, child)| child.kind() == "as") {
                me.wrap(SyntaxKind::RENAME, me.start(all[k].1), |me| {
                    me.leaf(all[k].1);
                    all[k + 1..]
                        .iter()
                        .for_each(|(_, child)| me.name(SyntaxKind::NAME, *child, SyntaxKind::IDENT));
                });
            }
        });
    }

    /// The names of a dotted path, each one in its segment.
    pub(super) fn dotted(&mut self, node: Node<'_>) {
        if node.kind() == "identifier" {
            return self.wrap(SyntaxKind::PATH_SEGMENT, self.start(node), |me| {
                me.name(SyntaxKind::NAME_REF, node, SyntaxKind::IDENT);
            });
        }
        if node.child_count() == 0 {
            return self.leaf(node);
        }
        self.each(node, |me, _, child| me.dotted(child));
    }

    fn assignment(&mut self, node: Node<'_>, semi: Option<Node<'_>>, place: Place) {
        let at = self.start(node);
        let left = node.child_by_field_name("left");
        let target = left.map_or("", |left| left.kind());
        let kind = match (target, place) {
            ("identifier", Place::Module) => SyntaxKind::CONST,
            ("identifier", Place::Class) => SyntaxKind::RECORD_FIELD,
            ("identifier" | "pattern_list" | "tuple_pattern" | "list_pattern", _) => SyntaxKind::LET_STMT,
            _ => SyntaxKind::EXPR_STMT,
        };
        self.wrap(kind, at, |me| {
            if kind == SyntaxKind::EXPR_STMT {
                me.wrap(SyntaxKind::BIN_EXPR, at, |me| me.parts(node));
            } else {
                me.each(node, |me, field, child| match field {
                    Some("left") if kind == SyntaxKind::LET_STMT => me.target(child),
                    Some("left") => me.name(SyntaxKind::NAME, child, SyntaxKind::IDENT),
                    _ => me.python(child),
                });
            }
            me.ended(semi);
        });
    }

    fn compound(&mut self, node: Node<'_>) {
        let at = self.start(node);
        match node.kind() {
            "if_statement" => {
                let all = Lower::children(node);
                let head = all.iter().position(|(field, _)| *field == Some("alternative")).unwrap_or(all.len());
                let tail: Vec<Node<'_>> = all[head..].iter().map(|(_, child)| *child).collect();
                self.branch(at, &all[..head], &tail);
            }
            "for_statement" => self.wrap(SyntaxKind::FOR_EXPR, at, |me| me.compound_parts(node)),
            "while_statement" => self.wrap(SyntaxKind::WHILE_EXPR, at, |me| me.compound_parts(node)),
            "try_statement" => self.wrap(TRY_STMT, at, |me| me.compound_parts(node)),
            "match_statement" => self.wrap(SyntaxKind::MATCH_EXPR, at, |me| me.compound_parts(node)),
            _ => self.wrap(SyntaxKind::BLOCK_EXPR, at, |me| {
                me.each(node, |me, field, child| match (field, child.kind()) {
                    (Some("body"), _) => me.body(child, SyntaxKind::STMT_LIST, Place::Block),
                    // The word is no modifier of the block: the block runs in its function.
                    (_, "async") => me.token(SyntaxKind::BUILTIN_KW, child),
                    (_, "with_clause") => me.each(child, |me, _, item| me.python(item)),
                    _ => me.python(child),
                });
            }),
        }
    }

    /// `if c: …` with its `elif` and `else` branches: an `elif` is the `if` in the `else`
    /// branch, as `else if` is.
    fn branch(&mut self, at: usize, head: &[(Option<&str>, Node<'_>)], tail: &[Node<'_>]) {
        self.wrap(SyntaxKind::IF_EXPR, at, |me| {
            for (field, child) in head {
                me.compound_part(*field, *child);
            }
            match tail.split_first() {
                Some((first, rest)) if first.kind() == "elif_clause" => me.branch(me.start(*first), &Lower::children(*first), rest),
                Some((first, rest)) => {
                    me.compound_parts(*first);
                    for node in rest {
                        me.python(*node);
                    }
                }
                None => {}
            }
        });
    }

    fn compound_parts(&mut self, node: Node<'_>) {
        self.each(node, |me, field, child| me.compound_part(field, child));
    }

    pub(super) fn compound_part(&mut self, field: Option<&str>, node: Node<'_>) {
        match (field, node.kind()) {
            (Some("left"), _) => self.target(node),
            (_, "async") => self.token(SyntaxKind::BUILTIN_KW, node),
            (_, "block") if node.child_by_field_name("alternative").is_some() => {
                let first = self.text[self.at..].find(OPEN).map_or(self.at, |mark| self.at + mark);
                self.wrap(SyntaxKind::MATCH_ARM_LIST, first, |me| {
                    me.mark(OPEN);
                    me.each(node, |me, _, child| me.python(child));
                    me.close_mark(CLOSE);
                });
            }
            (_, "block") => self.block_expr(node),
            (_, "else_clause" | "finally_clause") => self.compound_parts(node),
            (_, "except_clause" | "except_group_clause") => self.wrap(SyntaxKind::MATCH_ARM, self.start(node), |me| me.handler(node)),
            _ => self.python(node),
        }
    }

    /// `except E as e: …`: the class is the pattern of the arm, and `e` is a binding.
    fn handler(&mut self, node: Node<'_>) {
        self.each(node, |me, field, child| match (field, child.kind()) {
            (_, "block") => me.block_expr(child),
            (Some("alias"), _) | (_, "as_pattern_target") => me.target(child),
            (_, "as_pattern") => me.handler(child),
            _ if child.is_named() => me.wrap(SyntaxKind::LITERAL_PAT, me.start(child), |me| me.python(child)),
            _ => me.leaf(child),
        });
    }
}
