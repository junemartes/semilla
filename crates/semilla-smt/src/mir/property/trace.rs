//! The suggested test of a failed claim: the calls of one version on the failed path.

use semilla_core::run::{ArgMode, Pat, RunArg, RunCall, RunCase, RunExit, RunOut, RunSide};

use super::{
    AFTER, BEFORE, BTreeMap, IrTy, Loc, PathOut, TraceCall, Ty, V, fixed_pattern, record_name, rust_expr, unversioned, unversioned_pat, value_key,
};

/// [R82.3-1] The calls of one version on the failed path of a claim, in their order, for the
/// suggested test (design 75): the calls of the old version, or the calls of the new version for
/// a claim with no call of the old version. An argument with a value of the model is that value;
/// an argument that the model does not give exactly is the variable of the test that holds it
/// (the result of an earlier call of the list, or a place that the test made for an earlier
/// call and that the calls changed since). A call that panics is the last call.
pub(super) fn trace_case(out: &PathOut, model: &BTreeMap<String, String>) -> Option<RunCase> {
    let of = |prefix: &str| -> Vec<&TraceCall> { out.trace.iter().filter(|entry| entry.name.starts_with(prefix)).collect() };
    let (side, entries) = if of(BEFORE).is_empty() {
        (RunSide::After, of(AFTER))
    } else {
        (RunSide::Before, of(BEFORE))
    };
    if entries.is_empty() {
        return None;
    }
    let mut trace = Trace { model, known: Vec::new() };
    let mut calls = Vec::new();
    for (index, entry) in entries.iter().enumerate() {
        calls.push(trace.call(side, index, entry));
        if entry.result.is_none() {
            break;
        }
    }
    unbind_and_unversion(&mut calls);
    Some(RunCase {
        calls,
        blind: None,
        sequence: true,
    })
}

/// A result variable that no later call takes is no variable. The claim names a type of a
/// version by its facade (`before::shop::Cart`); a test in the crate names it by its path
/// (`shop::Cart`).
fn unbind_and_unversion(calls: &mut [RunCall]) {
    let used: Vec<String> = calls.iter().flat_map(|call| call.args.iter().filter_map(|arg| arg.var.clone())).collect();
    for call in calls {
        if call.bind.as_ref().is_some_and(|var| !used.contains(var)) {
            call.bind = None;
        }
        call.args
            .iter_mut()
            .filter_map(|arg| arg.expr.as_mut().ok())
            .for_each(|expr| *expr = unversioned(expr));
        if let RunExit::Returns(pat) = &mut call.expect.exit {
            unversioned_pat(pat);
        }
        call.expect.muts.iter_mut().for_each(unversioned_pat);
    }
}

/// A variable of the test: its place in the claim (for a place or a result), the key of its
/// value now, and a mark for a value that a call took by value.
struct Known {
    var: String,
    loc: Option<Loc>,
    key: String,
    moved: bool,
}

/// The model of the failed path and the variables of the test so far.
struct Trace<'m> {
    model: &'m BTreeMap<String, String>,
    known: Vec<Known>,
}

impl Trace<'_> {
    /// The call of the test for the call `entry` at `index` of the list.
    fn call(&mut self, side: RunSide, index: usize, entry: &TraceCall) -> RunCall {
        let args = entry
            .args
            .iter()
            .enumerate()
            .map(|(position, (value, ty, target))| self.arg(index, position, value, ty.as_ref(), target.as_ref()))
            .collect();
        // The value behind each `&mut` argument after the call, in the order of the arguments.
        let muts = entry
            .args
            .iter()
            .enumerate()
            .filter_map(|(position, (value, ty, _))| self.mut_after(entry, position, value, ty.as_ref()))
            .collect();
        let (exit, bind) = self.exit(index, entry);
        RunCall {
            side,
            name: record_name(&entry.name).1.to_string(),
            target: String::new(),
            args,
            expect: RunOut { exit, muts },
            file: String::new(),
            line: 0,
            value: false,
            bind,
        }
    }

    /// The argument at `position` of the call at `index`.
    fn arg(&mut self, index: usize, position: usize, value: &V, ty: Option<&Ty>, target: Option<&V>) -> RunArg {
        let (mode, inner) = match ty.and_then(Ty::get) {
            Some(IrTy::Ref(true, inner)) => (ArgMode::Mut, ty.map(|ty| ty.at(*inner))),
            Some(IrTy::Ref(false, inner)) => (ArgMode::Ref, ty.map(|ty| ty.at(*inner))),
            _ => (ArgMode::Value, ty.cloned()),
        };
        let name = format!("arg{}", position + 1);
        let (expr, var) = match (value, target) {
            (V::Ptr(loc), Some(target)) => self.place_arg(index, position, loc, target, inner.as_ref()),
            (V::Ptr(_), None) => (Err("a reference with no target".into()), None),
            _ => self.value_arg(value, ty),
        };
        RunArg { name, expr, mode, var }
    }

    /// The expression and the variable of a reference argument to the place `loc` with the
    /// value `target`.
    fn place_arg(&mut self, index: usize, position: usize, loc: &Loc, target: &V, inner: Option<&Ty>) -> (Result<String, String>, Option<String>) {
        let key = value_key(target);
        // The variable of this place with the value of now, else a variable with the
        // same value (a result that the claim moved into the place).
        let found = self
            .known
            .iter()
            .position(|k| k.loc.as_ref() == Some(loc) && k.key == key && !k.moved)
            .or_else(|| self.known.iter().position(|k| k.key == key && !k.moved));
        if let Some(at) = found {
            self.known[at].loc = Some(loc.clone());
            return (Ok(String::new()), Some(self.known[at].var.clone()));
        }
        let var = format!("place{}_{}", index + 1, position + 1);
        self.known.retain(|k| k.loc.as_ref() != Some(loc));
        self.known.push(Known {
            var: var.clone(),
            loc: Some(loc.clone()),
            key,
            moved: false,
        });
        (rust_expr(target, inner, self.model), Some(var))
    }

    /// The expression and the variable of an argument that is not a reference.
    fn value_arg(&mut self, value: &V, ty: Option<&Ty>) -> (Result<String, String>, Option<String>) {
        let expr = rust_expr(value, ty, self.model);
        let key = value_key(value);
        // A value with no form in the model that an earlier call gave: its variable.
        match (&expr, self.known.iter_mut().find(|k| k.key == key && !k.moved)) {
            (Err(_), Some(found)) => {
                found.moved = !matches!(value, V::Bv(..) | V::Bool(_) | V::Unit);
                (Ok(String::new()), Some(found.var.clone()))
            }
            _ => (expr, None),
        }
    }

    /// The pattern of the value behind the `&mut` argument at `position` after the call, and the
    /// new key of the variable of its place. `None` for an argument that is not a `&mut`.
    fn mut_after(&mut self, entry: &TraceCall, position: usize, value: &V, ty: Option<&Ty>) -> Option<Pat> {
        let (V::Ptr(loc), Some(IrTy::Ref(true, inner))) = (value, ty.and_then(Ty::get)) else {
            return None;
        };
        let inner = ty.map(|ty| ty.at(*inner));
        let Some((_, after)) = entry.after.iter().find(|(at, _)| *at == position) else {
            return Some(Pat::Any);
        };
        let pat = fixed_pattern(after, inner.as_ref(), self.model);
        if let Some(found) = self.known.iter_mut().find(|k| k.loc.as_ref() == Some(loc)) {
            found.key = value_key(after);
        }
        Some(pat)
    }

    /// The exit of the call at `index`, and the variable of its result.
    fn exit(&mut self, index: usize, entry: &TraceCall) -> (RunExit, Option<String>) {
        let Some(result) = &entry.result else {
            return (RunExit::Panics(None), None);
        };
        let var = format!("value{}", index + 1);
        let loc = entry.dest.path.is_empty().then(|| entry.dest.clone());
        self.known.retain(|k| loc.is_none() || k.loc != loc);
        self.known.push(Known {
            var: var.clone(),
            loc,
            key: value_key(result),
            moved: false,
        });
        (RunExit::Returns(fixed_pattern(result, entry.dest_ty.as_ref(), self.model)), Some(var))
    }
}
