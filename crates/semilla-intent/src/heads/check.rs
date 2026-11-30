//! The check of the heads of the claims of one file.

use ra_ap_syntax::ast::{self, HasAttrs, HasModuleItem, HasName};
use ra_ap_syntax::{AstNode, Edition, TextRange};

use super::{Body, Finding, Head, KINDS, Kind, Lines, OPTIONS, Scope, arguments, bad_scope_path, closure_form_error, path_list, text_size};

/// [R78.3-2] Reads the heads of the claims of one file and checks the meaning of each attribute.
/// [R121-3] An item that rustc cannot parse gives no head and no finding here (rustc gives the
/// error); each other item of the file keeps its head.
#[must_use]
pub fn check(path: &str, text: &str) -> (Vec<Head>, Vec<Finding>) {
    let parse = ast::SourceFile::parse(text, Edition::Edition2024);
    let errors: Vec<TextRange> = parse.errors().iter().map(ra_ap_syntax::SyntaxError::range).collect();
    let mut checker = Checker {
        path,
        text,
        lines: Lines::new(text),
        heads: Vec::new(),
        findings: Vec::new(),
    };
    let clean = |item: &ast::Item| {
        let range = item.syntax().text_range();
        !errors.iter().any(|error| range.contains_range(*error) || error.contains_range(range))
    };
    for item in parse.tree().items().filter(clean) {
        checker.item(item);
    }
    (checker.heads, checker.findings)
}

/// The state of the check of one file: the heads and the findings in the order of the file.
struct Checker<'a> {
    path: &'a str,
    text: &'a str,
    lines: Lines,
    heads: Vec<Head>,
    findings: Vec<Finding>,
}

/// The facts of a function that each of its attributes uses.
struct Function {
    item: ast::Fn,
    name: String,
    body_empty: bool,
    params: usize,
    signature: Vec<(String, String)>,
    returns_bool: bool,
}

/// One argument of an attribute and its range in the file.
struct Argument<'a> {
    text: &'a str,
    range: TextRange,
}

impl Argument<'_> {
    /// The key and the value of an option `KEY = VALUE`; `None` for a path.
    fn option(&self) -> Option<(&str, &str)> {
        self.text
            .split_once('=')
            .map(|(key, value)| (key.trim(), value.trim()))
            .filter(|(key, value)| !value.starts_with('=') && !key.is_empty() && key.chars().all(|c| c.is_alphanumeric() || c == '_'))
    }
}

impl Function {
    fn new(function: ast::Fn) -> Function {
        let name = function.name().map_or_default(|name| name.text().to_string());
        let body_empty = function
            .body()
            .is_none_or(|body| body.statements().next().is_none() && body.tail_expr().is_none());
        let params = function.param_list().map_or(0, |list| list.params().count());
        let signature: Vec<(String, String)> = function
            .param_list()
            .into_iter()
            .flat_map(|list| list.params())
            .map(|param| {
                (
                    param.pat().map_or_default(|pat| pat.syntax().text().to_string()),
                    param.ty().map_or_default(|ty| ty.syntax().text().to_string()),
                )
            })
            .collect();
        let returns_bool = function
            .ret_type()
            .and_then(|ret| ret.ty())
            .is_some_and(|ty| ty.syntax().text() == "bool");
        Function {
            item: function,
            name,
            body_empty,
            params,
            signature,
            returns_bool,
        }
    }

    /// The range of the name of the function, or the range of the attribute for no name.
    fn name_range(&self, attr_range: TextRange) -> TextRange {
        self.item.name().map_or(attr_range, |name| name.syntax().text_range())
    }
}

impl Checker<'_> {
    fn add(&mut self, code: &'static str, error: bool, range: TextRange, message: String, fix: Option<(usize, usize, String)>) {
        let (start, end) = (usize::from(range.start()), usize::from(range.end()));
        let (line, column) = self.lines.at(self.text, start);
        self.findings.push(Finding {
            code,
            error,
            file: self.path.to_string(),
            line,
            column,
            start,
            end,
            message,
            fix,
        });
    }

    fn item(&mut self, item: ast::Item) {
        match item {
            ast::Item::Fn(function) => self.function(&Function::new(function)),
            ast::Item::Use(_) | ast::Item::Const(_) | ast::Item::MacroCall(_) => {}
            other => {
                let first = other
                    .syntax()
                    .first_token()
                    .map_or(other.syntax().text_range(), |token| token.text_range());
                self.add(
                    "S0101",
                    true,
                    first,
                    "an intent file has claims, relations, `use` items, `const` items, and `intent!(\"TEXT\")` only".into(),
                    None,
                );
            }
        }
    }

    fn function(&mut self, function: &Function) {
        for attr in function.item.attrs() {
            self.attribute(function, &attr);
        }
    }

    /// Reads the head of one claim attribute, checks it, and keeps it.
    fn attribute(&mut self, function: &Function, attr: &ast::Attr) {
        let Some(path) = attr.path() else { return };
        let attr_name = path.syntax().text().to_string();
        let attr_name = attr_name.rsplit("::").next().unwrap_or("").to_string();
        let Some(kind) = KINDS.iter().find(|kind| kind.name == attr_name) else {
            return;
        };
        let mut head = Head {
            function: function.name.clone(),
            kind: kind.name.to_string(),
            scope: Vec::new(),
            scope_at: Vec::new(),
            cfg: None,
            reason: None,
            except: Vec::new(),
            empty_body: function.body_empty,
            params: function.params,
            signature: function.signature.clone(),
            closure: false,
            closures: Vec::new(),
            closure_types: Vec::new(),
            sentence: false,
            first: 0,
            conversion: false,
            line: self.lines.at(self.text, usize::from(attr.syntax().text_range().start())).0,
            later: kind.later.map(str::to_string),
        };
        let args = attr
            .syntax()
            .descendants()
            .find_map(ast::TokenTree::cast)
            .map_or_default(|tree| arguments(&tree));
        for (text, range) in &args {
            self.argument(kind, &mut head, &Argument { text, range: *range });
        }
        let attr_range = attr.syntax().text_range();
        self.scope_paths(kind, &head);
        let closure_form = self.closure_form(kind, function, &mut head, attr_range);
        let conversion = self.conversion(kind, function, &mut head, attr_range);
        self.scope_count(kind, &head, closure_form || conversion, attr_range);
        if kind.name == "different" && function.params > 0 {
            let range = function.item.param_list().map_or(attr_range, |list| list.syntax().text_range());
            self.add(
                "S0104",
                true,
                range,
                format!("a `different` claim has one input, so `fn {}()` has no parameter", function.name),
                None,
            );
        }
        self.body_form(kind, function, &mut head, closure_form, attr_range);
        if !function.body_empty && kind.body != Body::Empty && !function.returns_bool && !conversion {
            self.returns_bool(function, attr_range);
        }
        if let Some(batch) = kind.later {
            self.add(
                "S0110",
                false,
                attr_range,
                format!(
                    "the model cannot check `#[{}]` yet: it comes in batch {batch}; the step shows the claim as \"claimed\"",
                    kind.name
                ),
                None,
            );
        }
        self.heads.push(head);
    }

    fn argument(&mut self, kind: &Kind, head: &mut Head, arg: &Argument) {
        if let Some((key, value)) = arg.option() {
            self.option(kind, head, arg, key, value);
            return;
        }
        let (start, end) = (usize::from(arg.range.start()), usize::from(arg.range.end()));
        let (line, column) = self.lines.at(self.text, start);
        // [R104.5-1] The first argument of `extract` and `inlined` can be a list.
        let parts = if matches!(kind.name, "extract" | "inlined") {
            path_list(arg.text)
        } else {
            vec![arg.text.to_string()]
        };
        for part in parts {
            head.scope.push(part);
            head.scope_at.push((line, column, start, end));
        }
    }

    /// Reads one option `KEY = VALUE` of an attribute.
    fn option(&mut self, kind: &Kind, head: &mut Head, arg: &Argument, key: &str, value: &str) {
        let key_range = TextRange::at(arg.range.start(), text_size(key.len()));
        match key {
            "cfg" => {
                let predicate = value.trim_matches('"').to_string();
                if let Err(cause) = crate::cfg_holds(&predicate, &std::collections::BTreeSet::default()) {
                    self.add(
                        "S0109",
                        true,
                        arg.range,
                        format!("the `cfg` predicate `{predicate}` does not parse: {cause}"),
                        None,
                    );
                }
                head.cfg = Some(predicate);
            }
            "reason" => head.reason = Some(value.trim_matches('"').to_string()),
            "except" => head.except = self.except(arg, value),
            "at" if kind.name == "loop_relation" => {}
            // [R94.6-1] The second path of `extract` (`into = …`) and of
            // `inlined` (`from = …`) is a part of the scope.
            "into" | "from" if (kind.name == "extract" && key == "into") || (kind.name == "inlined" && key == "from") => {
                let at = usize::from(arg.range.start()) + arg.text.len() - arg.text.trim_start_matches(|c: char| c != '=').len() + 1;
                let (line, column) = self.lines.at(self.text, at);
                if head.first == 0 {
                    head.first = head.scope.len();
                }
                // [R104.5-1] A list of paths: `into = [after::B, after::C]`.
                for part in path_list(value) {
                    head.scope.push(part);
                    head.scope_at.push((line, column, at, usize::from(arg.range.end())));
                }
            }
            other => {
                let best = OPTIONS
                    .iter()
                    .min_by_key(|option| crate::distance_of(other, option))
                    .copied()
                    .unwrap_or("reason");
                self.add(
                    "S0107",
                    true,
                    key_range,
                    format!(
                        "`#[{}]` has no option `{other}`; the options are `cfg = \"…\"`, `reason = \"…\"`, `except = [NAME, …]`",
                        kind.name
                    ),
                    Some((usize::from(key_range.start()), usize::from(key_range.end()), best.to_string())),
                );
            }
        }
    }

    /// The names of the option `except = [NAME, …]`, with a finding for each name that the
    /// model cannot ignore.
    fn except(&mut self, arg: &Argument, value: &str) -> Vec<String> {
        let names: Vec<String> = value
            .trim_start_matches('[')
            .trim_end_matches(']')
            .split(',')
            .map(|name| name.trim().to_string())
            .filter(|name| !name.is_empty())
            .collect();
        for name in names.iter().filter(|name| !crate::prelude::EXCEPT.contains(&name.as_str())) {
            self.add(
                "S0108",
                false,
                arg.range,
                format!("the model cannot ignore the observation `{name}` yet: the claim stays \"claimed\" (only `panic_message` now)"),
                None,
            );
        }
        names
    }

    /// [R87.3-1] A scope path that rustc cannot take: Semilla rejects it before the compile.
    fn scope_paths(&mut self, kind: &Kind, head: &Head) {
        if kind.scope != Scope::Items {
            return;
        }
        let bad: Vec<_> = head
            .scope
            .iter()
            .zip(&head.scope_at)
            .filter_map(|(arg, at)| bad_scope_path(arg).map(|plain| (arg, at, plain)))
            .collect();
        for (arg, at, plain) in bad {
            let range = TextRange::new(text_size(at.2), text_size(at.3));
            let fix = (!plain.is_empty()).then(|| (at.2, at.3, plain.clone()));
            let help = if plain.is_empty() { String::new() } else { format!(": write `{plain}`") };
            self.add(
                "S0113",
                true,
                range,
                format!("the scope path `{arg}` has generic arguments or an empty part, and rustc cannot take it{help}"),
                fix,
            );
        }
    }

    /// [R97.1-1] The closure form of `rewrite` (design 97): a body with the two closures. True
    /// for the closure form.
    fn closure_form(&mut self, kind: &Kind, function: &Function, head: &mut Head, attr_range: TextRange) -> bool {
        let closure_form = kind.name == "rewrite" && !function.body_empty;
        if !closure_form {
            return false;
        }
        head.closure = true;
        if let Some(ast::Expr::TupleExpr(tuple)) = function.item.body().and_then(|body| body.tail_expr()) {
            head.closures.extend(tuple.fields().filter_map(|field| match field {
                ast::Expr::ClosureExpr(closure) => Some(closure_parts(&closure)),
                _ => None,
            }));
            head.closure_types.extend(tuple.fields().filter_map(|field| match field {
                ast::Expr::ClosureExpr(closure) => Some(closure.param_list().map_or_default(|list| {
                    list.params()
                        .map(|param| param.ty().map_or_default(|ty| ty.syntax().text().to_string()))
                        .collect()
                })),
                _ => None,
            }));
        }
        if let Some(message) = closure_form_error(&function.item, head.scope.len()) {
            self.add(
                "S0114",
                true,
                function.item.body().map_or(attr_range, |body| body.syntax().text_range()),
                message,
                None,
            );
        }
        true
    }

    /// [R103.1-1] The pair of types (design 103): `#[relation]` with no path is a
    /// conversion function with one parameter (the old value) and a result (the new
    /// value). The claim form of design 82 has two paths. True for the pair of types.
    fn conversion(&mut self, kind: &Kind, function: &Function, head: &mut Head, attr_range: TextRange) -> bool {
        let conversion = kind.name == "relation" && head.scope.is_empty() && !function.body_empty;
        if !conversion {
            return false;
        }
        head.conversion = true;
        let name = &function.name;
        let returns = function.item.ret_type().and_then(|ret| ret.ty()).map(|ty| ty.syntax().text().to_string());
        let message = match (function.params, returns.as_deref()) {
            (_, None) => Some(format!(
                "the pair of types `fn {name}` has no result: write `-> after::TYPE` (the new value)"
            )),
            (_, Some("bool")) => Some(format!(
                "the pair of types `fn {name}` returns `bool`: a conversion returns the new value (`-> after::TYPE`); the claim form of design 82 is `#[relation(before::T, after::T)]`"
            )),
            (1, _) => None,
            (count, _) => Some(format!(
                "the pair of types `fn {name}` has {count} parameter(s): it has one, the old value (`old: before::TYPE`)"
            )),
        };
        if let Some(message) = message {
            self.add("S0115", true, function.name_range(attr_range), message, None);
        }
        true
    }

    /// The count of the scope paths for the kind of scope of the attribute.
    fn scope_count(&mut self, kind: &Kind, head: &Head, other_form: bool, attr_range: TextRange) {
        match kind.scope {
            _ if other_form => {}
            Scope::Items if head.scope.is_empty() => self.add(
                "S0102",
                true,
                attr_range,
                format!(
                    "`#[{}]` names no scope: give an item, for example `#[{}(shop::parse)]`",
                    kind.name, kind.name
                ),
                None,
            ),
            Scope::Two if matches!(kind.name, "extract" | "inlined") && (head.first == 0 || head.scope.len() <= head.first) => self.add(
                "S0103",
                true,
                attr_range,
                format!(
                    "`#[{}]` needs a first path (or a list `[A, B]`) and `{}` with a path (or a list)",
                    kind.name,
                    if kind.name == "extract" { "into = …" } else { "from = …" }
                ),
                None,
            ),
            Scope::Two if matches!(kind.name, "extract" | "inlined") => {}
            Scope::Two if head.scope.len() != 2 => self.add(
                "S0103",
                true,
                attr_range,
                format!(
                    "`#[{}]` has {} path(s); it needs two: `#[{}(OLD, NEW)]`",
                    kind.name,
                    head.scope.len(),
                    kind.name
                ),
                None,
            ),
            _ => {}
        }
    }

    /// The form of the body for the kind of body of the attribute.
    fn body_form(&mut self, kind: &Kind, function: &Function, head: &mut Head, closure_form: bool, attr_range: TextRange) {
        let body_empty = function.body_empty;
        match kind.body {
            // [R102.6-1] `#[change(SCOPE, reason = "…")]` with an empty body is a sentence on
            // a scope (design 102): a correct statement that Semilla never checks.
            Body::Property if body_empty && kind.name == "change" && head.reason.is_some() => head.sentence = true,
            Body::Property if body_empty && kind.name == "change" => self.add(
                "S0105",
                true,
                function.name_range(attr_range),
                "a `change` sentence with no body needs `reason = \"…\"` (a sentence on a scope, design 102); a property claim has a `bool` body"
                    .to_string(),
                None,
            ),
            Body::Property if body_empty => self.add(
                "S0105",
                true,
                function.name_range(attr_range),
                format!("a `{}` claim is a property: the body is a `bool` expression", kind.name),
                None,
            ),
            Body::Empty if !body_empty && !closure_form => self.add(
                "S0111",
                true,
                function.name_range(attr_range),
                format!("`#[{}]` is a hint: `fn {}()` has an empty body", kind.name, function.name),
                None,
            ),
            _ => {}
        }
    }

    /// A property with a body that does not return `bool`. The fix: `-> bool` after the
    /// parameter list.
    fn returns_bool(&mut self, function: &Function, attr_range: TextRange) {
        let fix = match (function.item.ret_type(), function.item.param_list()) {
            (None, Some(list)) => Some((
                usize::from(list.syntax().text_range().end()),
                usize::from(list.syntax().text_range().end()),
                " -> bool".to_string(),
            )),
            _ => None,
        };
        self.add(
            "S0106",
            true,
            function.name_range(attr_range),
            format!("the property `fn {}` returns `bool`: write `-> bool`", function.name),
            fix,
        );
    }
}

/// The parameter names of a closure and the source text of its body.
fn closure_parts(closure: &ast::ClosureExpr) -> (Vec<String>, String) {
    let names = closure.param_list().map_or_default(|list| {
        list.params()
            .map(|param| param.pat().map_or_default(|pat| pat.syntax().text().to_string()))
            .collect()
    });
    (names, closure.body().map_or_default(|body| body.syntax().text().to_string()))
}
