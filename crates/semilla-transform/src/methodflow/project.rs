//! An interactive review includes the paths of both trees. For an untouched
//! method the viewer needs source syntax, without a second copy of the body.
//! The reader resolves continuations, jump targets and parents on demand.

use semilla_core::methodflow::{Expression, MethodSource, ProjectFlow, Syntax};
use semilla_core::view::Status;
use semilla_syntax::rs::{
    AstNode, SyntaxNode,
    ast::{self, Expr, HasLoopBody},
};

use super::{Method, Prov, Source, Span};
use crate::Files;
use crate::check::FileDiff;
use crate::elems::Els;

impl Files {
    /// Complete the interactive index with paths and untouched files that
    /// replay can skip. A file with edits already has its paired methods.
    pub fn index_project(&self, new: &Files, project: &mut ProjectFlow) {
        for (path, old) in &self.texts {
            let status = match new.texts.get(path) {
                None => Status::Removed,
                Some(text) if text != old => Status::Changed,
                Some(_) => self.index_equal(new, project, path, old),
            };
            project.files.insert(path.clone(), status);
        }
        project.files.extend(
            new.texts
                .keys()
                .filter(|p| !self.texts.contains_key(*p))
                .map(|p| (p.clone(), Status::Added)),
        );
    }

    fn index_equal(&self, new: &Files, project: &mut ProjectFlow, path: &str, text: &str) -> Status {
        if FileDiff::is_rust(path) && !self.non_utf8.contains(path) {
            let src = Source::parse(text);
            let els = Els::of(&src);
            project.items.extend(els.unchanged_items(path, &src));
            project
                .context
                .extend(Method::in_file(path, &src, &els, None, false).map(|method| method.outline(None)));
        }
        if self.mode_differs(new, path) { Status::Changed } else { Status::Same }
    }
}

impl Method<'_> {
    pub(super) fn outline(&self, before: Option<&Self>) -> MethodSource {
        let body = match &self.body {
            Expr::BlockExpr(block) => self.block(block),
            expr => self.expression(expr),
        };
        MethodSource {
            old: before.unwrap_or(self).site.clone(),
            new: self.site.clone(),
            statements: Vec::new(),
            body,
        }
    }

    fn original_line(&self, start: usize) -> Option<usize> {
        let map = self.map?;
        let Prov::Old { file, index, .. } = &map.toks[self.file].0[start] else {
            return None;
        };
        let src = &map.old[file];
        Some(src.tokens.line(src.tokens.toks[*index].start))
    }

    fn source_part(&self, sections: &[Span], inputs: Vec<Expression>, form: Syntax) -> Expression {
        let start = sections[0].0;
        let line = self.line(start);
        Expression {
            line,
            old_line: self.original_line(start).filter(|old| *old != line),
            text: self.caption(sections),
            chains: self.calls.in_sections(sections),
            inputs,
            form,
        }
    }

    fn part(&self, span: Span, inputs: &[Expr], form: Syntax) -> Expression {
        let parts = self.sections(span, inputs);
        self.source_part(&parts, inputs.iter().flat_map(|e| self.expression(e)).collect(), form)
    }

    fn plain(&self, node: &SyntaxNode, form: Syntax) -> Expression {
        self.part(self.span(node), &Self::inputs(node, false), form)
    }

    fn block(&self, body: &ast::BlockExpr) -> Vec<Expression> {
        body.statements()
            .flat_map(|stmt| self.statement(stmt))
            .chain(body.tail_expr().iter().flat_map(|expr| self.expression(expr)))
            .collect()
    }

    fn statement(&self, stmt: ast::Stmt) -> Vec<Expression> {
        match stmt {
            ast::Stmt::Item(_) => Vec::new(),
            ast::Stmt::ExprStmt(item) => self.optional(item.expr()),
            ast::Stmt::LetStmt(item) => {
                if let Some(other) = item.let_else().and_then(|part| part.block_expr()) {
                    let span = (self.span(item.syntax()).0, self.span(other.syntax()).0);
                    let inputs = item.initializer().map_or_else(Vec::new, |e| Self::inputs(e.syntax(), true));
                    return vec![self.part(span, &inputs, Syntax::LetElse { failure: self.block(&other) })];
                }
                vec![self.plain(item.syntax(), Syntax::Statement)]
            }
        }
    }

    fn optional(&self, expr: Option<Expr>) -> Vec<Expression> {
        expr.map_or_else(Vec::new, |expr| self.expression(&expr))
    }

    fn expression(&self, expr: &Expr) -> Vec<Expression> {
        let span = self.span(expr.syntax());
        let form = match expr {
            Expr::BlockExpr(body) if body.async_token().is_none() => {
                let Some(parts) = self.block_header(body) else { return self.block(body) };
                let name = body.label().and_then(|l| l.lifetime()).map(|n| n.to_string());
                return vec![self.source_part(
                    &parts,
                    Vec::new(),
                    Syntax::Block {
                        name,
                        catches: body.try_block_modifier().is_some(),
                        body: self.block(body),
                    },
                )];
            }
            Expr::IfExpr(item) => return self.choice(item),
            Expr::MatchExpr(item) => return self.arms(item),
            Expr::WhileExpr(item) => return self.repeat(item, item.condition(), "while"),
            Expr::ForExpr(item) => return self.repeat(item, item.iterable(), "for"),
            Expr::LoopExpr(item) => return self.repeat(item, None, "loop"),
            Expr::BinExpr(binary)
                if let Some(and) = Self::logical(binary)
                    && let Some(lhs) = binary.lhs() =>
            {
                let limit = binary.rhs().map_or(span.1, |e| self.span(e.syntax()).0);
                let left = Box::new(self.condition(&lhs, (span.0, limit)));
                return vec![self.part(
                    (span.0, span.0),
                    &[],
                    Syntax::Logical {
                        and,
                        left,
                        right: self.optional(binary.rhs()),
                    },
                )];
            }
            Expr::ReturnExpr(_) => Syntax::Return,
            Expr::BreakExpr(item) => Syntax::Break {
                name: item.lifetime().map(|n| n.to_string()),
            },
            Expr::ContinueExpr(item) => Syntax::Continue {
                name: item.lifetime().map(|n| n.to_string()),
            },
            Expr::TryExpr(_) => Syntax::Try,
            _ => Syntax::Statement,
        };
        vec![self.plain(expr.syntax(), form)]
    }

    fn condition(&self, expr: &Expr, span: Span) -> Expression {
        if let Expr::BinExpr(binary) = expr
            && let Some(and) = Self::logical(binary)
            && let (Some(a), Some(b)) = (binary.lhs(), binary.rhs())
        {
            let mid = self.span(a.syntax()).1;
            let left = Box::new(self.condition(&a, (span.0, mid)));
            let right = vec![self.condition(&b, (mid, span.1))];
            return self.part((span.0, span.0), &[], Syntax::Logical { and, left, right });
        }
        self.part(span, &Self::inputs(expr.syntax(), true), Syntax::Statement)
    }

    fn choice(&self, item: &ast::IfExpr) -> Vec<Expression> {
        let Some(test) = item.condition() else { return Vec::new() };
        let start = self.span(item.syntax()).0;
        let condition = Box::new(self.condition(&test, (start, self.span(test.syntax()).1)));
        let yes = item.then_branch().map_or_else(Vec::new, |body| self.block(&body));
        let no = item.else_branch().map_or_else(Vec::new, |other| match other {
            ast::ElseBranch::Block(body) => self.block(&body),
            ast::ElseBranch::IfExpr(nested) => self.choice(&nested),
        });
        vec![self.part((start, start), &[], Syntax::If { condition, yes, no })]
    }

    fn arms(&self, item: &ast::MatchExpr) -> Vec<Expression> {
        let (Some(value), Some(list)) = (item.expr(), item.match_arm_list()) else {
            return Vec::new();
        };
        let span = (self.span(item.syntax()).0, self.span(value.syntax()).1);
        let arms = list
            .arms()
            .filter_map(|arm| {
                let pattern = arm.pat()?;
                let wildcard = matches!(pattern, ast::Pat::WildcardPat(_));
                let guard = arm
                    .guard()
                    .and_then(|test| {
                        let cond = test.syntax().children().find_map(Expr::cast)?;
                        Some(self.condition(&cond, self.span(test.syntax())))
                    })
                    .into_iter()
                    .collect();
                let body = self.optional(arm.expr());
                Some(self.part(self.span(pattern.syntax()), &[], Syntax::Arm { wildcard, guard, body }))
            })
            .collect();
        vec![self.part(span, &Self::inputs(value.syntax(), true), Syntax::Match { arms })]
    }

    fn repeat(&self, item: &impl HasLoopBody, test: Option<Expr>, keyword: &str) -> Vec<Expression> {
        let Some(body) = item.loop_body() else { return Vec::new() };
        let name = item.label().and_then(|l| l.lifetime()).map(|n| n.to_string());
        let start = self.span(item.syntax()).0;
        let mut end = self.span(body.syntax()).0;
        let mut condition = Vec::new();
        let mut inputs = Vec::new();
        if keyword == "while"
            && let Some(expr @ Expr::BinExpr(bin)) = &test
            && Self::logical(bin).is_some()
        {
            let span = self.span(expr.syntax());
            end = span.0;
            condition.push(self.condition(expr, span));
        } else if let Some(expr) = test {
            inputs = Self::inputs(expr.syntax(), true);
        }
        vec![self.part(
            (start, end),
            &inputs,
            Syntax::Loop {
                name,
                keyword: keyword.into(),
                condition,
                body: self.block(&body),
            },
        )]
    }
}
