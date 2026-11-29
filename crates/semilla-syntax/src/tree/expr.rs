//! The nodes of the expressions.

use super::{Builder, Node};
use crate::rs::{AstNode, SyntaxNode, SyntaxToken, ast, compare, compare_opt};
use ast::{HasArgList, HasAttrs, HasLoopBody};

impl Builder<'_> {
    /// Builds the node of an expression. Parentheses are transparent.
    pub fn expr_node(&self, role: impl Into<String>, expr: &ast::Expr) -> Node {
        use ast::Expr;
        let role = role.into();
        let syntax = expr.syntax();
        match expr {
            Expr::ParenExpr(inner) => match inner.expr() {
                Some(value) => {
                    let mut result = self.expr_node(role, &value);
                    // The parentheses are own tokens of the node.
                    self.fill(&mut result, syntax);
                    result
                }
                None => self.node("other", role, syntax, Vec::new()),
            },
            Expr::Literal(_) => self.node("lit", role, syntax, Vec::new()),
            Expr::PathExpr(_) => self.node("path", role, syntax, Vec::new()),
            Expr::BinExpr(binary) => self.binary_node(role, syntax, binary),
            Expr::PrefixExpr(unary) => with_attr(
                self.operand_node("unary", role, syntax, "operand", unary.expr()),
                token_text(unary.op_token()),
            ),
            Expr::TryExpr(inner) => self.operand_node("try", role, syntax, "operand", inner.expr()),
            Expr::RefExpr(inner) if inner.raw_token().is_none() => {
                let attr = if inner.mut_token().is_some() { "&mut" } else { "&" };
                with_attr(self.operand_node("ref", role, syntax, "operand", inner.expr()), attr.to_string())
            }
            Expr::CastExpr(cast) => with_attr(
                self.operand_node("cast", role, syntax, "operand", cast.expr()),
                compare_opt(cast.ty().as_ref()),
            ),
            Expr::CallExpr(call) => {
                let mut children: Vec<Node> = self.opt_expr("callee", call.expr()).into_iter().collect();
                children.extend(self.expr_list("args", call.arg_list().into_iter().flat_map(|args| args.args())));
                self.node("call", role, syntax, children)
            }
            Expr::MethodCallExpr(call) => self.method_call_node(role, syntax, call),
            Expr::FieldExpr(field) => with_attr(
                self.operand_node("field", role, syntax, "base", field.expr()),
                field.name_ref().map_or_default(|name| name.text().to_string()),
            ),
            Expr::IndexExpr(index) => self.pair_node(
                "index",
                role,
                syntax,
                self.opt_expr("base", index.base()),
                self.opt_expr("index", index.index()),
            ),
            Expr::RecordExpr(record) => self.record_node(role, syntax, record),
            Expr::TupleExpr(tuple) => self.node("tuple", role, syntax, self.expr_list("elems", tuple.fields())),
            Expr::ArrayExpr(array) if array.semicolon_token().is_none() => self.node("array", role, syntax, self.expr_list("elems", array.exprs())),
            Expr::IfExpr(expr_if) => self.if_node(role, syntax, expr_if),
            Expr::LetExpr(expr_let) => self.pair_node(
                "let_cond",
                role,
                syntax,
                expr_let.pat().map(|pat| self.pattern_node("pat", &pat)),
                self.opt_expr("scrutinee", expr_let.expr()),
            ),
            Expr::MatchExpr(expr_match) => self.match_node(role, syntax, expr_match),
            Expr::ForExpr(for_loop) => self.for_node(role, syntax, for_loop),
            Expr::WhileExpr(while_loop) => self.pair_node(
                "while",
                role,
                syntax,
                self.opt_expr("cond", while_loop.condition()),
                while_loop.loop_body().map(|body| self.block("body", &body)),
            ),
            Expr::LoopExpr(loop_expr) => self.node(
                "loop",
                role,
                syntax,
                loop_expr.loop_body().map(|body| self.block("body", &body)).into_iter().collect(),
            ),
            Expr::BlockExpr(block_expr) => self.block_expr_node(role, syntax, block_expr),
            Expr::ClosureExpr(closure) => self.closure_node(role, syntax, closure),
            Expr::ReturnExpr(ret) => self.operand_node("return", role, syntax, "value", ret.expr()),
            Expr::BreakExpr(brk) => self.operand_node("break", role, syntax, "value", brk.expr()),
            Expr::ContinueExpr(_) => self.node("continue", role, syntax, Vec::new()),
            Expr::RangeExpr(range) => {
                use ast::RangeItem;
                let node = self.pair_node(
                    "range",
                    role,
                    syntax,
                    self.opt_expr("start", range.start()),
                    self.opt_expr("end", range.end()),
                );
                with_attr(node, token_text(range.op_token()))
            }
            Expr::AwaitExpr(await_expr) => self.operand_node("await", role, syntax, "operand", await_expr.expr()),
            Expr::MacroExpr(mac) => match mac.macro_call() {
                Some(call) => self.macro_node(role, syntax, &call),
                None => self.node("other", role, syntax, Vec::new()),
            },
            _ => self.node("other", role, syntax, Vec::new()),
        }
    }

    /// A node with at most one child: the expression `operand` with the role `operand_role`.
    fn operand_node(&self, kind: &'static str, role: String, syntax: &SyntaxNode, operand_role: &str, operand: Option<ast::Expr>) -> Node {
        self.node(kind, role, syntax, self.opt_expr(operand_role, operand).into_iter().collect())
    }

    /// A node with the children `first` and `second`, if they exist.
    fn pair_node(&self, kind: &'static str, role: String, syntax: &SyntaxNode, first: Option<Node>, second: Option<Node>) -> Node {
        self.node(kind, role, syntax, [first, second].into_iter().flatten().collect())
    }

    /// The nodes of a list of expressions, with the roles `prefix[0]`, `prefix[1]`, and so on.
    fn expr_list(&self, prefix: &str, exprs: impl Iterator<Item = ast::Expr>) -> Vec<Node> {
        exprs
            .enumerate()
            .map(|(index, arg)| self.expr_node(format!("{prefix}[{index}]"), &arg))
            .collect()
    }

    /// A binary operation. An assignment has no operator attribute; an operation and a compound
    /// assignment have the operator text.
    fn binary_node(&self, role: String, syntax: &SyntaxNode, binary: &ast::BinExpr) -> Node {
        let children = [self.opt_expr("lhs", binary.lhs()), self.opt_expr("rhs", binary.rhs())]
            .into_iter()
            .flatten()
            .collect();
        match binary.op_kind() {
            Some(ast::BinaryOp::Assignment { op: None }) => self.node("assign", role, syntax, children),
            _ => with_attr(self.node("binary", role, syntax, children), token_text(binary.op_token())),
        }
    }

    fn method_call_node(&self, role: String, syntax: &SyntaxNode, call: &ast::MethodCallExpr) -> Node {
        let mut children: Vec<Node> = self.opt_expr("recv", call.receiver()).into_iter().collect();
        children.extend(self.expr_list("args", call.arg_list().into_iter().flat_map(|args| args.args())));
        with_attr(
            self.node("method_call", role, syntax, children),
            call.name_ref().map_or_default(|name| name.text().to_string()),
        )
    }

    /// A struct expression: a child for each field with a value, with the role `fields[NAME]`.
    fn record_node(&self, role: String, syntax: &SyntaxNode, record: &ast::RecordExpr) -> Node {
        let children = record
            .record_expr_field_list()
            .into_iter()
            .flat_map(|fields| fields.fields())
            .filter_map(|field| {
                let name = field.field_name().map_or_default(|name| name.text().to_string());
                field.expr().map(|value| self.expr_node(format!("fields[{name}]"), &value))
            })
            .collect();
        with_attr(self.node("struct", role, syntax, children), compare_opt(record.path().as_ref()))
    }

    fn if_node(&self, role: String, syntax: &SyntaxNode, expr_if: &ast::IfExpr) -> Node {
        let mut children: Vec<Node> = self.opt_expr("cond", expr_if.condition()).into_iter().collect();
        children.extend(expr_if.then_branch().map(|then| self.block("then", &then)));
        match expr_if.else_branch() {
            Some(ast::ElseBranch::Block(else_block)) => children.push(self.block("else", &else_block)),
            Some(ast::ElseBranch::IfExpr(else_if)) => children.push(self.expr_node("else", &ast::Expr::IfExpr(else_if))),
            None => {}
        }
        self.node("if", role, syntax, children)
    }

    /// A `match`: the scrutinee, then for each arm its pattern, its guard, and its body.
    fn match_node(&self, role: String, syntax: &SyntaxNode, expr_match: &ast::MatchExpr) -> Node {
        let mut children: Vec<Node> = self.opt_expr("scrutinee", expr_match.expr()).into_iter().collect();
        for (index, arm) in expr_match.match_arm_list().into_iter().flat_map(|arms| arms.arms()).enumerate() {
            children.extend(arm.pat().map(|pat| self.pattern_node(&format!("arm[{index}].pat"), &pat)));
            if let Some(guard) = arm.guard().and_then(|guard| guard.condition()) {
                children.push(self.expr_node(format!("arm[{index}].guard"), &guard));
            }
            children.extend(arm.expr().map(|body| match &body {
                ast::Expr::BlockExpr(block) if block.modifier().is_none() && block.attrs().next().is_none() => {
                    self.block(format!("arm[{index}].body"), block)
                }
                other => self.expr_node(format!("arm[{index}].body"), other),
            }));
        }
        self.node("match", role, syntax, children)
    }

    fn for_node(&self, role: String, syntax: &SyntaxNode, for_loop: &ast::ForExpr) -> Node {
        let children = [
            for_loop.pat().map(|pat| self.pattern_node("pat", &pat)),
            self.opt_expr("iter", for_loop.iterable()),
            for_loop.loop_body().map(|body| self.block("body", &body)),
        ]
        .into_iter()
        .flatten()
        .collect();
        self.node("for", role, syntax, children)
    }

    /// A block expression. A block with a modifier of another kind is `other`.
    fn block_expr_node(&self, role: String, syntax: &SyntaxNode, block_expr: &ast::BlockExpr) -> Node {
        let kind = match block_expr.modifier() {
            None | Some(ast::BlockModifier::Label(_)) => "block_expr",
            Some(ast::BlockModifier::Unsafe(_)) => "unsafe",
            Some(ast::BlockModifier::Async(_)) => "async",
            Some(ast::BlockModifier::Const(_)) => "const_block",
            Some(_) => return self.node("other", role, syntax, Vec::new()),
        };
        let body = block_expr.stmt_list().map(|list| self.stmt_list("body", &list));
        self.node(kind, role, syntax, body.into_iter().collect())
    }

    /// A closure. A body that is a plain block is a block node (`closure_block`); the attribute
    /// has the compare texts of the parameters.
    fn closure_node(&self, role: String, syntax: &SyntaxNode, closure: &ast::ClosureExpr) -> Node {
        let body = closure.body();
        let block = match &body {
            Some(ast::Expr::BlockExpr(block)) if matches!(block.modifier(), None | Some(ast::BlockModifier::Label(_))) => Some(block),
            _ => None,
        };
        let kind = if block.is_some() { "closure_block" } else { "closure" };
        let child = match (block, &body) {
            (Some(block), _) => Some(self.block("body", block)),
            (None, Some(other)) => Some(self.expr_node("body", other)),
            (None, None) => None,
        };
        let params: Vec<String> = closure
            .param_list()
            .into_iter()
            .flat_map(|list| list.params())
            .map(|param| compare(&param))
            .collect();
        with_attr(self.node(kind, role, syntax, child.into_iter().collect()), params.join(", "))
    }
}

fn with_attr(mut node: Node, attr: String) -> Node {
    node.attr = Some(attr);
    node
}

fn token_text(token: Option<SyntaxToken>) -> String {
    token.map_or_default(|token| token.text().to_string())
}
