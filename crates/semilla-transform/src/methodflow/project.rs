//! An interactive review includes the paths of both trees. For an untouched
//! method the viewer needs source syntax, without a second copy of the body.
//! The reader resolves continuations, jump targets and parents on demand.

use semilla_core::methodflow::{Expression, MethodSource, Misses, ProjectFlow, Syntax};
use semilla_core::view::Status;
use semilla_syntax::lang::Lang;
use semilla_syntax::rs::{
    AstNode, SyntaxNode,
    ast::{self, Expr, HasLoopBody},
};

use crate::flowforms::Attempt;

use super::{Method, Prov, Source, Span};
use crate::Files;
use crate::elems::Els;
use crate::treetext::TreeText;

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

    fn index_equal(&self, new: &Files, project: &mut ProjectFlow, path: &str, text: &TreeText) -> Status {
        let skipped = |lang: &Lang| self.non_utf8.contains(path) || (lang.is_js() && Files::is_minified(&text.file()));
        if let Some(lang) = Lang::of_path(path).filter(|lang| !skipped(lang)) {
            let src = Source::parse(text, lang);
            let els = Els::of(&src);
            project.items.extend(els.unchanged_items(path, &src));
            project
                .context
                .extend(Method::in_file(path, &src, &els, None, false).map(|method| method.outline(None)));
        }
        if self.mode_differs(new, path) { Status::Changed } else { Status::Same }
    }

    /// True for a script that a tool wrote for a browser and not for a reader: its lines have
    /// more than 110 bytes on average, the limit of GitHub Linguist. The index names the file and
    /// has none of its methods.
    fn is_minified(text: &str) -> bool {
        text.len() > 110 * text.lines().count()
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
        self.part(self.statement_span(node), &Self::inputs(node, false), form)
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
            Expr::WhileExpr(item) => return self.repeat(item, item.condition().as_ref(), "while"),
            Expr::ForExpr(item) => {
                return match Source::counted(item) {
                    None => self.repeat(item, item.iterable().as_ref(), "for"),
                    Some(true) => self.repeat(item, None, "while"),
                    Some(false) => self.repeat(item, None, "loop"),
                };
            }
            Expr::LoopExpr(item) => {
                return match self.src.repeats_while(item) {
                    Some((test, range)) => self.do_while(item, &test, range),
                    None => self.repeat(item, None, "loop"),
                };
            }
            Expr::TryExpr(_) if let Some(parts) = self.src.attempt(expr.syntax()) => return vec![self.attempt(&parts)],
            Expr::BinExpr(binary) if Self::defaults(binary) => {
                let limit = binary.rhs().map_or(span.1, |e| self.span(e.syntax()).0);
                let inputs = binary.lhs().map_or_else(Vec::new, |left| Self::inputs(left.syntax(), true));
                let right = self.optional(binary.rhs());
                return vec![self.part((span.0, limit), &inputs, Syntax::Default { right })];
            }
            Expr::YeetExpr(_) => Syntax::Throw,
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
        let Some(parts) = self.src.choice(item) else { return Vec::new() };
        let start = parts.head.0;
        let condition = Box::new(self.condition(&parts.condition, parts.head));
        let yes = parts.yes.map_or_else(Vec::new, |body| self.block(&body));
        let no = parts.no.map_or_else(Vec::new, |other| match other {
            ast::ElseBranch::Block(body) => self.block(&body),
            ast::ElseBranch::IfExpr(nested) => self.choice(&nested),
        });
        vec![self.part((start, start), &[], Syntax::If { condition, yes, no })]
    }

    fn arms(&self, item: &ast::MatchExpr) -> Vec<Expression> {
        let (Some(value), Some(list)) = (item.expr(), item.match_arm_list()) else {
            return Vec::new();
        };
        let span = (self.span(item.syntax()).0, self.src.header_end(value.syntax()));
        let arms = list
            .arms()
            .filter_map(|arm| {
                let pattern = arm.pat()?;
                let wildcard = self.src.fits_all(&pattern);
                let guard = arm
                    .guard()
                    .and_then(|test| {
                        let cond = test.syntax().children().find_map(Expr::cast)?;
                        Some(self.condition(&cond, self.span(test.syntax())))
                    })
                    .into_iter()
                    .collect();
                let body = self.optional(arm.expr());
                Some(self.part(self.pattern_span(&pattern), &[], Syntax::Arm { wildcard, guard, body }))
            })
            .collect();
        let misses = match self.src.lang {
            Lang::Rust => None,
            Lang::Python => Some(Misses::GoOn),
            Lang::JavaScript | Lang::TypeScript | Lang::Tsx => Some(Misses::FallThrough),
        };
        vec![self.part(span, &Self::inputs(value.syntax(), true), Syntax::Match { arms, misses })]
    }

    fn repeat(&self, item: &impl HasLoopBody, test: Option<&Expr>, keyword: &str) -> Vec<Expression> {
        let (Some(body), other) = self.src.loop_blocks(item) else {
            return Vec::new();
        };
        let name = item.label().and_then(|l| l.lifetime()).map(|n| n.to_string());
        let start = self.span(item.syntax()).0;
        let mut end = self.src.before_block(&body);
        let mut condition = Vec::new();
        let mut inputs = Vec::new();
        if keyword == "while"
            && let Some(expr @ Expr::BinExpr(bin)) = test
            && Self::logical(bin).is_some()
        {
            let span = (self.span(expr.syntax()).0, self.src.header_end(expr.syntax()));
            end = span.0;
            condition.push(self.condition(expr, span));
        } else {
            inputs = Self::loop_inputs(item, test);
        }
        vec![self.part(
            (start, end),
            &inputs,
            Syntax::Loop {
                name,
                keyword: keyword.into(),
                condition,
                body: self.block(&body),
                other: other.map_or_else(Vec::new, |block| self.block(&block)),
            },
        )]
    }

    fn do_while(&self, item: &ast::LoopExpr, test: &Expr, range: Span) -> Vec<Expression> {
        let Some(body) = self.src.loop_blocks(item).0 else { return Vec::new() };
        let head = (self.span(item.syntax()).0, self.span(body.syntax()).0);
        let form = Syntax::Loop {
            name: item.label().and_then(|l| l.lifetime()).map(|n| n.to_string()),
            keyword: "do".into(),
            condition: vec![self.condition(test, range)],
            body: self.block(&body),
            other: Vec::new(),
        };
        vec![self.part(head, &[], form)]
    }

    fn attempt(&self, parts: &Attempt) -> Expression {
        let word = |at: usize| (at, at + 1);
        let handlers = parts.handlers.iter().map(|handler| {
            let body = self.block(&handler.body);
            self.part(handler.head, &[], Syntax::Handler { all: handler.all, body })
        });
        let last = parts.last.as_ref().map(|(at, block)| {
            let body = self.block(block);
            let form = Syntax::Block {
                name: None,
                catches: false,
                body,
            };
            Box::new(self.part(word(*at), &[], form))
        });
        let form = Syntax::Attempt {
            body: self.block(&parts.body),
            handlers: handlers.collect(),
            other: parts.other.as_ref().map_or_else(Vec::new, |block| self.block(block)),
            last,
        };
        self.part(word(parts.keyword), &[], form)
    }
}
