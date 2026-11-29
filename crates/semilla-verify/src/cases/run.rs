//! The runs of one body from a block, with the values of the locals (R101.5-1).

use std::collections::BTreeMap;

use super::{
    Choice, Ctx, End, Exit, MOST_DEPTH, MOST_PATHS, Path, call_parts, choice, discriminant, generic_args, generic_names, path_key, replace_words,
    short, subst, top_parts,
};
use crate::rewrites::{Kind, Mir, kind_of, locals_in, parse_mir, std_paths};

/// The value of each local of a frame.
type Env = BTreeMap<usize, String>;

/// One body of a run: the MIR, the stack of the callee keys, the depth of the inline calls, and
/// the number of the frame.
pub(super) struct Frame<'b> {
    pub(super) body: &'b Mir,
    pub(super) stack: &'b [String],
    pub(super) depth: usize,
    pub(super) number: usize,
}

/// The run has an error in `Ctx::error`: its result is empty.
struct Stop;

/// The call of a terminator: the destination local, the callee path, the arguments with the
/// values of the locals, the key of the callee, and the normal target.
struct Call {
    destination: Option<usize>,
    callee: String,
    args: Vec<String>,
    key: String,
    target: Option<usize>,
}

/// The state of a run of one frame: the ends that it found, and the blocks to visit.
struct Runner<'r, 'c, 'b> {
    ctx: &'r mut Ctx<'c>,
    frame: &'r Frame<'b>,
    out: Vec<(Path, Exit)>,
    todo: Vec<(Env, Path, usize)>,
}

/// [R101.5-1] The runs of one body from a block, with the values of the locals: each end with
/// its path.
pub(super) fn run(ctx: &mut Ctx<'_>, frame: &Frame<'_>, env: Env, path: Path, block: usize) -> Vec<(Path, Exit)> {
    let mut runner = Runner {
        ctx,
        frame,
        out: Vec::new(),
        todo: vec![(env, path, block)],
    };
    match runner.walk() {
        Ok(()) => runner.out,
        Err(Stop) => Vec::new(),
    }
}

impl Runner<'_, '_, '_> {
    /// Visits each block of the list `todo` until the list is empty.
    fn walk(&mut self) -> Result<(), Stop> {
        let body = self.frame.body;
        let name = self.frame.stack.last().map_or("", String::as_str);
        while let Some((mut env, mut path, block)) = self.todo.pop() {
            if self.ctx.error.is_some() {
                return Err(Stop);
            }
            let visit = path.visits.entry((self.frame.number, name.to_string(), block)).or_default();
            *visit += 1;
            if *visit > 1 {
                return self.stop("the closure has a loop: Semilla does not read the cases of a loop".into());
            }
            let Some(list) = body.blocks.get(&block) else {
                return self.stop(format!("no block `bb{block}`"));
            };
            for (place, index) in list.iter().enumerate() {
                let text = std_paths(&body.elements[*index].0);
                if place + 1 < list.len() {
                    if self.statement(&text, &mut env, &mut path) {
                        break;
                    }
                    continue;
                }
                self.terminator(&text, &mut env, &mut path)?;
            }
            if self.out.len() > MOST_PATHS {
                return self.stop(format!("more than {MOST_PATHS} paths"));
            }
        }
        Ok(())
    }

    /// Sets the error of the run.
    fn stop(&mut self, error: String) -> Result<(), Stop> {
        self.ctx.error = Some(error);
        Err(Stop)
    }

    /// Applies a statement to the locals and to the path. True if the path ends here.
    fn statement(&mut self, text: &str, env: &mut Env, path: &mut Path) -> bool {
        let frame = self.frame.number;
        if text.starts_with("assume(") {
            // [R101.5-2] The check of undefined behavior: the path is undefined (a debug
            // build panics here).
            if text.contains("UbChecks") {
                self.out.push((path.clone(), Exit::Ended(End::Unreachable)));
                return true;
            }
            path.effects.push(subst(text, env, frame));
            return false;
        }
        match text.split_once(" = ") {
            Some((left, right)) if locals_in(left).len() == 1 && locals_in(left)[0].0 == 0 && locals_in(left)[0].1 == left.len() => {
                let local = locals_in(left)[0].2;
                let value = subst(right, env, frame);
                env.insert(local, value);
            }
            Some((left, right)) => path
                .effects
                .push(format!("write `{}` = `{}`", subst(left, env, frame), subst(right, env, frame))),
            None => path.effects.push(subst(text, env, frame)),
        }
        false
    }

    /// Applies the terminator of a block: an end, or the next blocks.
    fn terminator(&mut self, text: &str, env: &mut Env, path: &mut Path) -> Result<(), Stop> {
        let kind = kind_of(text, true);
        match kind {
            Kind::Return => self
                .out
                .push((path.clone(), Exit::Returned(env.get(&0).cloned().unwrap_or_else(|| "()".into())))),
            Kind::Unreachable => self.out.push((path.clone(), Exit::Ended(End::Unreachable))),
            Kind::Goto(target) => self.todo.push((env.clone(), path.clone(), target)),
            Kind::Switch(targets) => return self.switch(text, &targets, env, path),
            Kind::Normal(target) if text.starts_with("drop(") => {
                let place = text
                    .strip_prefix("drop(")
                    .and_then(|rest| rest.split_once(") -> "))
                    .map_or("", |(place, _)| place);
                path.drops.push(subst(place, env, self.frame.number));
                self.todo.push((env.clone(), path.clone(), target));
            }
            Kind::Normal(target) if text.starts_with("assert(") => self.assert(text, target, env, path),
            Kind::Normal(_) | Kind::Diverge => return self.call(text, &kind, env, path),
            Kind::Stmt | Kind::Other => return self.stop(format!("an end that Semilla does not read: `{text}`")),
        }
        Ok(())
    }

    /// Adds the paths of each arm of a `switchInt` terminator.
    fn switch(&mut self, text: &str, targets: &[usize], env: &Env, path: &Path) -> Result<(), Stop> {
        let Some(operand) = text
            .strip_prefix("switchInt(")
            .and_then(|rest| rest.split_once(") -> ["))
            .map(|(operand, _)| operand.to_string())
        else {
            return self.stop(format!("a branch that Semilla does not read: `{text}`"));
        };
        let body = self.frame.body;
        let expr = subst(&operand, env, self.frame.number);
        let list = text
            .rsplit_once(" -> [")
            .map_or_default(|(_, list)| list.trim_end_matches(']').to_string());
        let values: Vec<String> = top_parts(&list)
            .iter()
            .filter_map(|arm| arm.rsplit_once(": bb").map(|(value, _)| value.to_string()))
            .collect();
        let listed: Vec<String> = values.iter().filter(|value| *value != "otherwise").cloned().collect();
        for (value, target) in values.iter().zip(targets) {
            let otherwise = value == "otherwise";
            // The `otherwise` arm of a full `match` on a discriminant (a block with
            // only `unreachable`) is no case: no value takes it.
            let only_unreachable = body
                .blocks
                .get(target)
                .is_some_and(|list| list.len() == 1 && body.elements[list[0]].0 == "unreachable");
            if otherwise && only_unreachable && discriminant(&expr).is_some() {
                continue;
            }
            // [R101.5-2] The check of undefined behavior.
            if expr.contains("UbChecks") {
                if otherwise {
                    self.out.push((path.clone(), Exit::Ended(End::Unreachable)));
                } else {
                    self.todo.push((env.clone(), path.clone(), *target));
                }
                continue;
            }
            let (subject, chosen, universe) = choice(&expr, (!otherwise).then_some(value.as_str()), &listed);
            let mut next = path.clone();
            if next.decide(subject, chosen, universe) {
                self.todo.push((env.clone(), next, *target));
            }
        }
        Ok(())
    }

    /// Adds the path where an `assert` terminator fails, and the path where it holds.
    fn assert(&mut self, text: &str, target: usize, env: &Env, path: &Path) {
        let cond = text
            .strip_prefix("assert(")
            .and_then(|rest| rest.split_once(") -> "))
            .map_or_default(|(cond, _)| cond.to_string());
        let cond = subst(&cond, env, self.frame.number);
        let mut fails = path.clone();
        if fails.decide(
            format!("assert {cond}"),
            Choice::In(["fails".to_string()].into()),
            Some(["fails".to_string(), "holds".to_string()].into()),
        ) {
            self.out.push((fails, Exit::Ended(End::Panic(format!("assert {}", short(&cond))))));
        }
        let mut holds = path.clone();
        if holds.decide(
            format!("assert {cond}"),
            Choice::In(["holds".to_string()].into()),
            Some(["fails".to_string(), "holds".to_string()].into()),
        ) {
            self.todo.push((env.clone(), holds, target));
        }
    }

    /// Applies a call terminator: a small callee goes in, each other call is an effect.
    fn call(&mut self, text: &str, kind: &Kind, env: &mut Env, path: &mut Path) -> Result<(), Stop> {
        let Some((destination, callee, args)) = call_parts(text) else {
            return self.stop(format!("an element that Semilla does not read: `{text}`"));
        };
        let target = match kind {
            Kind::Normal(target) => Some(*target),
            _ => None,
        };
        let args: Vec<String> = args.iter().map(|arg| subst(arg, env, self.frame.number)).collect();
        let key = path_key(&callee);
        // [R101.4-1] A small callee goes in (no recursion, at most 3 levels).
        let inline = (self.frame.depth < MOST_DEPTH && !self.frame.stack.contains(&key))
            .then(|| self.ctx.callees.texts.get(&key))
            .flatten()
            .cloned();
        let call = Call {
            destination,
            callee,
            args,
            key,
            target,
        };
        if let Some(callee_text) = inline {
            self.inline_call(&call, &callee_text, env, path);
        } else {
            self.plain_call(&call, env, path);
        }
        Ok(())
    }

    /// Runs the body of the callee in a new frame, and goes on after the call with each of its
    /// ends.
    fn inline_call(&mut self, call: &Call, callee_text: &str, env: &Env, path: &Path) {
        // The generic parameters of the callee are the arguments of the call.
        let names: Vec<String> = generic_names(callee_text);
        let given = generic_args(&call.callee);
        let map: BTreeMap<String, String> = if names.len() == given.len() {
            names.into_iter().zip(given).collect()
        } else {
            BTreeMap::new()
        };
        let callee_mir = parse_mir(&replace_words(callee_text, &map));
        self.ctx.frames += 1;
        let inner_frame = self.ctx.frames;
        let inner_env: Env = call.args.iter().enumerate().map(|(at, arg)| (at + 1, arg.clone())).collect();
        let mut inner_stack = self.frame.stack.to_vec();
        inner_stack.push(call.key.clone());
        let inner = Frame {
            body: &callee_mir,
            stack: &inner_stack,
            depth: self.frame.depth + 1,
            number: inner_frame,
        };
        for (inner_path, exit) in run(self.ctx, &inner, inner_env, path.clone(), 0) {
            match (exit, call.target) {
                (Exit::Returned(value), Some(target)) => {
                    let mut next_env = env.clone();
                    if let Some(destination) = call.destination {
                        next_env.insert(destination, value);
                    }
                    self.todo.push((next_env, inner_path, target));
                }
                (Exit::Returned(_), None) => {
                    self.out
                        .push((inner_path, Exit::Ended(End::Panic(format!("{} returns", short(&call.callee))))));
                }
                (Exit::Ended(end), _) => self.out.push((inner_path, Exit::Ended(end))),
            }
        }
    }

    /// Adds a call that does not go in: an effect of the path, or a panic end.
    fn plain_call(&mut self, call: &Call, env: &mut Env, path: &mut Path) {
        let text = format!("{}({})", short(&call.callee), call.args.join(", "));
        match call.target {
            Some(target) => {
                path.effects.push(format!("call `{text}`"));
                if let Some(destination) = call.destination {
                    env.insert(destination, format!("{}({})", call.callee, call.args.join(", ")));
                }
                self.todo.push((env.clone(), path.clone(), target));
            }
            None => self.out.push((path.clone(), Exit::Ended(End::Panic(text)))),
        }
    }
}
