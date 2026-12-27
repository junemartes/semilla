//! The lowering of the statements that the languages with blocks in braces share: the choices, the
//! loops, the jumps, the labels, and the handlers. Their grammars give the same names to these
//! nodes. A language implements [`Braces`] for the parts that are its own.

use tree_sitter::Node;

use super::lower::Lower;
use super::spec::Grammar;
use super::{Lang, OTHER_EXPR, Parsed, THROW, TRY_STMT};
use crate::rs::SyntaxKind;

/// The statements of a language with blocks in braces.
pub(super) trait Braces: Grammar {
    /// The nodes that are a block `{ … }`.
    const BLOCKS: &'static [&'static str];
    /// The nodes that are attributes of the declaration after them.
    const ATTRIBUTES: &'static [&'static str];

    /// Writes a statement or a declaration.
    fn stmt(low: &mut Lower<'_, Self>, node: Node<'_>);

    /// Writes a statement or a declaration of the top level of a file.
    fn item(low: &mut Lower<'_, Self>, node: Node<'_>) {
        Self::stmt(low, node);
    }

    /// Writes the code of a list that the grammar does not get, before byte `to`: the start of the
    /// next statement, or the end of the list.
    fn between(_: &mut Lower<'_, Self>, _to: usize) {}

    /// Writes a pattern that binds names.
    fn pattern(low: &mut Lower<'_, Self>, node: Node<'_>);

    /// The kind of a statement that has bodies; `None` for each other statement.
    fn control(node: Node<'_>) -> Option<SyntaxKind> {
        Lower::<Self>::control_kind(node)
    }

    /// Writes the parts of a statement that has bodies.
    fn parts(low: &mut Lower<'_, Self>, node: Node<'_>) {
        low.each(node, Self::part);
    }

    /// Writes a part of a statement that has bodies.
    fn part(low: &mut Lower<'_, Self>, field: Option<&str>, node: Node<'_>) {
        low.control_part(field, node);
    }
}

impl<L: Braces> Lower<'_, L> {
    /// The tree of a file: `code` is the marked text `marked` as the grammar reads it.
    pub(super) fn file(lang: Lang, marked: &str, code: &str) -> Parsed {
        let tree = lang.tree(code);
        let mut low: Lower<'_, L> = Lower::new(lang, marked, None);
        // The root starts at the first byte: it holds the comments above the first node.
        low.wrap(SyntaxKind::SOURCE_FILE, 0, |low| {
            low.each(tree.root_node(), |me, _, child| {
                L::between(me, me.start(child));
                L::item(me, child);
            });
            L::between(low, marked.len());
            low.gap(marked.len());
        });
        low.finish(tree.root_node())
    }

    /// Opens a node of a declaration, and writes the attributes and the words before it.
    pub(super) fn open_led(&mut self, kind: SyntaxKind, node: Node<'_>, lead: &[Node<'_>]) {
        self.open(kind, self.start(*lead.first().unwrap_or(&node)));
        self.lead_nodes(lead);
    }

    pub(super) fn lead_nodes(&mut self, lead: &[Node<'_>]) {
        let attribute = |node: &Node<'_>| L::ATTRIBUTES.contains(&node.kind());
        let runs = lead.chunk_by(|a, b| attribute(a) == attribute(b));
        runs.for_each(|run| self.lead_run(run));
    }

    /// The words of a run are the visibility of the declaration, and each attribute is a node.
    fn lead_run(&mut self, run: &[Node<'_>]) {
        if L::ATTRIBUTES.contains(&run[0].kind()) {
            return run.iter().copied().for_each(|node| self.any(node));
        }
        self.wrap(SyntaxKind::VISIBILITY, self.start(run[0]), |me| {
            run.iter().copied().for_each(|node| me.leaf(node));
        });
    }

    /// A block `{ … }`, or one statement in the place of a block.
    pub(super) fn block(&mut self, node: Node<'_>) {
        let at = self.start(node);
        self.wrap(SyntaxKind::BLOCK_EXPR, at, |me| {
            me.wrap(SyntaxKind::STMT_LIST, at, |me| me.statements(node));
        });
    }

    /// The statements of a list with its brackets: `visit` writes one.
    pub(super) fn list(&mut self, node: Node<'_>, visit: impl Fn(&mut Self, Node<'_>)) {
        self.each(node, |me, _, child| {
            L::between(me, me.start(child));
            if child.is_named() { visit(me, child) } else { me.leaf(child) }
        });
    }

    /// The statements of a block with its braces, or one statement.
    fn statements(&mut self, node: Node<'_>) {
        if L::BLOCKS.contains(&node.kind()) {
            self.list(node, L::stmt);
        } else {
            L::stmt(self, node);
        }
    }

    /// The value of a branch of `a ? b : c`: a block of one expression.
    pub(super) fn value_block(&mut self, node: Node<'_>) {
        let at = self.start(node);
        self.wrap(SyntaxKind::BLOCK_EXPR, at, |me| me.wrap(SyntaxKind::STMT_LIST, at, |me| me.any(node)));
    }

    /// `a ? b : c`: a choice with two blocks of one expression.
    pub(super) fn ternary(&mut self, node: Node<'_>) {
        self.wrap(SyntaxKind::IF_EXPR, self.start(node), |me| {
            me.each(node, |me, field, child| match field {
                Some("consequence" | "alternative") => me.value_block(child),
                _ => me.any(child),
            });
        });
    }

    /// A statement as an expression of the kind `kind`, with its `;` after it. `visit` writes each
    /// other part.
    pub(super) fn keyword<'t>(&mut self, node: Node<'t>, kind: SyntaxKind, mut visit: impl FnMut(&mut Self, Option<&'t str>, Node<'t>)) {
        let (semi, parts): (Vec<_>, Vec<_>) = Self::children(node).into_iter().partition(|(_, child)| child.kind() == ";");
        self.wrap(kind, self.start(node), |me| {
            for (field, child) in parts {
                visit(me, field, child);
            }
        });
        for (_, child) in semi {
            self.leaf(child);
        }
    }

    /// A jump or another statement of one keyword with its value or its label, as an expression of
    /// the kind `kind`.
    fn jump(&mut self, node: Node<'_>, kind: SyntaxKind) {
        self.keyword(node, kind, |me, field, child| match (field, child.kind()) {
            (Some("label"), _) | (_, "label_name") => me.label(child),
            _ => me.any(child),
        });
    }

    fn jump_kind(kind: &str) -> Option<SyntaxKind> {
        Some(match kind {
            "return_statement" | "co_return_statement" => SyntaxKind::RETURN_EXPR,
            "throw_statement" => THROW,
            // The `yield` of Java gives the value of a switch and ends it.
            "break_statement" | "goto_statement" | "fallthrough_statement" | "yield_statement" => SyntaxKind::BREAK_EXPR,
            "continue_statement" => SyntaxKind::CONTINUE_EXPR,
            "co_yield_statement" => SyntaxKind::YIELD_EXPR,
            "debugger_statement" | "assert_statement" | "go_statement" | "defer_statement" => OTHER_EXPR,
            _ => return None,
        })
    }

    /// A statement of a keyword and its parts, or an expression with its `;`.
    pub(super) fn plain(&mut self, node: Node<'_>, lead: &[Node<'_>]) {
        self.open_led(SyntaxKind::EXPR_STMT, node, lead);
        self.plain_parts(node);
        self.close();
    }

    pub(super) fn plain_parts(&mut self, node: Node<'_>) {
        match (Self::jump_kind(node.kind()), node.kind()) {
            (Some(kind), _) => self.jump(node, kind),
            (None, "do_statement") => self.keyword(node, SyntaxKind::LOOP_EXPR, L::part),
            _ if L::control(node).is_some() || node.kind() == "labeled_statement" => self.control(node, None),
            _ if L::kind(node.kind()).is_some() => self.any(node),
            _ => self.inside(node),
        }
    }

    pub(super) fn label(&mut self, node: Node<'_>) {
        self.name(SyntaxKind::LIFETIME, node, SyntaxKind::LIFETIME_IDENT);
    }

    pub(super) fn control_kind(node: Node<'_>) -> Option<SyntaxKind> {
        Some(match node.kind() {
            "if_statement" => SyntaxKind::IF_EXPR,
            "while_statement" => SyntaxKind::WHILE_EXPR,
            "for_statement" | "for_in_statement" | "enhanced_for_statement" | "for_range_loop" => SyntaxKind::FOR_EXPR,
            "switch_statement" | "switch_expression" => SyntaxKind::MATCH_EXPR,
            "do_statement" => SyntaxKind::LOOP_EXPR,
            "try_statement" | "try_with_resources_statement" => TRY_STMT,
            "with_statement" | "synchronized_statement" => SyntaxKind::BLOCK_EXPR,
            _ => return None,
        })
    }

    /// A statement with bodies: each body is a block. `label` is the statement of the label before
    /// it.
    pub(super) fn control(&mut self, node: Node<'_>, label: Option<Node<'_>>) {
        let at = self.start(label.unwrap_or(node));
        if let Some(kind) = L::control(node) {
            self.open(kind, at);
            self.label_of(label);
            L::parts(self, node);
            return self.close();
        }
        if label.is_some() {
            return self.wrap(SyntaxKind::BLOCK_EXPR, at, |me| {
                me.label_of(label);
                me.wrap(SyntaxKind::STMT_LIST, me.start(node), |me| me.statements(node));
            });
        }
        match Self::labeled(node) {
            Some(body) => self.control(body, Some(node)),
            // A statement with no body, in an error.
            None => self.inside(node),
        }
    }

    /// The statement after the label of a labeled statement: its last part.
    fn labeled(node: Node<'_>) -> Option<Node<'_>> {
        let (_, last) = Self::children(node).pop().filter(|_| node.kind() == "labeled_statement")?;
        last.is_named().then_some(last)
    }

    /// The label of the labeled statement `node`: each part before its statement.
    fn label_of(&mut self, node: Option<Node<'_>>) {
        if let Some(node) = node {
            let mut parts = Self::children(node);
            parts.pop();
            self.wrap(SyntaxKind::LABEL, self.start(node), |me| {
                for (_, child) in parts {
                    if child.is_named() {
                        me.label(child);
                    } else {
                        me.leaf(child);
                    }
                }
            });
        }
    }

    /// Writes a part of a statement with bodies by its field and its kind. The brackets around a
    /// condition are tokens of the statement, so the condition is its child.
    pub(super) fn control_part(&mut self, field: Option<&str>, node: Node<'_>) {
        match (field, node.kind()) {
            (Some("alternative"), "if_statement") => self.control(node, None),
            (_, "else_clause") => self.each(node, |me, _, child| match child.kind() {
                "else" => me.leaf(child),
                "if_statement" => me.control(child, None),
                _ => me.block(child),
            }),
            (_, "catch_clause") => self.handler(node),
            (_, "finally_clause") => self.each(node, |me, _, child| if child.is_named() { me.block(child) } else { me.leaf(child) }),
            (Some("body" | "consequence" | "alternative"), _) => self.block(node),
            (_, "condition_clause") | (Some("condition" | "value" | "object"), "parenthesized_expression") => self.inside(node),
            _ => self.any(node),
        }
    }

    /// A handler of a `try`: an arm whose pattern is the error.
    fn handler(&mut self, node: Node<'_>) {
        self.wrap(SyntaxKind::MATCH_ARM, self.start(node), |me| {
            me.each(node, |me, field, child| match field {
                Some("body") => me.block(child),
                _ if child.is_named() => L::pattern(me, child),
                _ => me.leaf(child),
            });
        });
    }

    /// The arms of a switch, between its braces.
    pub(super) fn arms(&mut self, node: Node<'_>, visit: impl FnMut(&mut Self, Node<'_>)) {
        self.wrap(SyntaxKind::MATCH_ARM_LIST, self.start(node), |me| me.named(node, visit));
    }

    /// `case v: …` and `default: …`: an arm whose body is a block with no braces. `parts` are the
    /// children of the arm; the first `:` is the end of its head.
    pub(super) fn arm(&mut self, node: Node<'_>) {
        self.wrap(SyntaxKind::MATCH_ARM, self.start(node), |me| {
            let all = Self::children(node);
            let colon = all.iter().position(|(_, child)| child.kind() == ":").map_or(all.len(), |at| at + 1);
            all[..colon].iter().for_each(|(_, child)| me.arm_head(*child));
            me.arm_body(&all[colon..]);
        });
    }

    pub(super) fn arm_head(&mut self, node: Node<'_>) {
        match node.kind() {
            "default" => self.wrap(SyntaxKind::WILDCARD_PAT, self.start(node), |me| me.leaf(node)),
            _ if node.is_named() => self.wrap(SyntaxKind::LITERAL_PAT, self.start(node), |me| me.any(node)),
            _ => self.leaf(node),
        }
    }

    /// The statements of an arm with no braces.
    pub(super) fn arm_body(&mut self, parts: &[(Option<&str>, Node<'_>)]) {
        let at = parts.first().map_or(self.at, |(_, first)| self.start(*first));
        self.wrap(SyntaxKind::BLOCK_EXPR, at, |me| {
            me.wrap(SyntaxKind::STMT_LIST, at, |me| parts.iter().for_each(|(_, child)| L::stmt(me, *child)));
        });
    }
}
