//! A closure call as a call of a plain function, and the closure body as that function.

use super::{Call, OTHER_CLOSURE, Text, matching, mentions_of, one_write, parse_call, plain_local, renumber, split_list, written_after};

/// The first local number of the parameters of the captures in the rewrite of a closure body.
const CAPTURE: usize = 1 << 40;

/// [R95.6-1] The text of a closure call as a call of a plain function, and the closure body as
/// that function: the captures and the elements of the argument tuple are the parameters, in this
/// order. A capture access of the body (`((*_1).0: &u32)`, or `(_1.0: u32)` for a closure by
/// value) is the parameter of the capture. `Err`: the cause why the check does not put the closure
/// in at its call (the closure leaves the body, a capture by value that the body writes before
/// the call, a use of the closure value in its body).
pub(super) fn prepare_closure(outer: &Text, at: (usize, usize), inner: &Text, name: &str, path: &str) -> Result<(Text, Text), String> {
    let element = &outer.blocks[at.0].1[at.1];
    let call = parse_call(&element.text, path)?;
    let by_ref = if path.ends_with(">::call") {
        Some("&shared ")
    } else if path.ends_with(">::call_mut") {
        Some("&mut ")
    } else if path.ends_with(">::call_once") {
        None
    } else {
        return Err("a call of a closure through a trait method that is not `call`, `call_mut`, or `call_once`".into());
    };
    let [self_arg, tuple_arg] = &call.args[..] else {
        return Err("a closure call with no argument tuple".into());
    };
    let (made, captures) = closure_value(outer, at, self_arg, by_ref, name)?;
    let fields = tuple_fields(outer, tuple_arg)?;
    if inner.args() != fields.len() + 1 {
        return Err("the count of the elements of the argument tuple is not the count of the parameters of the closure".into());
    }
    let capture_types = capture_types(outer, made, &captures)?;
    let body = closure_body(inner, by_ref.is_some(), [captures.len(), fields.len()], capture_types)?;
    let caller = caller_text(outer, at, &call, name, &body, [&captures, &fields]);
    Ok((caller, body))
}

/// The place where the body makes the closure value of a call, and the captures of the value.
/// The closure value has no other use than its borrow for the call (or the call) and its drops.
fn closure_value(
    outer: &Text,
    at: (usize, usize),
    self_arg: &str,
    by_ref: Option<&str>,
    name: &str,
) -> Result<((usize, usize), Vec<String>), String> {
    let leaves = || "the closure leaves the body: a use of the closure value that is not its call (R95.6-1)".to_string();
    let self_local = plain_local(self_arg.strip_prefix("move ").unwrap_or(self_arg)).ok_or_else(leaves)?;
    let closure = match by_ref {
        Some(marker) => {
            let (_, value) = one_write(outer, self_local).ok_or_else(leaves)?;
            if mentions_of(outer, self_local).len() != 2 {
                return Err(leaves());
            }
            plain_local(value.strip_prefix(marker).ok_or_else(leaves)?).ok_or_else(leaves)?
        }
        None => self_local,
    };
    let (made, value) = one_write(outer, closure).ok_or_else(leaves)?;
    let rest = value.strip_prefix("closure ").ok_or_else(leaves)?;
    if !rest.starts_with(&format!("{name}::<")) && !rest.starts_with(&format!("{name}(")) {
        return Err(OTHER_CLOSURE.into());
    }
    // Each other mention of the closure value: its borrow for the call (or the call), and drops.
    for (block, index) in mentions_of(outer, closure) {
        let text = &outer.blocks[block].1[index].text;
        let fits = (block, index) == made
            || text.starts_with(&format!("drop(_{closure})"))
            || (by_ref.is_some() && text.starts_with(&format!("_{self_local} = ")))
            || (by_ref.is_none() && (block, index) == at);
        if !fits {
            return Err(leaves());
        }
    }
    let open = rest.rfind('(').ok_or_else(leaves)?;
    let close = matching(rest, open).ok_or_else(leaves)?;
    Ok((made, split_list(&rest[open + 1..close])))
}

/// The elements of the argument tuple of a closure call: a local with one write and no other use.
fn tuple_fields(outer: &Text, tuple_arg: &str) -> Result<Vec<String>, String> {
    let tuple_local =
        plain_local(tuple_arg.strip_prefix("move ").unwrap_or(tuple_arg)).ok_or_else(|| "an argument tuple that is not a local".to_string())?;
    let (_, tuple) = one_write(outer, tuple_local).ok_or_else(|| "an argument tuple with more than one write".to_string())?;
    if mentions_of(outer, tuple_local).len() != 2 {
        return Err("an argument tuple with an other use".into());
    }
    if tuple == "const ()" {
        return Ok(Vec::new());
    }
    Ok(split_list(
        tuple
            .strip_prefix("tuple(")
            .and_then(|rest| rest.strip_suffix(')'))
            .ok_or_else(|| "an argument tuple that is not a tuple value".to_string())?,
    ))
}

/// The capture types, from the locals of the caller. A capture by value (no reference) is a
/// copy at the place of the closure: the body must not write it before the call.
fn capture_types(outer: &Text, made: (usize, usize), captures: &[String]) -> Result<Vec<String>, String> {
    let typed = |local: usize| -> Option<String> {
        outer
            .locals
            .get(&local)
            .cloned()
            .or_else(|| local.checked_sub(1).and_then(|index| outer.arg_types.get(index)).cloned())
    };
    let mut capture_types = Vec::new();
    for capture in captures {
        let local =
            plain_local(capture.strip_prefix("move ").unwrap_or(capture)).ok_or_else(|| format!("a capture `{capture}` that is not a local"))?;
        let ty = typed(local).ok_or_else(|| format!("a capture `{capture}` with no type"))?;
        if !ty.starts_with('&') && written_after(outer, made, local) {
            return Err(format!(
                "a capture by value of `_{local}` that the body writes or borrows after the closure is made (the closure has the old value)"
            ));
        }
        capture_types.push(ty);
    }
    Ok(capture_types)
}

/// The closure body as a plain function: each capture access is the parameter of the capture,
/// then the elements of the argument tuple are the next parameters. `counts`: the count of the
/// captures and the count of the elements of the tuple.
fn closure_body(inner: &Text, by_ref: bool, counts: [usize; 2], capture_types: Vec<String>) -> Result<Text, String> {
    let [count, params] = counts;
    let access = if by_ref { "((*_1)." } else { "(_1." };
    let mut body = inner.clone();
    body.generics.clear();
    for (_, list) in &mut body.blocks {
        for element in list.iter_mut() {
            let mut text = element.text.clone();
            while let Some(found) = text.find(access) {
                let close = matching(&text, found).ok_or("a capture access that the check does not read")?;
                let inside = &text[found + access.len()..close];
                let index: usize = inside
                    .split(':')
                    .next()
                    .and_then(|digits| digits.parse().ok())
                    .ok_or("a capture access that the check does not read")?;
                if index >= count {
                    return Err("a capture access with no capture".into());
                }
                text = format!("{}_{}{}", &text[..found], CAPTURE + index, &text[close + 1..]);
            }
            element.text = renumber(
                &text,
                &|local| match local {
                    0 => "_0".to_string(),
                    1 => "_SELF".to_string(),
                    _ if local >= CAPTURE => format!("_{}", local - CAPTURE + 1),
                    _ if local <= params + 1 => format!("_{}", count + local - 1),
                    _ => format!("_{}", local + count - 1),
                },
                &|block| block,
            );
            if element.text.contains("_SELF") {
                return Err("a use of the closure value in its body that is not a capture access".into());
            }
        }
    }
    body.arg_types = capture_types.into_iter().chain(inner.arg_types.iter().skip(1).cloned()).collect();
    body.locals = inner
        .locals
        .iter()
        .map(|(local, ty)| (if *local == 0 { 0 } else { local + count - 1 }, ty.clone()))
        .filter(|(local, _)| *local == 0 || *local > count + params)
        .collect();
    Ok(body)
}

/// The caller: the call of the closure is a call of the body with the captures and the
/// elements of the tuple (`operands`).
fn caller_text(outer: &Text, at: (usize, usize), call: &Call, name: &str, body: &Text, operands: [&[String]; 2]) -> Text {
    let mut caller = outer.clone();
    let unwind = match call.unwind {
        None => "unwind continue".to_string(),
        Some(block) => format!("unwind: bb{block}"),
    };
    let operands: Vec<String> = operands[0].iter().cloned().chain(operands[1].iter().cloned()).collect();
    caller.blocks[at.0].1[at.1].text = format!(
        "{} = const fn({}) -> {} {{{name}}}({}) -> [return: bb{}, {unwind}]",
        call.dest,
        body.arg_types.join(", "),
        body.ret,
        operands.join(", "),
        call.target
    );
    caller
}
