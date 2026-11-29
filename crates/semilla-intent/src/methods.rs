//! [R105.1-1] The method form of the intent file (design 105): plain Rust with no macro.
//!
//! A function `fn NAME(s: &mut Step)` is a group. Each statement of its body is one call of a
//! method of `Step` (the prelude crate). This module reads the calls from the syntax tree and
//! gives, for each call, the attribute statement of today with the same meaning (R105.4-1):
//! Semilla adds these statements after a marker line at the end of the file, so the compile,
//! the heads, and each check of the step read one form. Semilla never runs the file.
//!
//! Each item argument stays the text of the agent: rustc resolves it twice, as an argument of
//! the method (the type check of the call) and as a scope path of the attribute (the doc link of
//! design 78). The check of R105.3-2 makes sure that the two give one definition.

use ra_ap_syntax::ast::{self, HasArgList, HasGenericArgs, HasGenericParams, HasModuleItem, HasName};
use ra_ap_syntax::{AstNode, Edition, TextRange};
use serde::Serialize;
use std::fmt::Write as _;

use crate::heads::Finding;

/// [R105.4-1] The marker line before the statements that Semilla reads from the calls. The text
/// after it is a function of the text before it: Semilla writes it again at each read.
pub const MARKER: &str = "// ==== Semilla reads the calls above as these statements (generated; do not edit) ====";

/// [R105.1-1] One statement of the method form: one call of a method on `s`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Call {
    /// The group: the name of the function.
    pub group: String,
    /// The method: `became`, `rewritten`, …
    pub method: String,
    /// The function of the attribute statement in the generated part (empty for `intent`).
    pub function: String,
    /// The attribute of the statement in the generated part (`rewrite`, `rename`, `change`, …).
    pub kind: String,
    /// The place of the call: the line, the column, and the byte range.
    pub line: usize,
    pub column: usize,
    pub start: usize,
    pub end: usize,
    /// The last line of the call.
    pub end_line: usize,
    pub why: String,
    /// The item arguments as the agent wrote them (a path, the type of a closure, or a string
    /// with its quotes).
    pub items: Vec<String>,
    /// [R105.3-8] The strings of the call (a thing that Rust cannot name), with no quotes, and
    /// the side where it must be present (`added`: the new tree only; `removed`: the old tree
    /// only; else either tree).
    pub strings: Vec<String>,
    /// [R105.3-3] The holes of one side only: `(name, true)` for a value that only the old code
    /// reads, `(name, false)` for one that only the new code reads.
    pub one_side: Vec<(String, bool)>,
    /// The lines of the attribute statement in the full text (first, last).
    pub lines: (usize, usize),
    /// The doc comment of the group (the sentence of the group).
    pub sentence: String,
    /// [R105.6-2] The errors of the form of this call (the call has no attribute statement): the
    /// statement is false with this cause, never dropped.
    pub error: Option<String>,
}

impl Call {
    /// The label of the statement in an output: `s.became` at the place of the call.
    #[must_use]
    pub fn label(&self, file: &str) -> String {
        format!("s.{} at {file}:{} (group `{}`)", self.method, self.line, self.group)
    }
}

/// [R105.1-1] A file of the method form, read: the full text (the text of the agent, the marker,
/// and the attribute statements), the calls, and the errors of the form.
#[derive(Clone, Debug, Default)]
pub struct Lowered {
    pub text: String,
    pub calls: Vec<Call>,
    pub findings: Vec<Finding>,
    /// The count of the lines of the text of the agent.
    pub user_lines: usize,
}

/// The text of the agent: the part before the marker line.
#[must_use]
pub fn user_part(text: &str) -> &str {
    match text.find(MARKER) {
        Some(at) => text[..at].trim_end_matches('\n'),
        None => text.trim_end_matches('\n'),
    }
}

/// True if the parameter type is `&mut Step` (also with a path to `Step`).
fn is_step_type(ty: &str) -> bool {
    let text: String = ty.chars().filter(|c| !c.is_whitespace()).collect();
    text == "&mutStep" || (text.starts_with("&mut") && text.ends_with("::Step"))
}

/// The group functions of a parsed file: each function with a parameter of type `&mut Step`.
fn groups(file: &ast::SourceFile) -> Vec<ast::Fn> {
    file.items()
        .filter_map(|item| match item {
            ast::Item::Fn(function) => Some(function),
            _ => None,
        })
        .filter(|function| {
            function.param_list().is_some_and(|list| {
                list.params()
                    .any(|param| param.ty().is_some_and(|ty| is_step_type(&ty.syntax().text().to_string())))
            })
        })
        .collect()
}

/// [R105.1-1] True for a file of the method form: it has a group function.
#[must_use]
pub fn is_method_form(text: &str) -> bool {
    let text = user_part(text);
    if !text.contains("Step") {
        return false;
    }
    let parse = ast::SourceFile::parse(text, Edition::Edition2024);
    !groups(&parse.tree()).is_empty()
}

struct Lines {
    starts: Vec<usize>,
}

impl Lines {
    fn new(text: &str) -> Lines {
        let mut starts = vec![0];
        starts.extend(text.match_indices('\n').map(|(at, _)| at + 1));
        Lines { starts }
    }

    fn at(&self, text: &str, offset: usize) -> (usize, usize) {
        let line = self.starts.partition_point(|start| *start <= offset).max(1);
        let start = self.starts[line - 1];
        (line, text.get(start..offset.min(text.len())).map_or(0, |part| part.chars().count()) + 1)
    }
}

/// The error codes of the method form (design 105). The long texts are in `heads::CODES`.
pub const NOT_A_CALL: &str = "S0140";
pub const GROUP_SIGNATURE: &str = "S0141";
pub const NOT_AN_ITEM: &str = "S0142";
pub const TWO_TYPES: &str = "S0143";
pub const NOT_CODE: &str = "S0144";
pub const NOT_A_LITERAL: &str = "S0145";
pub const OTHER_PATH: &str = "S0146";

/// The text of a node on one line (each run of white space is one space).
fn one_line(node: &ra_ap_syntax::SyntaxNode) -> String {
    node.text().to_string().split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The value of a string literal.
fn string_value(expr: &ast::Expr) -> Option<String> {
    let ast::Expr::Literal(literal) = expr else { return None };
    match literal.kind() {
        ast::LiteralKind::String(text) => text.value().ok().map(|value| value.to_string()),
        _ => None,
    }
}

/// One item argument, read.
enum ItemArg {
    /// A path (`after::shop::total`), as written on one line.
    Path(String),
    /// A type or a field: the closure `|c: &T| c.f` or `|_: &T| ()`; the path of the type.
    Type(String),
    /// A string: a thing that Rust cannot name.
    Text(String),
}

impl ItemArg {
    /// The scope text of the attribute statement.
    fn scope(&self) -> String {
        match self {
            ItemArg::Path(path) | ItemArg::Type(path) => path.clone(),
            // [R105.3-8] A manifest key (`Cargo.toml: dependencies.serde`): the sentence is on its
            // file; the check of the key is R105.3-8.
            ItemArg::Text(text) => match text.split_once(": ") {
                Some((file, _)) if !file.contains("::") => format!("{:?}", file.trim()),
                _ => format!("{text:?}"),
            },
        }
    }
}

/// The path of a type text: no reference, no `mut`, no generic arguments (`&after::shop::W<T>`
/// is `after::shop::W`). `None`: the type is not a path (a tuple, a slice).
fn type_path(ty: &str) -> Option<String> {
    let text = ty.trim().trim_start_matches('&').trim_start();
    let text = text.strip_prefix("mut ").unwrap_or(text).trim();
    let text = text.split('<').next().unwrap_or("").trim();
    let ok = !text.is_empty() && text.chars().all(|c| c.is_alphanumeric() || c == '_' || c == ':') && !text.starts_with(':');
    ok.then(|| text.to_string())
}

/// The prefix of a version: `before::`, `after::`, or a qualified path that starts with one.
fn has_version(path: &str) -> bool {
    let path = path.trim_start_matches('<').trim_start();
    path.starts_with("before::") || path.starts_with("after::")
}

/// The reader of one file.
struct Reader<'t> {
    path: &'t str,
    text: &'t str,
    lines: Lines,
    findings: Vec<Finding>,
}

impl Reader<'_> {
    fn add(&mut self, code: &'static str, range: TextRange, message: String, fix: Option<(usize, usize, String)>) {
        let (start, end) = (usize::from(range.start()), usize::from(range.end()));
        let (line, column) = self.lines.at(self.text, start);
        self.findings.push(Finding {
            code,
            error: true,
            file: self.path.to_string(),
            line,
            column,
            start,
            end,
            message,
            fix,
        });
    }

    /// [R105.3-1] One item argument: a path with a version prefix, a closure for a type or a
    /// field, or a string where the method takes one.
    fn item(&mut self, method: &str, expr: &ast::Expr, strings: bool) -> Option<ItemArg> {
        let range = expr.syntax().text_range();
        let shown = one_line(expr.syntax());
        match expr {
            ast::Expr::PathExpr(path) => {
                let text = path.path().map_or_default(|path| one_line(path.syntax()));
                if !has_version(&text) {
                    self.add(OTHER_PATH, range, format!("`{text}` has no version: write the full definition path of the item with `after::` (an item of the new tree) or `before::` (an item of the old tree), for example `after::{text}`"), None);
                    return None;
                }
                // The scope of the attribute statement has no generic arguments (S0113): rustc
                // checks them in the call, and the scope names the item for each instance.
                // A qualified path with arguments of its item (`<T as Tr>::f::<E>`) keeps the
                // qualified part.
                let text = match (text.starts_with('<'), text.rfind("::<"), text.find(">::")) {
                    (true, Some(at), Some(close)) if at > close => text[..at].to_string(),
                    _ => text,
                };
                let plain = crate::heads::bad_scope_path(&text).filter(|plain| !plain.is_empty()).unwrap_or(text);
                Some(ItemArg::Path(plain))
            }
            ast::Expr::Literal(_) if string_value(expr).is_some() && strings => Some(ItemArg::Text(string_value(expr).unwrap_or_default())),
            ast::Expr::ClosureExpr(closure) => {
                let params: Vec<ast::Param> = closure.param_list().map_or_default(|list| list.params().collect());
                let body = closure.body().map_or_default(|body| one_line(body.syntax()));
                let [param] = params.as_slice() else {
                    self.add(NOT_AN_ITEM, range, format!("`{shown}` is not an item: a closure names a type (`|_: &after::shop::Cart| ()`) or a field (`|c: &after::shop::Cart| c.count`) with one parameter"), None);
                    return None;
                };
                let name = param.pat().map_or_default(|pat| one_line(pat.syntax()));
                let ty = param.ty().map_or_default(|ty| one_line(ty.syntax()));
                let field = body
                    .strip_prefix(&format!("{name}."))
                    .is_some_and(|rest| !rest.is_empty() && rest.chars().all(|c| c.is_alphanumeric() || c == '_'));
                let unit = body == "()" || body == "{}" || body == "{ }";
                match type_path(&ty).filter(|path| has_version(path)) {
                    Some(path) if field || unit => Some(ItemArg::Type(path)),
                    _ => {
                        self.add(NOT_AN_ITEM, range, format!("`{shown}` is not an item: a closure names a type (`|_: &after::shop::Cart| ()`) or a field (`|c: &after::shop::Cart| c.count`) of a type of a version"), None);
                        None
                    }
                }
            }
            _ => {
                let strings_text = if strings {
                    ", or a string for a thing that Rust cannot name (`\"shop::util\"`, `\"tests/a.rs\"`)"
                } else {
                    ""
                };
                self.add(NOT_AN_ITEM, range, format!("`{shown}` is not an item: an argument of `{method}` is a path (`after::shop::total`), a closure for a type or a field{strings_text}"), None);
                None
            }
        }
    }

    /// The `why` argument (and the text of `intent`): a string literal that is not empty.
    fn literal(&mut self, expr: &ast::Expr, what: &str) -> Option<String> {
        match string_value(expr) {
            Some(text) if !text.trim().is_empty() => Some(text),
            Some(_) => {
                self.add(
                    NOT_A_LITERAL,
                    expr.syntax().text_range(),
                    format!("{what} is empty: write one sentence for the reviewer"),
                    None,
                );
                None
            }
            None => {
                self.add(
                    NOT_A_LITERAL,
                    expr.syntax().text_range(),
                    format!("{what} is a string literal (`\"…\"`): Semilla reads the file and does not run it"),
                    None,
                );
                None
            }
        }
    }
}

/// One closure of `rewritten`, read: the parameters (the name and the type), the `move` word,
/// the return type, and the body.
struct Closure {
    params: Vec<(String, String)>,
    moves: bool,
    ret: String,
    body: String,
}

impl Closure {
    fn read(reader: &mut Reader, expr: &ast::Expr, side: &str) -> Option<Closure> {
        let ast::Expr::ClosureExpr(closure) = expr else {
            reader.add(
                NOT_CODE,
                expr.syntax().text_range(),
                format!(
                    "the {side} code is a closure (`|x: u32| …`), not `{}`: a closure holds the code, and its parameters are the holes",
                    one_line(expr.syntax())
                ),
                None,
            );
            return None;
        };
        let mut params = Vec::new();
        for param in closure.param_list().into_iter().flat_map(|list| list.params()) {
            let name = match param.pat() {
                Some(ast::Pat::IdentPat(pat)) if pat.name().is_some() => pat.name().map_or_default(|name| name.text().to_string()),
                _ => {
                    reader.add(
                        NOT_CODE,
                        param.syntax().text_range(),
                        format!(
                            "the parameter `{}` is not a name: a hole of a closure is one name with a type (`x: u32`)",
                            one_line(param.syntax())
                        ),
                        None,
                    );
                    return None;
                }
            };
            let Some(ty) = param.ty() else {
                reader.add(
                    NOT_CODE,
                    param.syntax().text_range(),
                    format!("the parameter `{name}` has no type: write `{name}: TYPE`"),
                    None,
                );
                return None;
            };
            params.push((name, ty.syntax().text().to_string()));
        }
        let ret = closure.ret_type().map_or_default(|ret| ret.syntax().text().to_string());
        let body = closure.body().map_or_default(|body| body.syntax().text().to_string());
        Some(Closure {
            params,
            moves: closure.move_token().is_some(),
            ret,
            body,
        })
    }

    /// The closure with the parameter list `params` (each hole of the two sides): a hole that
    /// this closure does not have gets the type of the other side in the version of this side.
    fn text(&self, params: &[(String, String)], new: bool) -> String {
        let list = params
            .iter()
            .map(|(name, ty)| match self.params.iter().find(|(own, _)| own == name) {
                Some((_, own)) => format!("{name}: {own}"),
                None => format!("{name}: {}", side_type(ty, new)),
            })
            .collect::<Vec<_>>()
            .join(", ");
        let moves = if self.moves { "move " } else { "" };
        let ret = if self.ret.is_empty() { String::new() } else { format!("{} ", self.ret) };
        format!("{moves}|{list}| {ret}{}", self.body)
    }
}

/// [R105.3-3] The type of a hole with no version: `&mut before::shop::Map<K>` and
/// `&mut after::shop::Map<K>` are one hole (the old value and the new value of one type).
fn plain_type(ty: &str) -> String {
    ty.replace("before::", "").replace("after::", "").split_whitespace().collect()
}

/// The type of a hole in the version of one side (`new`: `after::`).
fn side_type(ty: &str, new: bool) -> String {
    if new {
        ty.replace("before::", "after::")
    } else {
        ty.replace("after::", "before::")
    }
}

/// The last part of a path with no version prefix (the item of the two sides of a move).
fn tail(path: &str) -> String {
    let plain = crate::heads::record_text(path);
    plain.rsplit("::").next().unwrap_or(&plain).to_string()
}

/// The module part of a path with no version prefix.
fn module(path: &str) -> String {
    let plain = crate::heads::record_text(path);
    plain.rsplit_once("::").map_or_default(|(module, _)| module.to_string())
}

/// [R105.1-1] [R105.4-1] Reads a file of the method form: the calls, the errors of the form, and
/// the full text with the attribute statements after the marker. `None`: the file is not of the
/// method form (it has no group function).
///
/// # Panics
/// Does not panic: the guard of the statement match makes sure that the expression is there.
#[must_use]
pub fn lower(path: &str, text: &str) -> Option<Lowered> {
    let user = user_part(text);
    if !is_method_form(user) {
        return None;
    }
    let parse = ast::SourceFile::parse(user, Edition::Edition2024);
    let mut reader = Reader {
        path,
        text: user,
        lines: Lines::new(user),
        findings: Vec::new(),
    };
    let user_lines = user.lines().count();
    let mut out = format!("{user}\n\n{MARKER}\n");
    let mut line = user_lines + 2;
    let mut calls: Vec<Call> = Vec::new();
    // A parse error: rustc gives it, and the file has no statement.
    if !parse.errors().is_empty() {
        return Some(Lowered {
            text: out,
            calls,
            findings: Vec::new(),
            user_lines,
        });
    }
    for function in groups(&parse.tree()) {
        let group = function.name().map_or_default(|name| name.text().to_string());
        let name_range = function.name().map_or(function.syntax().text_range(), |name| name.syntax().text_range());
        // [R105.1-2] The signature of a group: one parameter `s: &mut Step`, no return value.
        let params: Vec<ast::Param> = function.param_list().map_or_default(|list| list.params().collect());
        let receiver = params
            .first()
            .and_then(ra_ap_syntax::ast::Param::pat)
            .map_or_default(|pat| pat.syntax().text().to_string());
        if params.len() != 1
            || function.ret_type().is_some()
            || function.param_list().is_some_and(|list| list.self_param().is_some())
            || function.async_token().is_some()
            || function.const_token().is_some()
        {
            reader.add(GROUP_SIGNATURE, name_range, format!("the group `fn {group}` has the signature `fn {group}(s: &mut Step)`: one parameter, no return value (its generic parameters are the type holes)"), None);
            continue;
        }
        let generics = function.generic_param_list().map_or_default(|list| list.syntax().text().to_string());
        let wheres = function.where_clause().map_or_default(|clause| format!(" {}", clause.syntax().text()));
        let sentence = doc_of(&function);
        let Some(body) = function.body() else { continue };
        let mut statements: Vec<(ast::Expr, TextRange)> = Vec::new();
        for statement in body.statements() {
            match &statement {
                ast::Stmt::ExprStmt(expr) if expr.expr().is_some() => statements.push((expr.expr().unwrap(), statement.syntax().text_range())),
                ast::Stmt::LetStmt(_) => reader.add(NOT_A_CALL, statement.syntax().text_range(), "a `let` is not a statement of the method form: a body holds only calls `s.METHOD(…);` (Semilla reads this file and does not run it)".into(), None),
                _ => reader.add(NOT_A_CALL, statement.syntax().text_range(), "an item is not a statement of the method form: a body holds only calls `s.METHOD(…);` (Semilla reads this file and does not run it)".into(), None),
            }
        }
        if let Some(tail) = body.tail_expr() {
            let range = tail.syntax().text_range();
            statements.push((tail, range));
        }
        let mut index = 0;
        for (expr, range) in statements {
            let call = match &expr {
                ast::Expr::MethodCallExpr(call)
                    if call
                        .receiver()
                        .is_some_and(|found| matches!(&found, ast::Expr::PathExpr(_)) && found.syntax().text().to_string() == receiver) =>
                {
                    call.clone()
                }
                other => {
                    let what = match other {
                        ast::Expr::IfExpr(_) => "an `if`",
                        ast::Expr::MatchExpr(_) => "a `match`",
                        ast::Expr::ForExpr(_) | ast::Expr::WhileExpr(_) | ast::Expr::LoopExpr(_) => "a loop",
                        ast::Expr::CallExpr(_) => "a call of a helper",
                        ast::Expr::MacroExpr(_) => "a macro",
                        ast::Expr::BlockExpr(_) => "a block",
                        ast::Expr::MethodCallExpr(_) => "a call that is not a direct call on the group parameter",
                        _ => "an expression",
                    };
                    reader.add(NOT_A_CALL, range, format!("{what} is not a statement of the method form: a body holds only direct calls `{receiver}.METHOD(…);` (Semilla reads this file and does not run it)"), None);
                    continue;
                }
            };
            index += 1;
            let method = call.name_ref().map_or_default(|name| name.text().to_string());
            let args: Vec<ast::Expr> = call.arg_list().map_or_default(|list| list.args().collect());
            let start = usize::from(call.syntax().text_range().start());
            let end = usize::from(call.syntax().text_range().end());
            let (call_line, column) = reader.lines.at(user, start);
            let end_line = reader.lines.at(user, end.saturating_sub(1)).0;
            let function_name = format!("{group}__{method}_{index}");
            let mut entry = Call {
                group: group.clone(),
                method: method.clone(),
                function: function_name.clone(),
                kind: String::new(),
                line: call_line,
                column,
                start,
                end,
                end_line,
                why: String::new(),
                items: Vec::new(),
                strings: Vec::new(),
                one_side: Vec::new(),
                lines: (0, 0),
                sentence: sentence.clone(),
                error: None,
            };
            let before = reader.findings.len();
            // The count of the arguments: rustc gives the error of a wrong count.
            let expected = match method.as_str() {
                "intent" => 1,
                "changed" | "added" | "removed" | "reshaped" | "reason_for" => 2,
                "became" | "moved_code" | "rewritten" => 3,
                "rewritten_in" => 4,
                _ => usize::MAX,
            };
            if args.len() != expected {
                continue;
            }
            let reason = |entry: &Call| format!("reason = {:?}", entry.why);
            let statement: Option<String> = match method.as_str() {
                "intent" => reader.literal(&args[0], "the text of the intent").map(|text| {
                    entry.kind = "intent".into();
                    entry.function = String::new();
                    entry.why.clone_from(&text);
                    format!("intent!({text:?});")
                }),
                // [R106.4-3] The reason for a spotlight: the same entry as `--reason 'KEY=WHY'`
                // (design 106). It has no attribute statement: a comment keeps its place.
                "reason_for" => {
                    let key = reader.literal(&args[0], "the key of the spotlight");
                    let why = reader.literal(&args[1], "`why`");
                    match (key, why) {
                        (Some(key), Some(why)) => {
                            entry.kind = "reason".into();
                            entry.strings.push(key.clone());
                            entry.why = why;
                            Some(format!("// the reason for the spotlight {key:?}"))
                        }
                        _ => None,
                    }
                }
                "changed" => {
                    let item = reader.item(&method, &args[0], true);
                    let why = reader.literal(&args[1], "`why`");
                    match (item, why) {
                        (Some(item), Some(why)) => {
                            entry.why = why;
                            entry.items.push(item.scope());
                            if let ItemArg::Text(text) = &item {
                                entry.strings.push(text.clone());
                            }
                            // [R105.4-1] The sentence of today on the scope (`#[change]`): no claim of
                            // the behavior (the judgment comes from Semilla, R105.5-1).
                            entry.kind = "change".into();
                            Some(format!(
                                "#[{}({}, {})]\nfn {function_name}() {{}}",
                                entry.kind,
                                item.scope(),
                                reason(&entry)
                            ))
                        }
                        _ => None,
                    }
                }
                "became" => {
                    let old = reader.item(&method, &args[0], true);
                    let new = reader.item(&method, &args[1], true);
                    let why = reader.literal(&args[2], "`why`");
                    match (old, new, why) {
                        (Some(old), Some(new), Some(why)) => {
                            entry.why = why;
                            entry.items = vec![old.scope(), new.scope()];
                            for item in [&old, &new] {
                                if let ItemArg::Text(text) = item {
                                    entry.strings.push(text.clone());
                                }
                            }
                            let paths = !matches!(old, ItemArg::Text(_)) && !matches!(new, ItemArg::Text(_));
                            // [R105.4-1] A pair of items (a rename, a move, or the two; the kind from the
                            // two paths). A string: a sentence on the two things.
                            if paths {
                                entry.kind = if module(&old.scope()) == module(&new.scope()) {
                                    "rename".into()
                                } else {
                                    "moved".into()
                                };
                                Some(format!("#[{}({}, {})]\nfn {function_name}() {{}}", entry.kind, old.scope(), new.scope()))
                            } else {
                                entry.kind = "change".into();
                                Some(format!(
                                    "#[change({}, {}, {})]\nfn {function_name}() {{}}",
                                    old.scope(),
                                    new.scope(),
                                    reason(&entry)
                                ))
                            }
                        }
                        _ => None,
                    }
                }
                "moved_code" => {
                    let old = tuple(&mut reader, &method, &args[0]);
                    let new = tuple(&mut reader, &method, &args[1]);
                    let why = reader.literal(&args[2], "`why`");
                    match (old, new, why) {
                        (Some(old), Some(new), Some(why)) => {
                            entry.why = why;
                            entry.items = old.iter().chain(&new).cloned().collect();
                            let shared = |a: &str, b: &str| tail(a) == tail(b) && module(a) == module(b);
                            let list = |items: &[String]| {
                                if items.len() == 1 {
                                    items[0].clone()
                                } else {
                                    format!("[{}]", items.join(", "))
                                }
                            };
                            // [R105.4-4] The list forms of R104.5-1 for each shape: an inline or a merge
                            // into one body (`inlined`), and each other shape (an extract, a split, a
                            // merge into a new body, a move between two bodies) as `extract`. A body of the
                            // two sides is the body of the map, not a callee.
                            if new.len() == 1 && old.len() >= 2 {
                                let from: Vec<String> = old.iter().filter(|item| !shared(item, &new[0])).cloned().collect();
                                entry.kind = "inlined".into();
                                Some(format!("#[inlined({}, from = {})]\nfn {function_name}() {{}}", new[0], list(&from)))
                            } else {
                                let into: Vec<String> = new.iter().filter(|item| old.len() != 1 || !shared(item, &old[0])).cloned().collect();
                                let into = if into.is_empty() { new.clone() } else { into };
                                entry.kind = "extract".into();
                                Some(format!("#[extract({}, into = {})]\nfn {function_name}() {{}}", list(&old), list(&into)))
                            }
                        }
                        _ => None,
                    }
                }
                "rewritten" | "rewritten_in" => {
                    let shift = usize::from(method == "rewritten_in");
                    let at = if shift == 1 { reader.item(&method, &args[0], false) } else { None };
                    let old = Closure::read(&mut reader, &args[shift], "old");
                    let new = Closure::read(&mut reader, &args[shift + 1], "new");
                    let why = reader.literal(&args[shift + 2], "`why`");
                    match (old, new, why) {
                        (Some(old), Some(new), Some(why)) if shift == 0 || at.is_some() => {
                            entry.why = why;
                            // [R105.3-3] A hole pairs by its name: the union of the two parameter lists.
                            let mut holes: Vec<(String, String)> = old.params.clone();
                            let mut clash = false;
                            for (name, ty) in &new.params {
                                match holes.iter().find(|(known, _)| known == name) {
                                    Some((_, known)) if plain_type(known) != plain_type(ty) => {
                                        reader.add(TWO_TYPES, args[shift + 1].syntax().text_range(), format!("the hole `{name}` has the type `{known}` in the old code and `{ty}` in the new code: a hole is one value, so its two types are one type; give a new name to a value of one side"), None);
                                        clash = true;
                                    }
                                    Some(_) => {}
                                    None => holes.push((name.clone(), ty.clone())),
                                }
                            }
                            if clash {
                                None
                            } else {
                                for (name, _) in &holes {
                                    let in_old = old.params.iter().any(|(known, _)| known == name);
                                    let in_new = new.params.iter().any(|(known, _)| known == name);
                                    if in_old != in_new {
                                        entry.one_side.push((name.clone(), in_old));
                                    }
                                }
                                entry.kind = "rewrite".into();
                                // The attribute of design 97 has no `reason` (the reason is `why`).
                                let scope = match &at {
                                    Some(at) => {
                                        entry.items.push(at.scope());
                                        format!("({})", at.scope())
                                    }
                                    None => String::new(),
                                };
                                Some(format!(
                                    "#[rewrite{scope}]\nfn {function_name}{generics}(){wheres} {{\n    ({},\n     {})\n}}",
                                    old.text(&holes, false),
                                    new.text(&holes, true)
                                ))
                            }
                        }
                        _ => None,
                    }
                }
                "reshaped" => {
                    let why = reader.literal(&args[1], "`why`");
                    // [R105.4-1] The conversion of design 103 (R103.1-1): `#[relation] fn NAME<HOLES>(old:
                    // OLD) -> NEW { BODY }`, with the parameter, the types, and the body of the closure.
                    let conversion = match &args[0] {
                        ast::Expr::ClosureExpr(closure) => {
                            let params: Vec<ast::Param> = closure.param_list().map_or_default(|list| list.params().collect());
                            let generic = call
                                .generic_arg_list()
                                .map_or_default(|list| list.generic_args().map(|arg| one_line(arg.syntax())).collect::<Vec<_>>());
                            let written = params
                                .first()
                                .and_then(ra_ap_syntax::ast::Param::ty)
                                .map(|ty| ty.syntax().text().to_string());
                            let old = generic.first().cloned().or(written);
                            let new = generic
                                .get(1)
                                .cloned()
                                .or_else(|| closure.ret_type().and_then(|ret| ret.ty()).map(|ty| ty.syntax().text().to_string()))
                                .or_else(|| closure.body().and_then(|body| made_type(&body)));
                            let name = params
                                .first()
                                .and_then(ra_ap_syntax::ast::Param::pat)
                                .map(|pat| pat.syntax().text().to_string());
                            let body = closure.body().map(|body| match body {
                                ast::Expr::BlockExpr(block) => block.syntax().text().to_string(),
                                other => format!("{{ {} }}", other.syntax().text()),
                            });
                            if let (1, Some(name), Some(old), Some(new), Some(body)) = (params.len(), name, old, new, body) {
                                Some((name, old, new, body))
                            } else {
                                reader.add(NOT_CODE, args[0].syntax().text_range(), "the conversion is a closure with one parameter: the old value with its type, and a body that makes the new value (`|old: before::shop::Pair| after::shop::Span { start: old.0, end: old.1 }`); give the new type as the return type (`-> after::shop::Bits<I>`) when the body does not name it".into(), None);
                                None
                            }
                        }
                        other => {
                            reader.add(NOT_CODE, other.syntax().text_range(), format!("the conversion is a closure from the old type to the new type (`|old: before::shop::Pair| after::shop::Span {{ … }}`), not `{}`", one_line(other.syntax())), None);
                            None
                        }
                    };
                    match (conversion, why) {
                        (Some((name, old, new, body)), Some(why)) => {
                            entry.why = why;
                            entry.items = [&old, &new].iter().filter_map(|ty| type_path(ty)).collect();
                            entry.kind = "relation".into();
                            Some(format!(
                                "#[relation]\nfn {function_name}{generics}({name}: {old}) -> {new}{wheres} {body}"
                            ))
                        }
                        _ => None,
                    }
                }
                "added" | "removed" => {
                    let what = reader.item(&method, &args[0], true);
                    let why = reader.literal(&args[1], "`why`");
                    match (what, why) {
                        (Some(what), Some(why)) => {
                            entry.why = why;
                            entry.items.push(what.scope());
                            // [R105.4-1] A path: `#[new(ITEM)]` or `#[removed(ITEM)]`. A string: a sentence
                            // on the thing, and the check of R105.3-8 (present on its side only).
                            if let ItemArg::Text(text) = &what {
                                entry.strings.push(text.clone());
                                entry.kind = "change".into();
                                Some(format!("#[change({}, {})]\nfn {function_name}() {{}}", what.scope(), reason(&entry)))
                            } else {
                                entry.kind = if method == "added" { "new".into() } else { "removed".into() };
                                Some(format!(
                                    "#[{}({}, {})]\nfn {function_name}() {{}}",
                                    entry.kind,
                                    what.scope(),
                                    reason(&entry)
                                ))
                            }
                        }
                        _ => None,
                    }
                }
                // An unknown method: rustc gives the error (E0599).
                _ => None,
            };
            let errors: Vec<String> = reader.findings[before..]
                .iter()
                .map(|finding| format!("[{}] {}", finding.code, finding.message))
                .collect();
            let Some(statement) = statement.filter(|_| errors.is_empty()) else {
                // [R105.6-2] A call with an error of the form keeps its place in the list.
                if !errors.is_empty() {
                    entry.error = Some(errors.join("; "));
                    entry.function = String::new();
                    calls.push(entry);
                }
                continue;
            };
            let shown = format!("// {path}:{call_line}: s.{method}(…) in `{group}`");
            let _ = write!(out, "\n{shown}\n{statement}\n");
            // An empty line, the line of the place, then the statement.
            let first = line + 3;
            let count = statement.lines().count();
            entry.lines = (first, first + count - 1);
            line = first + count - 1;
            calls.push(entry);
        }
    }
    Some(Lowered {
        text: out,
        calls,
        findings: reader.findings,
        user_lines,
    })
}

/// The type that a conversion body makes: the path of a struct literal or of a call
/// (`after::shop::Span { … }`, `after::shop::Bits(a, b)`).
fn made_type(body: &ast::Expr) -> Option<String> {
    let inner = match body {
        ast::Expr::BlockExpr(block) => block.tail_expr()?,
        other => other.clone(),
    };
    match inner {
        ast::Expr::RecordExpr(record) => record.path().map(|path| one_line(path.syntax())),
        ast::Expr::CallExpr(call) => match call.expr()? {
            ast::Expr::PathExpr(path) => path.path().map(|path| one_line(path.syntax())),
            _ => None,
        },
        _ => None,
    }
}

/// A tuple of paths (the functions of `moved_code`): `(A,)` or `(A, B)`; a path in parentheses
/// is a tuple of one.
fn tuple(reader: &mut Reader, method: &str, expr: &ast::Expr) -> Option<Vec<String>> {
    let parts: Vec<ast::Expr> = match expr {
        ast::Expr::TupleExpr(tuple) => tuple.fields().collect(),
        ast::Expr::ParenExpr(paren) => paren.expr().into_iter().collect(),
        _ => {
            reader.add(NOT_AN_ITEM, expr.syntax().text_range(), format!("`{}` is not a list of functions: an argument of `{method}` is a tuple of paths, `(after::shop::a,)` or `(after::shop::a, after::shop::b)`", one_line(expr.syntax())), None);
            return None;
        }
    };
    let mut out = Vec::new();
    for part in &parts {
        if let ItemArg::Path(path) = reader.item(method, part, false)? {
            out.push(path);
        } else {
            reader.add(
                NOT_AN_ITEM,
                part.syntax().text_range(),
                format!(
                    "`{}` is not a function: an element of the list of `{method}` is a path",
                    one_line(part.syntax())
                ),
                None,
            );
            return None;
        }
    }
    (!out.is_empty()).then_some(out)
}

/// The doc comment of an item: each `///` line, with no marks.
fn doc_of(function: &ast::Fn) -> String {
    function
        .syntax()
        .children_with_tokens()
        .filter(|element| matches!(element.kind(), ra_ap_syntax::SyntaxKind::COMMENT | ra_ap_syntax::SyntaxKind::DOC_COMMENT))
        .flat_map(|element| {
            element
                .to_string()
                .lines()
                .filter_map(|line| line.trim().strip_prefix("///").map(|rest| rest.trim().to_string()))
                .collect::<Vec<_>>()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// [R105.4-1] The full text of an intent file for Semilla: a file of the method form gets its
/// attribute statements after the marker (written again from the text of the agent); each other
/// file stays as it is.
#[must_use]
pub fn full_text(path: &str, text: &str) -> String {
    // A text with the marker has its statements already (also with the definition paths of
    // R105.3-2): it stays as it is.
    if text.contains(MARKER) {
        return text.to_string();
    }
    match lower(path, text) {
        Some(lowered) => lowered.text,
        None => text.to_string(),
    }
}

/// [R105.1-1] The call whose attribute statement has the line `line` of the full text, or whose
/// own place has it.
#[must_use]
pub fn call_at(calls: &[Call], line: usize) -> Option<&Call> {
    calls
        .iter()
        .find(|call| (call.lines.0..=call.lines.1).contains(&line))
        .or_else(|| calls.iter().find(|call| (call.line..=call.end_line).contains(&line)))
}

/// The call of a generated function.
#[must_use]
pub fn call_of<'c>(calls: &'c [Call], function: &str) -> Option<&'c Call> {
    calls.iter().find(|call| !call.function.is_empty() && call.function == function)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = "/// The intent.\npub fn step(s: &mut Step) {\n    s.intent(\"Clamp the total.\");\n}\n\n/// Clamp first.\nfn clamp_first<T: Clone>(s: &mut Step) {\n    s.rewritten(\n        |x: u32| before::shop::double(x),\n        |x: u32, card: bool| if card { after::shop::low(x) } else { after::shop::double(x) },\n        \"A card gives the low fee.\",\n    );\n    s.became(before::shop::sum, after::shop::total, \"A new name.\");\n    s.became(before::shop::sum, after::shop::other::sum, \"A new module.\");\n    s.changed(after::shop::pick, \"Same pick.\");\n    s.changed(\"src/util.rs\", \"A file.\");\n    s.added(after::shop::clamp, \"New.\");\n    s.removed(\"Cargo.toml: dependencies.atomic\", \"Gone.\");\n    s.moved_code((before::shop::total,), (after::shop::total, after::shop::clamp), \"Extract.\");\n    s.rewritten_in(after::shop::web, |x: u32| before::shop::fee(x), |x: u32| after::shop::low(x), \"Web.\");\n    s.changed(|c: &after::shop::Cart| c.count, \"A field.\");\n}\n";

    // rule+ R105.1-1
    // rule- R105.1-1
    #[test]
    fn a_file_of_the_method_form_gives_one_attribute_statement_for_each_call() {
        let lowered = lower("step.rs", FILE).unwrap();
        assert!(lowered.findings.is_empty(), "{:?}", lowered.findings);
        let kinds: Vec<(&str, &str)> = lowered.calls.iter().map(|call| (call.method.as_str(), call.kind.as_str())).collect();
        assert_eq!(
            kinds,
            [
                ("intent", "intent"),
                ("rewritten", "rewrite"),
                ("became", "rename"),
                ("became", "moved"),
                ("changed", "change"),
                ("changed", "change"),
                ("added", "new"),
                ("removed", "change"),
                ("moved_code", "extract"),
                ("rewritten_in", "rewrite"),
                ("changed", "change")
            ]
        );
        let text = &lowered.text;
        assert!(text.starts_with(FILE.trim_end()), "the text of the agent stays first");
        assert!(text.contains("intent!(\"Clamp the total.\");"));
        assert!(
            text.contains("#[rename(before::shop::sum, after::shop::total)]\nfn clamp_first__became_2() {}"),
            "{text}"
        );
        assert!(text.contains("#[moved(before::shop::sum, after::shop::other::sum)]"));
        assert!(
            text.contains("#[change(after::shop::pick, reason = \"Same pick.\")]"),
            "`changed` is the sentence of today: no claim of the behavior"
        );
        assert!(text.contains("#[change(\"src/util.rs\", reason = \"A file.\")]"));
        assert!(
            text.contains("#[change(\"Cargo.toml\", reason = \"Gone.\")]"),
            "a manifest key has the sentence on its file: {text}"
        );
        assert!(text.contains("#[new(after::shop::clamp, reason = \"New.\")]"));
        assert!(text.contains("#[extract(before::shop::total, into = after::shop::clamp)]"));
        assert!(text.contains("#[rewrite(after::shop::web)]\nfn clamp_first__rewritten_in_9<T: Clone>()"));
        assert!(text.contains("#[change(after::shop::Cart, reason = \"A field.\")]"));
        // The line range of each statement is its place in the full text.
        let lines: Vec<&str> = text.lines().collect();
        for call in lowered.calls.iter().filter(|call| !call.function.is_empty()) {
            assert!(
                lines[call.lines.1 - 1].contains("fn ") || lines[call.lines.1 - 1].trim() == "}",
                "{call:?}"
            );
            assert!(lines[call.lines.0 - 1].starts_with("#["), "{call:?}: {}", lines[call.lines.0 - 1]);
        }
        // The full text reads again as the same text (no second marker).
        assert_eq!(full_text("step.rs", text), *text);
        assert_eq!(user_part(text), FILE.trim_end());
        // A file of the attribute form is not of the method form, and it stays as it is.
        let attributes = "use semilla_intent::prelude::*;\n#[same(shop::f)]\nfn f() {}\n";
        assert!(!is_method_form(attributes));
        assert_eq!(full_text("step.rs", attributes), attributes);
    }

    // rule+ R105.3-3
    // rule- R105.3-3
    #[test]
    fn a_hole_pairs_by_its_name_and_a_hole_of_one_side_is_a_value_of_that_side() {
        let lowered = lower("step.rs", FILE).unwrap();
        let call = &lowered.calls[1];
        assert_eq!(call.sentence, "Clamp first.");
        assert_eq!(call.one_side, [("card".to_string(), false)]);
        // Each closure of the attribute statement has the two holes, in one order.
        assert!(
            lowered
                .text
                .contains("(|x: u32, card: bool| before::shop::double(x),\n     |x: u32, card: bool| if card"),
            "{}",
            lowered.text
        );
        let clash = "fn g(s: &mut Step) {\n    s.rewritten(|x: u32| before::shop::f(x), |x: u64| after::shop::f(x), \"x\");\n}\n";
        let lowered = lower("step.rs", clash).unwrap();
        assert_eq!(lowered.findings.iter().map(|f| f.code).collect::<Vec<_>>(), [TWO_TYPES]);
        assert!(
            lowered.calls.len() == 1 && lowered.calls[0].error.as_deref().is_some_and(|error| error.starts_with("[S0143]")),
            "{:?}",
            lowered.calls
        );
        // The old type and the new type of one hole are the two versions of one type.
        let versions = "fn g(s: &mut Step) {\n    s.rewritten(|m: &before::shop::M| m.a(), |m: &after::shop::M, n: u8| m.b(n), \"x\");\n}\n";
        let lowered = lower("step.rs", versions).unwrap();
        assert!(lowered.findings.is_empty(), "{:?}", lowered.findings);
        assert!(
            lowered
                .text
                .contains("(|m: &before::shop::M, n: u8| m.a(),\n     |m: &after::shop::M, n: u8| m.b(n))"),
            "{}",
            lowered.text
        );
        // A pair of code with no hole is a correct statement.
        let none = "fn g(s: &mut Step) {\n    s.rewritten(|| before::shop::E::A, || after::shop::E::B(\"x\"), \"x\");\n}\n";
        let lowered = lower("step.rs", none).unwrap();
        assert!(lowered.findings.is_empty() && lowered.calls.len() == 1, "{:?}", lowered.findings);
    }

    // rule+ R105.1-2
    // rule- R105.1-2
    #[test]
    fn a_body_holds_only_direct_calls_on_the_group_parameter() {
        let good = "fn g(s: &mut Step) {\n    s.changed(after::shop::f, \"x\");\n}\n";
        assert_eq!(lower("step.rs", good).unwrap().findings, [] as [Finding; 0]);
        for (body, word) in [
            ("let why = \"x\";", "a `let`"),
            ("if true { s.changed(after::shop::f, \"x\"); }", "an `if`"),
            ("for _ in 0..2 {}", "a loop"),
            ("helper(s);", "a call of a helper"),
            ("println!(\"x\");", "a macro"),
            ("s.changed(after::shop::f, \"x\").clone();", "not a direct call"),
        ] {
            let text = format!("fn g(s: &mut Step) {{\n    {body}\n}}\n");
            let lowered = lower("step.rs", &text).unwrap();
            assert_eq!(lowered.findings.len(), 1, "{body}: {:?}", lowered.findings);
            let finding = &lowered.findings[0];
            assert_eq!((finding.code, finding.line), (NOT_A_CALL, 2), "{body}");
            assert!(
                finding.message.contains(word) && finding.message.contains("does not run it"),
                "{body}: {}",
                finding.message
            );
        }
        let signature = "fn g(s: &mut Step, x: u32) {\n    s.changed(after::shop::f, \"x\");\n}\n";
        assert_eq!(lower("step.rs", signature).unwrap().findings[0].code, GROUP_SIGNATURE);
    }

    // rule+ R105.3-1
    // rule- R105.3-1
    #[test]
    fn an_item_argument_is_a_path_a_closure_for_a_type_or_a_field_or_a_string() {
        let good = "fn g(s: &mut Step) {\n    s.changed(|_: &after::shop::Cart<u8>| (), \"x\");\n    s.added(\"shop::util\", \"x\");\n}\n";
        let lowered = lower("step.rs", good).unwrap();
        assert!(lowered.findings.is_empty(), "{:?}", lowered.findings);
        assert_eq!(lowered.calls[0].items, ["after::shop::Cart"]);
        assert_eq!(lowered.calls[1].strings, ["shop::util"]);
        let bad = "fn g(s: &mut Step) {\n    s.became(1, 2, \"x\");\n}\n";
        let lowered = lower("step.rs", bad).unwrap();
        assert_eq!(lowered.findings.iter().map(|f| f.code).collect::<Vec<_>>(), [NOT_AN_ITEM, NOT_AN_ITEM]);
        assert!(lowered.findings[0].message.contains("`1` is not an item"));
        assert!(
            lowered.calls.iter().all(|call| call.error.is_some() && call.function.is_empty()) && !lowered.text.contains("#[rename"),
            "a call with an error gives no statement, and it stays in the list: {:?}",
            lowered.calls
        );
        // A string is not an item of `rewritten_in`, and a closure with a call is not a field.
        let bad = "fn g(s: &mut Step) {\n    s.rewritten_in(\"shop::web\", |x: u32| x, |x: u32| x, \"x\");\n    s.changed(|c: &after::shop::Cart| c.total(), \"x\");\n}\n";
        assert_eq!(
            lower("step.rs", bad).unwrap().findings.iter().map(|f| f.code).collect::<Vec<_>>(),
            [NOT_AN_ITEM, NOT_AN_ITEM]
        );
    }

    // rule+ R105.3-2
    // rule- R105.3-2
    #[test]
    fn a_path_has_a_version_prefix() {
        let good = "fn g(s: &mut Step) {\n    s.changed(<after::shop::Cart as core::fmt::Display>::fmt, \"x\");\n}\n";
        assert_eq!(lower("step.rs", good).unwrap().findings, [] as [Finding; 0]);
        let bad = "fn g(s: &mut Step) {\n    s.changed(shop::total, \"x\");\n}\n";
        let found = &lower("step.rs", bad).unwrap().findings;
        assert_eq!(found.iter().map(|f| f.code).collect::<Vec<_>>(), [OTHER_PATH]);
        assert!(found[0].message.contains("after::shop::total"), "{}", found[0].message);
    }

    // rule+ R105.1-2
    #[test]
    fn the_why_is_a_literal_and_a_call_has_no_behavior_word() {
        let lowered = lower("step.rs", FILE).unwrap();
        assert_eq!(lowered.calls[1].why, "A card gives the low fee.");
        // No statement of the generated part claims a behavior: no `#[same]`, no property.
        assert!(!lowered.text.contains("#[same(") && !lowered.text.contains("-> bool"), "{}", lowered.text);
        let bad = "const WHY: &str = \"x\";\nfn g(s: &mut Step) {\n    s.changed(after::shop::f, WHY);\n    s.changed(after::shop::f, \"\");\n}\n";
        let found = lower("step.rs", bad).unwrap().findings;
        assert_eq!(found.iter().map(|f| f.code).collect::<Vec<_>>(), [NOT_A_LITERAL, NOT_A_LITERAL]);
    }

    // rule+ R105.4-1
    // rule- R105.4-1
    #[test]
    fn a_pair_of_items_is_the_pair_check_and_another_map_of_code_is_a_sentence() {
        let text = "fn g(s: &mut Step) {\n    s.became(before::shop::a, after::shop::b, \"x\");\n    s.moved_code((before::shop::a, before::shop::b), (after::shop::a,), \"y\");\n    s.moved_code((before::shop::a,), (after::shop::c,), \"z\");\n    s.reshaped(|old: before::shop::Pair| after::shop::Span { start: old.0, end: old.1 }, \"w\");\n}\n";
        let lowered = lower("step.rs", text).unwrap();
        let kinds: Vec<&str> = lowered.calls.iter().map(|call| call.kind.as_str()).collect();
        assert_eq!(kinds, ["rename", "inlined", "extract", "relation"]);
        assert!(lowered.text.contains("#[inlined(after::shop::a, from = before::shop::b)]"));
        assert!(
            lowered.text.contains(
                "#[relation]\nfn g__reshaped_4(old: before::shop::Pair) -> after::shop::Span { after::shop::Span { start: old.0, end: old.1 } }"
            ),
            "{}",
            lowered.text
        );
        // A pair of items is the pair check, not a sentence.
        assert!(
            lowered.text.contains("#[rename(before::shop::a, after::shop::b)]") && !lowered.text.contains("#[change(before::shop::a, after::shop::b"),
            "{}",
            lowered.text
        );
    }
}

/// [R105.2-1] The source of the prelude crate: its documentation is the guide of the method form.
pub const PRELUDE: &str = include_str!("../../semilla-intent-prelude/src/lib.rs");

/// The lines of a doc text for a reader: the hidden lines of a code block (`# …`) go, and a code
/// fence with no language gets `rust`.
fn doc_text(lines: &[String]) -> String {
    let mut out = Vec::new();
    let mut code = false;
    for line in lines {
        if line.trim_start().starts_with("```") {
            let fence = line.trim();
            out.push(if !code && fence == "```" { "```rust".to_string() } else { line.clone() });
            code = !code;
            continue;
        }
        if code && (line.trim() == "#" || line.trim_start().starts_with("# ")) {
            continue;
        }
        out.push(line.clone());
    }
    out.join("\n")
}

/// The doc lines of a node: each `///` or `//!` line with its mark and one space gone.
fn doc_lines(node: &ra_ap_syntax::SyntaxNode) -> Vec<String> {
    node.children_with_tokens()
        .filter(|element| matches!(element.kind(), ra_ap_syntax::SyntaxKind::COMMENT | ra_ap_syntax::SyntaxKind::DOC_COMMENT))
        .flat_map(|element| element.to_string().lines().map(str::to_string).collect::<Vec<_>>())
        .filter_map(|line| {
            line.trim()
                .strip_prefix("///")
                .map(|rest| rest.strip_prefix(' ').unwrap_or(rest).to_string())
        })
        .collect()
}

/// [R105.2-1] The documentation of the method form as plain text (`semilla intent doc`): the
/// guide at the top of the prelude crate, the type `Step`, and each method
/// with its signature. No network and no browser: the text comes from the source of the crate.
pub fn documentation() -> String {
    let parse = ast::SourceFile::parse(PRELUDE, Edition::Edition2024);
    let top: Vec<String> = PRELUDE
        .lines()
        .take_while(|line| line.starts_with("//!"))
        .map(|line| {
            line.trim_start_matches("//!")
                .strip_prefix(' ')
                .unwrap_or(line.trim_start_matches("//!"))
                .to_string()
        })
        .collect();
    // The guide part of the top text: the part before the attribute form.
    let guide: Vec<String> = top.iter().take_while(|line| !line.starts_with("# The attribute form")).cloned().collect();
    let mut out = format!("# The intent file (the method form)\n\n{}\n", doc_text(&guide));
    for item in parse.tree().items() {
        match &item {
            ast::Item::Struct(found) if found.name().is_some_and(|name| name.text() == "Step") => {
                let _ = write!(out, "\n# `Step`\n\n{}\n", doc_text(&doc_lines(found.syntax())));
            }
            ast::Item::Impl(block) if block.self_ty().is_some_and(|ty| ty.syntax().text() == "Step") => {
                for function in block.syntax().descendants().filter_map(ast::Fn::cast) {
                    let name = function.name().map_or_default(|name| name.text().to_string());
                    let generics = function.generic_param_list().map_or_default(|list| list.syntax().text().to_string());
                    let params = function.param_list().map_or_default(|list| list.syntax().text().to_string());
                    let _ = write!(
                        out,
                        "\n## `s.{name}`\n\n```rust\npub fn {name}{generics}{params}\n```\n\n{}\n",
                        doc_text(&doc_lines(function.syntax()))
                    );
                }
            }
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod doc_tests {
    use super::*;

    // rule+ R105.2-1
    // rule- R105.2-1
    #[test]
    fn each_method_has_the_four_parts_of_its_documentation_and_an_example() {
        let text = documentation();
        let methods = [
            "intent",
            "changed",
            "became",
            "moved_code",
            "rewritten",
            "rewritten_in",
            "reshaped",
            "added",
            "removed",
            "reason_for",
        ];
        for method in methods {
            let start = text.find(&format!("## `s.{method}`")).unwrap_or_else(|| panic!("no part for `{method}`"));
            let rest = &text[start + 4..];
            let part = &rest[..rest.find("\n## ").unwrap_or(rest.len())];
            for head in [
                "**What it means.**",
                "**What Semilla checks.**",
                "**What the output shows.**",
                "```rust\n",
            ] {
                assert!(part.contains(head), "`{method}` has no `{head}`");
            }
            // The example calls the method, and the hidden lines of the doc test do not show.
            assert!(part.contains(&format!("s.{method}(")), "`{method}` has no example of the call");
            assert!(!part.contains("# extern crate"), "{part}");
        }
        assert!(text.contains("Semilla reads the calls from the compiled file") && text.contains("it never runs the file"));
        assert!(
            !text.contains("# The claims (attributes on a function)"),
            "the old attribute part is not in the guide"
        );
        // A method with no part fails the check of the scan (the scan reads the methods of the source).
        let missing = text.replace("## `s.reshaped`", "## reshaped");
        assert!(!missing.contains("## `s.reshaped`"));
        let count = PRELUDE.lines().filter(|line| line.starts_with("    pub fn ")).count();
        assert_eq!(count, methods.len(), "each method of `Step` is in the list of this test");
    }
}
