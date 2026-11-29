//! The conversion of a Rust expression of an intent file to an `Expr`.

use ra_ap_syntax::AstNode;
use ra_ap_syntax::ast::{self, HasArgList, HasGenericArgs};

use super::{Conv, expr, ipath, rtype};
use crate::{BinOp, Error, Expr, ExprKind, IPath, Lit, Place, Stmt, UnOp};

/// One expression while it is converted: the converter of its text, its place, and its text.
pub(super) struct ExprConv<'c> {
    conv: &'c Conv<'c>,
    place: Place,
    text: String,
}

impl<'c> ExprConv<'c> {
    pub(super) fn new(conv: &'c Conv<'c>, e: &ast::Expr) -> ExprConv<'c> {
        ExprConv {
            conv,
            place: conv.node_place(e.syntax()),
            text: e.syntax().text().to_string(),
        }
    }

    /// The expression with this kind, at the place and with the text of the expression.
    fn done(self, kind: ExprKind) -> Expr {
        Expr {
            kind,
            place: self.place,
            text: self.text,
        }
    }

    /// The expression `Other` with a text for a construct that an intent cannot have.
    fn other(self, what: &str) -> Expr {
        self.done(ExprKind::Other(what.into()))
    }

    /// An error at the place of the expression.
    fn error(&self, message: impl Into<String>) -> Error {
        Error {
            place: self.place.clone(),
            message: message.into(),
        }
    }

    /// The conversion of an inner expression; an error names `what` when it is not there.
    fn boxed(&self, inner: Option<ast::Expr>, what: &str) -> Result<Box<Expr>, Error> {
        match inner {
            Some(inner) => Ok(Box::new(expr(self.conv, &inner)?)),
            None => Err(self.error(format!("expected {what}"))),
        }
    }

    /// The conversion of each argument of a call.
    fn args(&self, list: Option<ast::ArgList>) -> Result<Vec<Expr>, Error> {
        list.into_iter()
            .flat_map(|list| list.args())
            .map(|arg| expr(self.conv, &arg))
            .collect::<Result<Vec<_>, _>>()
    }

    pub(super) fn convert(self, e: &ast::Expr) -> Result<Expr, Error> {
        match e {
            ast::Expr::Literal(literal) => self.literal(literal),
            ast::Expr::PathExpr(path) => {
                let kind = match path.path() {
                    Some(path) => ExprKind::Path(ipath(self.conv, &path)?),
                    None => ExprKind::Other(self.text.clone()),
                };
                Ok(self.done(kind))
            }
            ast::Expr::ParenExpr(paren) => expr(self.conv, &paren.expr().ok_or_else(|| self.error("expected an expression in `(…)`"))?),
            ast::Expr::PrefixExpr(prefix) => self.prefix(prefix),
            ast::Expr::BinExpr(bin) => self.binary(bin),
            ast::Expr::CallExpr(call) => self.call(call),
            ast::Expr::MethodCallExpr(call) => self.method_call(call),
            ast::Expr::FieldExpr(field) => self.field(field),
            ast::Expr::IndexExpr(index) => {
                let kind = ExprKind::Index(self.boxed(index.base(), "a sequence")?, self.boxed(index.index(), "an index")?);
                Ok(self.done(kind))
            }
            ast::Expr::IfExpr(e) => self.if_expr(e),
            ast::Expr::BlockExpr(block) => self.block(block),
            ast::Expr::ClosureExpr(closure) => self.closure(closure),
            ast::Expr::RefExpr(reference) => self.reference(reference),
            ast::Expr::TupleExpr(tuple) => {
                let kind = ExprKind::Tuple(tuple.fields().map(|item| expr(self.conv, &item)).collect::<Result<_, _>>()?);
                Ok(self.done(kind))
            }
            ast::Expr::CastExpr(cast) => self.cast(cast),
            ast::Expr::RecordExpr(record) => self.record(record),
            ast::Expr::ArrayExpr(array) => self.array(array),
            ast::Expr::MatchExpr(_) => Ok(self.other("`match`")),
            ast::Expr::MacroExpr(_) => Ok(self.other("a macro call")),
            ast::Expr::LoopExpr(_) | ast::Expr::WhileExpr(_) | ast::Expr::ForExpr(_) => Ok(self.other("a loop")),
            ast::Expr::RangeExpr(_) => Ok(self.other("a range")),
            ast::Expr::TryExpr(_) => Ok(self.other("the operator `?`")),
            ast::Expr::ReturnExpr(_) => Ok(self.other("`return`")),
            other => {
                let what = format!(
                    "the construct `{}`",
                    other.syntax().text().to_string().chars().take(40).collect::<String>()
                );
                Ok(self.done(ExprKind::Other(what)))
            }
        }
    }

    /// A literal: an integer of at most 128 bits, a `bool`, a text, a `char`, or another literal.
    fn literal(self, literal: &ast::Literal) -> Result<Expr, Error> {
        let lit = match literal.kind() {
            ast::LiteralKind::IntNumber(number) => match number.value() {
                Ok(value) => Lit::Int(value, number.suffix().map(str::to_string)),
                Err(_) => return Err(self.error(format!("expected an integer that fits in 128 bits, not `{}`", self.text))),
            },
            ast::LiteralKind::Bool(value) => Lit::Bool(value),
            ast::LiteralKind::String(value) => Lit::Str(value.value().map_or_default(|value| value.to_string())),
            ast::LiteralKind::Char(value) => match value.value() {
                Ok(value) => Lit::Char(value),
                Err(_) => Lit::Other(self.text.clone()),
            },
            _ => Lit::Other(self.text.clone()),
        };
        Ok(self.done(ExprKind::Lit(lit)))
    }

    fn prefix(self, prefix: &ast::PrefixExpr) -> Result<Expr, Error> {
        let op = match prefix.op_kind() {
            Some(ast::UnaryOp::Not) => UnOp::Not,
            Some(ast::UnaryOp::Neg) => UnOp::Neg,
            Some(ast::UnaryOp::Deref) => UnOp::Deref,
            None => return Err(self.error("expected an operator")),
        };
        let kind = ExprKind::Unary(op, self.boxed(prefix.expr(), "an operand")?);
        Ok(self.done(kind))
    }

    /// A binary operation. An assignment is `Other`.
    fn binary(self, bin: &ast::BinExpr) -> Result<Expr, Error> {
        let Some(op) = ExprConv::binary_op(bin.op_kind()) else {
            return Ok(self.other("an assignment"));
        };
        let kind = ExprKind::Binary(op, self.boxed(bin.lhs(), "a left operand")?, self.boxed(bin.rhs(), "a right operand")?);
        Ok(self.done(kind))
    }

    /// The operator of a binary operation that is not an assignment.
    fn binary_op(kind: Option<ast::BinaryOp>) -> Option<BinOp> {
        Some(match kind? {
            ast::BinaryOp::LogicOp(ast::LogicOp::And) => BinOp::And,
            ast::BinaryOp::LogicOp(ast::LogicOp::Or) => BinOp::Or,
            ast::BinaryOp::CmpOp(ast::CmpOp::Eq { negated: false }) => BinOp::Eq,
            ast::BinaryOp::CmpOp(ast::CmpOp::Eq { negated: true }) => BinOp::Ne,
            ast::BinaryOp::CmpOp(ast::CmpOp::Ord {
                ordering: ast::Ordering::Less,
                strict: true,
            }) => BinOp::Lt,
            ast::BinaryOp::CmpOp(ast::CmpOp::Ord {
                ordering: ast::Ordering::Less,
                strict: false,
            }) => BinOp::Le,
            ast::BinaryOp::CmpOp(ast::CmpOp::Ord {
                ordering: ast::Ordering::Greater,
                strict: true,
            }) => BinOp::Gt,
            ast::BinaryOp::CmpOp(ast::CmpOp::Ord {
                ordering: ast::Ordering::Greater,
                strict: false,
            }) => BinOp::Ge,
            ast::BinaryOp::ArithOp(op) => match op {
                ast::ArithOp::Add => BinOp::Add,
                ast::ArithOp::Sub => BinOp::Sub,
                ast::ArithOp::Mul => BinOp::Mul,
                ast::ArithOp::Div => BinOp::Div,
                ast::ArithOp::Rem => BinOp::Rem,
                ast::ArithOp::Shl => BinOp::Shl,
                ast::ArithOp::Shr => BinOp::Shr,
                ast::ArithOp::BitXor => BinOp::BitXor,
                ast::ArithOp::BitOr => BinOp::BitOr,
                ast::ArithOp::BitAnd => BinOp::BitAnd,
            },
            ast::BinaryOp::Assignment { .. } => return None,
        })
    }

    /// A call of a path. A call of another value is `Other`.
    fn call(self, call: &ast::CallExpr) -> Result<Expr, Error> {
        let args = self.args(call.arg_list())?;
        let kind = match call.expr() {
            Some(ast::Expr::PathExpr(path)) if path.path().is_some() => ExprKind::Call(ipath(self.conv, &path.path().unwrap())?, args),
            _ => ExprKind::Other("a call of a value that is not a path".into()),
        };
        Ok(self.done(kind))
    }

    /// A method call. A method call with generic arguments is `Other`.
    fn method_call(self, call: &ast::MethodCallExpr) -> Result<Expr, Error> {
        if call.generic_arg_list().is_some() {
            return Ok(self.other("a method call with generic arguments"));
        }
        let name = call.name_ref().map_or_default(|name| name.text().to_string());
        let args = self.args(call.arg_list())?;
        let kind = ExprKind::Method(self.boxed(call.receiver(), "a receiver")?, name, args);
        Ok(self.done(kind))
    }

    /// A field read. `x.0.1` is one float token: two field reads.
    fn field(self, field: &ast::FieldExpr) -> Result<Expr, Error> {
        let name = match field.field_access() {
            Some(ast::FieldKind::Name(name)) => name.text().to_string(),
            Some(ast::FieldKind::Index(token)) => token.text().to_string(),
            None => return Err(self.error("expected a field name")),
        };
        if name.contains('.') {
            let mut inner = self.boxed(field.expr(), "a value")?;
            for part in name.split('.') {
                inner = Box::new(Expr {
                    kind: ExprKind::Field(inner, part.to_string()),
                    place: self.place.clone(),
                    text: self.text.clone(),
                });
            }
            return Ok(*inner);
        }
        let kind = ExprKind::Field(self.boxed(field.expr(), "a value")?, name);
        Ok(self.done(kind))
    }

    /// An `if` with an optional `else`. An `if let` is `Other`.
    fn if_expr(self, e: &ast::IfExpr) -> Result<Expr, Error> {
        if matches!(e.condition(), Some(ast::Expr::LetExpr(_))) {
            return Ok(self.other("`if let`"));
        }
        let then = self.boxed(e.then_branch().map(ast::Expr::BlockExpr), "a block")?;
        let other = match e.else_branch() {
            Some(ast::ElseBranch::Block(block)) => Some(Box::new(expr(self.conv, &ast::Expr::BlockExpr(block))?)),
            Some(ast::ElseBranch::IfExpr(inner)) => Some(Box::new(expr(self.conv, &ast::Expr::IfExpr(inner))?)),
            None => None,
        };
        let kind = ExprKind::If(self.boxed(e.condition(), "a condition")?, then, other);
        Ok(self.done(kind))
    }

    /// A block of `let` and expression statements with an optional tail. A block with a
    /// modifier or a label is `Other`.
    fn block(self, block: &ast::BlockExpr) -> Result<Expr, Error> {
        if block.modifier().is_some() || block.label().is_some() {
            return Ok(self.other("a block with a modifier or a label"));
        }
        let mut stmts = Vec::new();
        let list = block.stmt_list();
        for stmt in list.iter().flat_map(ra_ap_syntax::ast::StmtList::statements) {
            if let Some(what) = self.statement(stmt, &mut stmts)? {
                return Ok(self.other(what));
            }
        }
        let tail = match list.and_then(|list| list.tail_expr()) {
            Some(tail) => Some(Box::new(expr(self.conv, &tail)?)),
            None => None,
        };
        Ok(self.done(ExprKind::Block(stmts, tail)))
    }

    /// Adds one statement of a block: a `let` of a name with a value, or an expression.
    /// Returns the text of `Other` for a statement that an intent cannot have.
    fn statement(&self, stmt: ast::Stmt, stmts: &mut Vec<Stmt>) -> Result<Option<&'static str>, Error> {
        match stmt {
            ast::Stmt::LetStmt(statement) => {
                let name = statement.pat().map_or_default(|pat| pat.syntax().text().to_string());
                let name = name.trim_start_matches("mut ").to_string();
                if !name.chars().all(|c| c.is_alphanumeric() || c == '_') || statement.let_else().is_some() {
                    return Ok(Some("a `let` with a pattern"));
                }
                let ty = match statement.ty() {
                    Some(ty) => Some(rtype(self.conv, &ty)?),
                    None => None,
                };
                let Some(init) = statement.initializer() else {
                    return Ok(Some("a `let` with no value"));
                };
                stmts.push(Stmt::Let(name, ty, expr(self.conv, &init)?));
                Ok(None)
            }
            ast::Stmt::ExprStmt(statement) => {
                if let Some(inner) = statement.expr() {
                    stmts.push(Stmt::Expr(expr(self.conv, &inner)?));
                }
                Ok(None)
            }
            ast::Stmt::Item(_) => Ok(Some("an item in a block")),
        }
    }

    /// A closure with no parameters. A closure with parameters is `Other`.
    fn closure(self, closure: &ast::ClosureExpr) -> Result<Expr, Error> {
        let count = closure.param_list().map_or(0, |list| list.params().count());
        if count > 0 {
            return Ok(self.other("a closure with parameters"));
        }
        let kind = ExprKind::Closure(self.boxed(closure.body(), "a closure body")?);
        Ok(self.done(kind))
    }

    /// A reference. A raw reference is `Other`.
    fn reference(self, reference: &ast::RefExpr) -> Result<Expr, Error> {
        if reference.raw_token().is_some() {
            return Ok(self.other("a raw reference"));
        }
        let kind = ExprKind::Ref(reference.mut_token().is_some(), self.boxed(reference.expr(), "a value")?);
        Ok(self.done(kind))
    }

    fn cast(self, cast: &ast::CastExpr) -> Result<Expr, Error> {
        let Some(ty) = cast.ty() else {
            return Err(self.error("expected a type after `as`"));
        };
        let kind = ExprKind::Cast(self.boxed(cast.expr(), "a value")?, rtype(self.conv, &ty)?);
        Ok(self.done(kind))
    }

    /// A struct expression with a path. A struct expression with `..` is `Other`.
    fn record(self, record: &ast::RecordExpr) -> Result<Expr, Error> {
        let Some(path) = record.path() else {
            return Ok(self.other("a struct expression with no path"));
        };
        let list = record.record_expr_field_list();
        if list.as_ref().is_some_and(|list| list.dotdot_token().is_some()) {
            return Ok(self.other("a struct expression with `..`"));
        }
        let fields = list
            .iter()
            .flat_map(ra_ap_syntax::ast::RecordExprFieldList::fields)
            .map(|field| self.record_field(&field))
            .collect::<Result<Vec<_>, _>>()?;
        let kind = ExprKind::Struct(ipath(self.conv, &path)?, fields);
        Ok(self.done(kind))
    }

    /// One field of a struct expression. A field with no value (`S { a }`) has the value of the
    /// path `a`.
    fn record_field(&self, field: &ast::RecordExprField) -> Result<(String, Expr), Error> {
        let name = field.field_name().map_or_default(|name| name.text().to_string());
        let value = match field.expr() {
            Some(value) => expr(self.conv, &value)?,
            None => Expr {
                kind: ExprKind::Path(IPath {
                    version: None,
                    segments: vec![name.clone()],
                    generics: Vec::new(),
                    place: self.conv.node_place(field.syntax()),
                }),
                place: self.conv.node_place(field.syntax()),
                text: name.clone(),
            },
        };
        Ok((name, value))
    }

    /// An array of items. An array with a repeat count is `Other`.
    fn array(self, array: &ast::ArrayExpr) -> Result<Expr, Error> {
        if array.semicolon_token().is_some() {
            return Ok(self.other("an array with a repeat count"));
        }
        let kind = ExprKind::Array(array.exprs().map(|item| expr(self.conv, &item)).collect::<Result<_, _>>()?);
        Ok(self.done(kind))
    }
}
