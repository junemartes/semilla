//! The lowering of a file of the method form to the attribute statements.

use ra_ap_syntax::ast::{self, HasArgList, HasGenericArgs, HasGenericParams, HasName};
use ra_ap_syntax::{AstNode, Edition, TextRange};
use std::fmt::Write as _;

use super::{
    Call, Closure, GROUP_SIGNATURE, ItemArg, Lowered, MARKER, NOT_A_CALL, NOT_CODE, Reader, TWO_TYPES, doc_of, groups, is_method_form, made_type,
    module, one_line, plain_type, tail, tuple, type_path, user_part,
};
use crate::heads::Lines;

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
    let user_lines = user.lines().count();
    let mut lowering = Lowering {
        reader: Reader {
            path,
            text: user,
            lines: Lines::new(user),
            findings: Vec::new(),
        },
        out: format!("{user}\n\n{MARKER}\n"),
        line: user_lines + 2,
        calls: Vec::new(),
    };
    // A parse error: rustc gives it, and the file has no statement.
    if !parse.errors().is_empty() {
        return Some(Lowered {
            text: lowering.out,
            calls: lowering.calls,
            findings: Vec::new(),
            user_lines,
        });
    }
    for function in groups(&parse.tree()) {
        lowering.group(&function);
    }
    Some(Lowered {
        text: lowering.out,
        calls: lowering.calls,
        findings: lowering.reader.findings,
        user_lines,
    })
}

/// [R121-1] True if a text of lowered statements is Rust code: the parser of the workspace reads
/// it with no error. A made name of the item tree of Semilla (`k::word#0`, `k::use#1`) is no
/// path of the language, so a statement with one is not Rust code.
#[must_use]
pub fn is_rust(text: &str) -> bool {
    ast::SourceFile::parse(text, Edition::Edition2024).errors().is_empty()
}

/// The state of the lowering of one file: the full text, its last line, and the calls.
struct Lowering<'t> {
    reader: Reader<'t>,
    out: String,
    line: usize,
    calls: Vec<Call>,
}

/// The parts of a group function that each of its statements uses.
struct Group {
    name: String,
    receiver: String,
    generics: String,
    wheres: String,
    sentence: String,
}

impl Lowering<'_> {
    /// Lowers the statements of one group function.
    fn group(&mut self, function: &ast::Fn) {
        let name = function.name().map_or_default(|name| name.text().to_string());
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
            self.reader.add(GROUP_SIGNATURE, name_range, format!("the group `fn {name}` has the signature `fn {name}(s: &mut Step)`: one parameter, no return value (its generic parameters are the type holes)"), None);
            return;
        }
        let group = Group {
            name,
            receiver,
            generics: function.generic_param_list().map_or_default(|list| list.syntax().text().to_string()),
            wheres: function.where_clause().map_or_default(|clause| format!(" {}", clause.syntax().text())),
            sentence: doc_of(function),
        };
        let Some(body) = function.body() else { return };
        let statements = self.statements(&body);
        let mut index = 0;
        for (expr, range) in statements {
            self.statement(&group, &mut index, &expr, range);
        }
    }

    /// The expressions of the body of a group, with a finding for each statement that is not an
    /// expression.
    fn statements(&mut self, body: &ast::BlockExpr) -> Vec<(ast::Expr, TextRange)> {
        let mut statements: Vec<(ast::Expr, TextRange)> = Vec::new();
        for statement in body.statements() {
            match &statement {
                ast::Stmt::ExprStmt(expr) if expr.expr().is_some() => statements.push((expr.expr().unwrap(), statement.syntax().text_range())),
                ast::Stmt::LetStmt(_) => self.reader.add(NOT_A_CALL, statement.syntax().text_range(), "a `let` is not a statement of the method form: a body holds only calls `s.METHOD(…);` (Semilla reads this file and does not run it)".into(), None),
                _ => self.reader.add(NOT_A_CALL, statement.syntax().text_range(), "an item is not a statement of the method form: a body holds only calls `s.METHOD(…);` (Semilla reads this file and does not run it)".into(), None),
            }
        }
        if let Some(tail) = body.tail_expr() {
            let range = tail.syntax().text_range();
            statements.push((tail, range));
        }
        statements
    }

    /// The direct call on the group parameter, or a finding for each other expression.
    fn call_of(&mut self, receiver: &str, expr: &ast::Expr, range: TextRange) -> Option<ast::MethodCallExpr> {
        match expr {
            ast::Expr::MethodCallExpr(call)
                if call
                    .receiver()
                    .is_some_and(|found| matches!(&found, ast::Expr::PathExpr(_)) && found.syntax().text() == receiver) =>
            {
                Some(call.clone())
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
                self.reader.add(NOT_A_CALL, range, format!("{what} is not a statement of the method form: a body holds only direct calls `{receiver}.METHOD(…);` (Semilla reads this file and does not run it)"), None);
                None
            }
        }
    }

    /// Lowers one statement of a group. `index` counts the calls of the group.
    fn statement(&mut self, group: &Group, index: &mut usize, expr: &ast::Expr, range: TextRange) {
        let Some(call) = self.call_of(&group.receiver, expr, range) else {
            return;
        };
        *index += 1;
        let method = call.name_ref().map_or_default(|name| name.text().to_string());
        let args: Vec<ast::Expr> = call.arg_list().map_or_default(|list| list.args().collect());
        let start = usize::from(call.syntax().text_range().start());
        let end = usize::from(call.syntax().text_range().end());
        let (call_line, column) = self.reader.lines.at(self.reader.text, start);
        let end_line = self.reader.lines.at(self.reader.text, end.saturating_sub(1)).0;
        let function_name = format!("{}__{method}_{index}", group.name);
        let mut entry = Call {
            group: group.name.clone(),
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
            sentence: group.sentence.clone(),
            error: None,
            construct: String::new(),
            code: Vec::new(),
        };
        let before = self.reader.findings.len();
        // The count of the arguments: rustc gives the error of a wrong count.
        let expected = match method.as_str() {
            "intent" => 1,
            "changed" | "added" | "removed" | "reshaped" | "reason_for" | "dependency_added" | "dependency_removed" | "dependency_changed"
            | "feature_added" | "feature_removed" | "feature_changed" | "doc_test_added" | "doc_test_changed" | "doc_test_removed" => 2,
            "became" | "moved_code" | "rewritten" | "new_construct" | "inserted_in" | "deleted_in" => 3,
            "rewritten_in" | "head_changed" | "body_changed" => 4,
            _ => usize::MAX,
        };
        if args.len() != expected {
            return;
        }
        let statement = Statement {
            reader: &mut self.reader,
            entry: &mut entry,
            group,
            call: &call,
            method: &method,
            args: &args,
            function_name: &function_name,
        }
        .lower();
        self.keep(entry, statement, before);
    }

    /// Keeps a call: its statement goes into the full text. A call with an error of the form has
    /// no statement.
    fn keep(&mut self, mut entry: Call, statement: Option<String>, before: usize) {
        let errors: Vec<String> = self.reader.findings[before..]
            .iter()
            .map(|finding| format!("[{}] {}", finding.code, finding.message))
            .collect();
        let Some(statement) = statement.filter(|_| errors.is_empty()) else {
            // [R105.6-2] A call with an error of the form keeps its place in the list.
            if !errors.is_empty() {
                entry.error = Some(errors.join("; "));
                entry.function = String::new();
                self.calls.push(entry);
            }
            return;
        };
        let shown = format!("// {}:{}: s.{}(…) in `{}`", self.reader.path, entry.line, entry.method, entry.group);
        let _ = write!(self.out, "\n{shown}\n{statement}\n");
        // An empty line, the line of the place, then the statement.
        let first = self.line + 3;
        let count = statement.lines().count();
        entry.lines = (first, first + count - 1);
        self.line = first + count - 1;
        self.calls.push(entry);
    }
}

/// The lowering of one call with the right count of arguments to its attribute statement.
struct Statement<'a, 't> {
    reader: &'a mut Reader<'t>,
    entry: &'a mut Call,
    group: &'a Group,
    call: &'a ast::MethodCallExpr,
    method: &'a str,
    args: &'a [ast::Expr],
    function_name: &'a str,
}

impl Statement<'_, '_> {
    /// The attribute statement of the call; `None` for an error of the form or an unknown method.
    fn lower(&mut self) -> Option<String> {
        match self.method {
            "intent" => self.intent(),
            "reason_for" => self.reason_for(),
            "changed" => self.changed(),
            "became" => self.became(),
            "moved_code" => self.moved_code(),
            "rewritten" | "rewritten_in" => self.rewritten(),
            "reshaped" => self.reshaped(),
            "added" | "removed" => self.added_or_removed(),
            "new_construct" => self.new_construct(),
            "head_changed" | "body_changed" | "inserted_in" | "deleted_in" | "doc_test_added" | "doc_test_changed" | "doc_test_removed" => {
                self.tree_form()
            }
            "dependency_added" | "dependency_removed" | "dependency_changed" | "feature_added" | "feature_removed" | "feature_changed" => {
                self.manifest_fact()
            }
            // An unknown method: rustc gives the error (E0599).
            _ => None,
        }
    }

    fn reason(&self) -> String {
        format!("reason = {:?}", self.entry.why)
    }

    fn intent(&mut self) -> Option<String> {
        let text = self.reader.literal(&self.args[0], "the text of the intent")?;
        self.entry.kind = "intent".into();
        self.entry.function = String::new();
        self.entry.why.clone_from(&text);
        Some(format!("intent!({text:?});"))
    }

    /// [R106.4-3] The reason for a spotlight: the same entry as `--reason 'KEY=WHY'`
    /// (design 106). It has no attribute statement: a comment keeps its place.
    fn reason_for(&mut self) -> Option<String> {
        let key = self.reader.literal(&self.args[0], "the key of the spotlight");
        let why = self.reader.literal(&self.args[1], "`why`");
        let (key, why) = key.zip(why)?;
        self.entry.kind = "reason".into();
        self.entry.strings.push(key.clone());
        self.entry.why = why;
        Some(format!("// the reason for the spotlight {key:?}"))
    }

    fn changed(&mut self) -> Option<String> {
        let item = self.reader.item(self.method, &self.args[0], true);
        let why = self.reader.literal(&self.args[1], "`why`");
        let (item, why) = item.zip(why)?;
        self.entry.why = why;
        self.entry.items.push(item.scope());
        if let ItemArg::Text(text) = &item {
            self.entry.strings.push(text.clone());
        }
        // [R105.4-1] The sentence of today on the scope (`#[change]`): no claim of
        // the behavior (the judgment comes from Semilla, R105.5-1).
        self.entry.kind = "change".into();
        Some(format!(
            "#[{}({}, {})]\nfn {}() {{}}",
            self.entry.kind,
            item.scope(),
            self.reason(),
            self.function_name
        ))
    }

    /// [R130-4] A new construct for a change that no form can state: the place has the check of
    /// a place with an edit (`#[change]`), and the text of the construct goes with the call.
    fn new_construct(&mut self) -> Option<String> {
        let item = self.reader.item(self.method, &self.args[0], true);
        let what = self.reader.literal(&self.args[1], "the construct");
        let why = self.reader.literal(&self.args[2], "`why`");
        let ((item, what), why) = item.zip(what).zip(why)?;
        self.entry.why = why;
        self.entry.construct = what;
        self.entry.items.push(item.scope());
        if let ItemArg::Text(text) = &item {
            self.entry.strings.push(text.clone());
        }
        self.entry.kind = "change".into();
        Some(format!(
            "#[change({}, {})]\nfn {}() {{}}",
            item.scope(),
            self.reason(),
            self.function_name
        ))
    }

    /// [R132-1] [R132-3] A form with a check of its own on the syntax trees (`head_changed`,
    /// `inserted_in`, `deleted_in`): the place has the check of a place with an edit
    /// (`#[change]`), and the code strings go with the call. Semilla compares their tokens with
    /// the two trees.
    fn tree_form(&mut self) -> Option<String> {
        let (place, rest) = self.args.split_first()?;
        let (why, code) = rest.split_last()?;
        let item = self.reader.item(self.method, place, true);
        let code: Vec<Option<String>> = code.iter().map(|text| self.reader.literal(text, "the code")).collect();
        let why = self.reader.literal(why, "`why`");
        let (item, why) = item.zip(why)?;
        self.entry.code = code.into_iter().collect::<Option<Vec<String>>>()?;
        self.entry.why = why;
        self.entry.items.push(item.scope());
        if let ItemArg::Text(text) = &item {
            self.entry.strings.push(text.clone());
        }
        self.entry.kind = "change".into();
        Some(format!(
            "#[change({}, {})]\nfn {}() {{}}",
            item.scope(),
            self.reason(),
            self.function_name
        ))
    }

    /// [R130-3] A fact of a manifest (`dependency_added("serde", …)`): the place is the manifest
    /// (`Cargo.toml`, or the file before `: ` in `"crates/shop/Cargo.toml: serde"`), with the check
    /// of a place with an edit; Semilla checks the fact on the two parsed manifests.
    fn manifest_fact(&mut self) -> Option<String> {
        let name = self.reader.literal(&self.args[0], "the name");
        let why = self.reader.literal(&self.args[1], "`why`");
        let (name, why) = name.zip(why)?;
        let file = name.split_once(": ").map_or("Cargo.toml", |(file, _)| file).to_string();
        self.entry.why = why;
        self.entry.items.push(format!("{name:?}"));
        self.entry.kind = "change".into();
        Some(format!("#[change({file:?}, {})]\nfn {}() {{}}", self.reason(), self.function_name))
    }

    fn became(&mut self) -> Option<String> {
        let old = self.reader.item(self.method, &self.args[0], true);
        let new = self.reader.item(self.method, &self.args[1], true);
        let why = self.reader.literal(&self.args[2], "`why`");
        let ((old, new), why) = old.zip(new).zip(why)?;
        let function_name = self.function_name;
        self.entry.why = why;
        self.entry.items = vec![old.scope(), new.scope()];
        self.entry.strings.extend([&old, &new].into_iter().filter_map(|item| match item {
            ItemArg::Text(text) => Some(text.clone()),
            _ => None,
        }));
        let paths = !matches!(old, ItemArg::Text(_)) && !matches!(new, ItemArg::Text(_));
        // [R105.4-1] A pair of items (a rename, a move, or the two; the kind from the
        // two paths). A string: a sentence on the two things.
        if paths {
            self.entry.kind = if module(&old.scope()) == module(&new.scope()) {
                "rename".into()
            } else {
                "moved".into()
            };
            Some(format!(
                "#[{}({}, {})]\nfn {function_name}() {{}}",
                self.entry.kind,
                old.scope(),
                new.scope()
            ))
        } else {
            self.entry.kind = "change".into();
            Some(format!(
                "#[change({}, {}, {})]\nfn {function_name}() {{}}",
                old.scope(),
                new.scope(),
                self.reason()
            ))
        }
    }

    fn moved_code(&mut self) -> Option<String> {
        let old = tuple(self.reader, self.method, &self.args[0]);
        let new = tuple(self.reader, self.method, &self.args[1]);
        let why = self.reader.literal(&self.args[2], "`why`");
        let ((old, new), why) = old.zip(new).zip(why)?;
        let function_name = self.function_name;
        self.entry.why = why;
        self.entry.items = old.iter().chain(&new).cloned().collect();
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
            self.entry.kind = "inlined".into();
            Some(format!("#[inlined({}, from = {})]\nfn {function_name}() {{}}", new[0], list(&from)))
        } else {
            let into: Vec<String> = new.iter().filter(|item| old.len() != 1 || !shared(item, &old[0])).cloned().collect();
            let into = if into.is_empty() { new.clone() } else { into };
            self.entry.kind = "extract".into();
            Some(format!("#[extract({}, into = {})]\nfn {function_name}() {{}}", list(&old), list(&into)))
        }
    }

    fn rewritten(&mut self) -> Option<String> {
        let shift = usize::from(self.method == "rewritten_in");
        let at = if shift == 1 {
            self.reader.item(self.method, &self.args[0], false)
        } else {
            None
        };
        let old = Closure::read(self.reader, &self.args[shift], "old");
        let new = Closure::read(self.reader, &self.args[shift + 1], "new");
        let why = self.reader.literal(&self.args[shift + 2], "`why`");
        let ((old, new), why) = old.zip(new).zip(why).filter(|_| shift == 0 || at.is_some())?;
        self.entry.why = why;
        let holes = self.holes(&old, &new, self.args[shift + 1].syntax().text_range())?;
        self.entry.one_side.extend(holes.iter().filter_map(|(name, _)| {
            let in_old = old.params.iter().any(|(known, _)| known == name);
            let in_new = new.params.iter().any(|(known, _)| known == name);
            (in_old != in_new).then(|| (name.clone(), in_old))
        }));
        self.entry.kind = "rewrite".into();
        // The attribute of design 97 has no `reason` (the reason is `why`).
        let scope = match &at {
            Some(at) => {
                self.entry.items.push(at.scope());
                format!("({})", at.scope())
            }
            None => String::new(),
        };
        Some(format!(
            "#[rewrite{scope}]\nfn {}{}(){} {{\n    ({},\n     {})\n}}",
            self.function_name,
            self.group.generics,
            self.group.wheres,
            old.text(&holes, false),
            new.text(&holes, true)
        ))
    }

    /// [R105.3-3] A hole pairs by its name: the union of the two parameter lists. `None`, with a
    /// finding for each one, when a hole has two different types.
    fn holes(&mut self, old: &Closure, new: &Closure, range: TextRange) -> Option<Vec<(String, String)>> {
        let mut holes: Vec<(String, String)> = old.params.clone();
        let clash = new
            .params
            .iter()
            .fold(false, |clash, (name, ty)| self.add_hole(&mut holes, name, ty, range) || clash);
        (!clash).then_some(holes)
    }

    /// Adds a hole of the new code to the union. True, with a finding, for a hole of the old code
    /// with a different type.
    fn add_hole(&mut self, holes: &mut Vec<(String, String)>, name: &str, ty: &str, range: TextRange) -> bool {
        match holes.iter().find(|(known, _)| known == name) {
            Some((_, known)) if plain_type(known) != plain_type(ty) => {
                self.reader.add(TWO_TYPES, range, format!("the hole `{name}` has the type `{known}` in the old code and `{ty}` in the new code: a hole is one value, so its two types are one type; give a new name to a value of one side"), None);
                true
            }
            Some(_) => false,
            None => {
                holes.push((name.to_string(), ty.to_string()));
                false
            }
        }
    }

    fn reshaped(&mut self) -> Option<String> {
        let why = self.reader.literal(&self.args[1], "`why`");
        let conversion = self.conversion();
        let ((name, old, new, body), why) = conversion.zip(why)?;
        self.entry.why = why;
        self.entry.items = [&old, &new].iter().filter_map(|ty| type_path(ty)).collect();
        self.entry.kind = "relation".into();
        Some(format!(
            "#[relation]\nfn {}{}({name}: {old}) -> {new}{} {body}",
            self.function_name, self.group.generics, self.group.wheres
        ))
    }

    /// [R105.4-1] The conversion of design 103 (R103.1-1): `#[relation] fn NAME<HOLES>(old:
    /// OLD) -> NEW { BODY }`, with the parameter, the types, and the body of the closure.
    fn conversion(&mut self) -> Option<(String, String, String, String)> {
        let ast::Expr::ClosureExpr(closure) = &self.args[0] else {
            let other = &self.args[0];
            self.reader.add(
                NOT_CODE,
                other.syntax().text_range(),
                format!(
                    "the conversion is a closure from the old type to the new type (`|old: before::shop::Pair| after::shop::Span {{ … }}`), not `{}`",
                    one_line(other.syntax())
                ),
                None,
            );
            return None;
        };
        let params: Vec<ast::Param> = closure.param_list().map_or_default(|list| list.params().collect());
        let generic = self
            .call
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
            self.reader.add(NOT_CODE, self.args[0].syntax().text_range(), "the conversion is a closure with one parameter: the old value with its type, and a body that makes the new value (`|old: before::shop::Pair| after::shop::Span { start: old.0, end: old.1 }`); give the new type as the return type (`-> after::shop::Bits<I>`) when the body does not name it".into(), None);
            None
        }
    }

    fn added_or_removed(&mut self) -> Option<String> {
        let what = self.reader.item(self.method, &self.args[0], true);
        let why = self.reader.literal(&self.args[1], "`why`");
        let (what, why) = what.zip(why)?;
        // [R119-11] A field (`|p: &after::shop::Point| p.y`) is the member `shop::Point.y` of the
        // item tree: the thing of a string, with the check of R105.3-8.
        let what = match what {
            ItemArg::Field(ty, field) => {
                let plain = ty.strip_prefix("before::").or_else(|| ty.strip_prefix("after::")).unwrap_or(&ty);
                ItemArg::Text(format!("{plain}.{field}"))
            }
            other => other,
        };
        let function_name = self.function_name;
        self.entry.why = why;
        self.entry.items.push(what.scope());
        // [R105.4-1] A path: `#[new(ITEM)]` or `#[removed(ITEM)]`. A string: a sentence
        // on the thing, and the check of R105.3-8 (present on its side only).
        if let ItemArg::Text(text) = &what {
            self.entry.strings.push(text.clone());
            self.entry.kind = "change".into();
            Some(format!("#[change({}, {})]\nfn {function_name}() {{}}", what.scope(), self.reason()))
        } else {
            self.entry.kind = if self.method == "added" { "new".into() } else { "removed".into() };
            Some(format!(
                "#[{}({}, {})]\nfn {function_name}() {{}}",
                self.entry.kind,
                what.scope(),
                self.reason()
            ))
        }
    }
}
