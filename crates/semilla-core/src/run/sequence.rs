//! The test function of a false claim from its calls in order (a claim MIR).

use super::{ArgMode, Pat, RunArg, RunCall, RunExit, assertion, crate_path};

/// A test function of a sequence of calls while it grows: the lines before the function, the
/// lines of its body, and the variables that the body declares.
pub(super) struct Sequence<'a> {
    /// The crate of the first call: a path of this crate starts with `crate::` in the test.
    krate: String,
    /// The word of the version of the calls: `old` or `new`.
    code: &'static str,
    /// The variables that a call takes as `&mut`: `let mut`.
    mutable: Vec<&'a str>,
    lines: Vec<String>,
    body: Vec<String>,
    declared: Vec<String>,
}

/// The arguments of one call: the text of each argument, and the variable of each `&mut`
/// argument.
struct Passed {
    passed: Vec<String>,
    muts: Vec<String>,
}

impl<'a> Sequence<'a> {
    /// A sequence of the calls with the comment and the attribute lines of the test.
    pub(super) fn new(calls: &'a [RunCall], krate: String, code: &'static str, lines: Vec<String>) -> Sequence<'a> {
        let mut mutable: Vec<&str> = Vec::new();
        for call in calls {
            for arg in &call.args {
                if let (Some(var), ArgMode::Mut) = (&arg.var, arg.mode) {
                    mutable.push(var);
                }
            }
        }
        Sequence {
            krate,
            code,
            mutable,
            lines,
            body: Vec::new(),
            declared: Vec::new(),
        }
    }

    /// The text of a path or an expression with the paths of the crate as `crate::` paths.
    fn local(&self, text: &str) -> String {
        crate_path(text, &self.krate)
    }

    /// The start of the statement that binds a variable: `let mut` for a variable that a call
    /// takes as `&mut`.
    fn binding(&self, var: &str) -> String {
        if self.mutable.contains(&var) {
            format!("let mut {var}")
        } else {
            format!("let {var}")
        }
    }

    /// Adds the statements of one call and its outcome. Returns true when the call panics: the
    /// test ends with it.
    pub(super) fn add_call(&mut self, index: usize, call: &RunCall) -> Result<bool, String> {
        if call.name.contains('{') {
            return Err("the body has no path that a test can call (a closure or a nested body)".into());
        }
        if call.value {
            return Err("a constant or a static in a sequence of calls".into());
        }
        let args = self.pass_args(index, call)?;
        let expr = format!("{}({})", self.local(&call.name), args.passed.join(", "));
        match &call.expect.exit {
            RunExit::Panics(message) => {
                self.lines.push(match message {
                    Some(message) => format!("#[should_panic(expected = {message:?})]"),
                    None => "#[should_panic]".to_string(),
                });
                self.body.push(format!("let _ = {expr};"));
                Ok(true)
            }
            RunExit::Aborts => Err(format!("the {} version aborts: a test cannot check an abort", self.code)),
            RunExit::Returns(pat) => {
                self.add_return(index, call, pat, &expr);
                self.assert_muts(&args.muts, &call.expect.muts);
                Ok(false)
            }
        }
    }

    /// Declares the variable of each argument that has none yet, and gives the text of each
    /// argument of the call.
    fn pass_args(&mut self, index: usize, call: &RunCall) -> Result<Passed, String> {
        let mut args = Passed {
            passed: Vec::new(),
            muts: Vec::new(),
        };
        for (position, arg) in call.args.iter().enumerate() {
            let var = self.arg_var(index, position, arg)?;
            args.passed.push(match arg.mode {
                ArgMode::Value => var.clone(),
                ArgMode::Ref => format!("&{var}"),
                ArgMode::Mut => format!("&mut {var}"),
            });
            if arg.mode == ArgMode::Mut {
                args.muts.push(var);
            }
        }
        Ok(args)
    }

    /// The variable of one argument. A variable of the sequence is declared at its first use;
    /// an argument with no variable gets a new variable of this call.
    fn arg_var(&mut self, index: usize, position: usize, arg: &RunArg) -> Result<String, String> {
        match &arg.var {
            Some(var) if self.declared.contains(var) => Ok(var.clone()),
            Some(var) => {
                let expr = arg
                    .expr
                    .as_ref()
                    .map_err(|cause| format!("the input `{var}` has no Rust form: {cause}"))?;
                let line = format!("{} = {};", self.binding(var), self.local(expr));
                self.body.push(line);
                self.declared.push(var.clone());
                Ok(var.clone())
            }
            None => {
                let expr = arg
                    .expr
                    .as_ref()
                    .map_err(|cause| format!("the input `{}` has no Rust form: {cause}", arg.name))?;
                let var = format!("arg{}_{}", index + 1, position + 1);
                let keyword = if arg.mode == ArgMode::Mut { "let mut" } else { "let" };
                let line = format!("{keyword} {var} = {};", self.local(expr));
                self.body.push(line);
                Ok(var)
            }
        }
    }

    /// Adds the call of a call that returns, with the assertion of its result when the model
    /// fixes the full result.
    fn add_return(&mut self, index: usize, call: &RunCall, pat: &Pat, expr: &str) {
        let local = |text: &str| self.local(text);
        let lines: Vec<String> = match (&call.bind, pat.exact()) {
            (Some(var), exact) => {
                let mut lines = vec![format!("{} = {expr};", self.binding(var))];
                if exact {
                    lines.push(assertion(var, pat, &local));
                }
                self.declared.push(var.clone());
                lines
            }
            (None, true) => {
                let got = format!("got{}", index + 1);
                vec![format!("let {got} = {expr};"), assertion(&got, pat, &local)]
            }
            (None, false) => vec![format!("let _ = {expr};")],
        };
        self.body.extend(lines);
    }

    /// Adds the assertion of each value behind a `&mut` argument that the model fixes.
    fn assert_muts(&mut self, muts: &[String], pats: &[Pat]) {
        for (var, pat) in muts.iter().zip(pats) {
            if pat.exact() {
                let line = assertion(var, pat, &|text: &str| self.local(text));
                self.body.push(line);
            }
        }
    }

    /// The text of the test function: the lines before the function, then the function.
    pub(super) fn into_test(self) -> String {
        let mut lines = self.lines;
        lines.push("fn calls_in_order() {".into());
        lines.extend(self.body.into_iter().map(|line| format!("    {line}")));
        lines.push("}".into());
        lines.join("\n")
    }
}
