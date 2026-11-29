//! [R94.1-1] The inline of a callee at a call element of the caller.

use std::collections::{BTreeMap, BTreeSet};

use super::{
    Call, Elem, Num, Target, Text, Use, borrowed, called_paths, calls, canonical_symmetric, mentioned_after, normal_form, numbers, operand_place,
    parse_call, plain_fn_type, plain_local, reborrows, renumber, skeleton, substitute, uses,
};
use crate::elements::{self, RecordElements};

/// The result of an inline: the new text, and the ranges of its elements.
pub(super) struct Inlined {
    /// [R95.5-2] The parameters that take the local of their argument with no copy.
    pub(super) written: Vec<(usize, usize)>,
    /// [R95.5-3] The count of the values that go to their place with no local.
    pub(super) folded: usize,
    /// [R95.5-1] The count of the writes of `()` of the callee with no reader that go.
    pub(super) units: usize,
    pub(super) text: Text,
    pub(super) files: Vec<String>,
    pub(super) table: Vec<elements::RecordSymbol>,
    pub(super) declarations: BTreeMap<usize, Vec<i64>>,
}

/// [R94.1-1] Puts the callee `path` (its text and ranges) in at the call element `at` (block
/// index, element index) of `caller`. The new elements of the callee take the place of the call
/// in the order of the alignment. `Err`: the cause why the check cannot put it in.
pub(super) fn inline(
    caller: (&Text, &RecordElements),
    at: (usize, usize),
    inlined: (&Text, &RecordElements),
    target: &Target,
    caller_path: &str,
) -> Result<Inlined, String> {
    let (outer, outer_record) = caller;
    let (generic, inner_record) = inlined;
    let path = target.path.as_str();
    let call_element = &outer.blocks[at.0].1[at.1];
    let call = parse_call(&call_element.text, path)?;
    // The conditions of the driver inliner (`semilla-mir`, `inline.rs`). A closure body comes
    // here only as a plain function (`prepare_closure`, R95.6-1).
    // [R95.3-1] A generic callee: each generic parameter of its text takes the argument of the
    // call. [R94.5-1] A call with generic arguments of a callee with no generic parameters does
    // not fit.
    let substituted;
    let inner = if generic.generics.is_empty() && target.args.is_empty() {
        generic
    } else {
        substituted = substitute(generic, &target.args)?;
        &substituted
    };
    check_fit(&call, inner, target, caller_path)?;
    let dest = plain_local(&call.dest).ok_or_else(|| "the call writes a place that is not a local".to_string())?;
    let outer_borrowed = borrowed(outer);
    if outer_borrowed.contains(&dest) || call.args.iter().any(|arg| operand_place(arg).is_some_and(|(_, local)| local == dest)) {
        return Err("the caller borrows the local of the result, or passes it to the call".into());
    }
    let base = outer.top_local() + 1;
    let args = Args::map(&call, outer, inner, dest, &outer_borrowed);
    let records = Records::merge(outer_record, inner_record, inner.args(), base);
    let splice = Splice {
        call: &call,
        call_element,
        inner,
        dest,
        base,
        block_base: outer.top_block() + 1,
        places: &args.places,
        symbol_base: records.symbol_base,
    };
    let mut out = Text {
        arg_types: outer.arg_types.clone(),
        ret: outer.ret.clone(),
        generics: outer.generics.clone(),
        locals: args.locals,
        blocks: Vec::new(),
    };
    splice.outer_blocks(outer, at.0, &args.fresh, &mut out.blocks);
    splice.inner_blocks(&mut out.blocks);
    let passed: Vec<usize> = call
        .args
        .iter()
        .filter_map(|arg| plain_local(arg.strip_prefix("move ").unwrap_or(arg)))
        .collect();
    let (folded, units) = normal_form(&mut out, dest, &args.fresh.iter().map(|(local, _)| *local).collect::<Vec<_>>());
    reborrows(&mut out, &passed);
    canonical_symmetric(&mut out);
    Ok(Inlined {
        written: args.written,
        folded,
        units,
        text: out,
        files: records.files,
        table: records.table,
        declarations: records.declarations,
    })
}

/// The conditions of a callee that the inline needs: the type of the call is the signature of
/// `inner`, the counts of the arguments and the parameters agree, and the callee is not
/// recursive.
fn check_fit(call: &Call, inner: &Text, target: &Target, caller_path: &str) -> Result<(), String> {
    let path = target.path.as_str();
    let signature = format!("fn({}) -> {}", inner.arg_types.join(", "), inner.ret);
    if plain_fn_type(&call.fn_ty) != plain_fn_type(&signature) {
        return Err(format!(
            "the type of the call `{}` is not the signature of the callee `{signature}`",
            call.fn_ty
        ));
    }
    if call.args.len() != inner.args() {
        return Err("the count of the arguments is not the count of the parameters".into());
    }
    // A recursive callee: a call of the callee or of the caller, also with other generic
    // arguments (the same path with no generic arguments).
    let own = [skeleton(&target.name), skeleton(path), skeleton(caller_path)];
    if calls(inner, path)
        || calls(inner, caller_path)
        || inner
            .elements()
            .any(|element| called_paths(&element.text).iter().any(|called| own.contains(&skeleton(called))))
    {
        return Err("a recursive callee".into());
    }
    Ok(())
}

/// The places of the parameters of the callee in the caller, and the locals of the new text.
struct Args {
    /// The new locals that take a copy of an argument, with the operand of each one.
    fresh: Vec<(usize, String)>,
    /// The place in the caller of each parameter.
    places: BTreeMap<usize, String>,
    /// [R95.5-2] The parameters that take the local of their argument with no copy.
    written: Vec<(usize, usize)>,
    /// The locals of the new text, with their types.
    locals: BTreeMap<usize, String>,
}

impl Args {
    /// Gives each parameter of `inner` a place: the place of a read-only argument, the local of
    /// a dead argument, or a new local with a copy of the argument.
    fn map(call: &Call, outer: &Text, inner: &Text, dest: usize, outer_borrowed: &BTreeSet<usize>) -> Self {
        // [R95.5-2] The locals of the caller that an element after the call can read (the blocks
        // that the return edge and the unwind edge of the call reach).
        let after_call = mentioned_after(outer, &[Some(call.target), call.unwind].into_iter().flatten().collect::<Vec<_>>());
        // The mentions of each parameter of the callee.
        let mut param_uses: BTreeMap<usize, Vec<Use>> = BTreeMap::new();
        for element in inner.elements() {
            for (local, kind) in uses(&element.text) {
                if (1..=inner.args()).contains(&local) {
                    param_uses.entry(local).or_default().push(kind);
                }
            }
        }
        let base = outer.top_local() + 1;
        let mut next_local = base + inner.top_local() + 1;
        let mut fresh: Vec<(usize, String)> = Vec::new();
        let mut places: BTreeMap<usize, String> = BTreeMap::new();
        let mut written: Vec<(usize, usize)> = Vec::new();
        let mut locals = outer.locals.clone();
        for (index, arg) in call.args.iter().enumerate() {
            let param = index + 1;
            let read_only = param_uses.get(&param).is_none_or(|kinds| kinds.iter().all(|kind| *kind == Use::Read));
            // [R95.5-2] A parameter that the callee writes takes the local of the argument with no
            // copy when the caller does not read the local after the call: the argument is a plain
            // local, the caller does not borrow it, no other operand of the call names it, and no
            // element that the call reaches names it. The write is then not visible to the caller.
            let dead = plain_local(arg.strip_prefix("move ").unwrap_or(arg)).filter(|local| {
                !outer_borrowed.contains(local)
                    && *local != dest
                    && !after_call.contains(local)
                    && call
                        .args
                        .iter()
                        .filter(|other| numbers(other).iter().any(|(_, _, number)| *number == Num::Local(*local)))
                        .count()
                        == 1
            });
            match operand_place(arg) {
                Some((place, local)) if read_only && !outer_borrowed.contains(&local) => {
                    places.insert(param, place);
                }
                _ if dead.is_some() => {
                    places.insert(param, format!("_{}", dead.unwrap_or_default()));
                    written.push((param, dead.unwrap_or_default()));
                }
                _ => {
                    let local = next_local;
                    next_local += 1;
                    locals.insert(local, inner.arg_types[index].clone());
                    fresh.push((local, arg.clone()));
                    places.insert(param, format!("_{local}"));
                }
            }
        }
        for (local, ty) in &inner.locals {
            if *local != 0 {
                locals.insert(base + local, ty.clone());
            }
        }
        Self {
            fresh,
            places,
            written,
            locals,
        }
    }
}

/// The files, the symbols, and the declarations of the two records in one record.
struct Records {
    files: Vec<String>,
    table: Vec<elements::RecordSymbol>,
    /// The index in `table` of the first symbol of the callee.
    symbol_base: usize,
    declarations: BTreeMap<usize, Vec<i64>>,
}

impl Records {
    /// Joins the record of the callee to the record of the caller. The locals of the callee
    /// above its `params` parameters start at `base`.
    fn merge(outer_record: &RecordElements, inner_record: &RecordElements, params: usize, base: usize) -> Self {
        let mut files = outer_record.f.clone();
        let mut file_map = Vec::new();
        for file in &inner_record.f {
            file_map.push(if let Some(at) = files.iter().position(|known| known == file) {
                at
            } else {
                files.push(file.clone());
                files.len() - 1
            });
        }
        let mut table = outer_record.s.clone();
        let symbol_base = table.len();
        for symbol in &inner_record.s {
            let elements::RecordSymbol(path, file, start, end) = symbol.clone();
            let file = usize::try_from(file)
                .ok()
                .and_then(|file| file_map.get(file))
                .map_or(file, |file| crate::num::count_i64(*file));
            table.push(elements::RecordSymbol(path, file, start, end));
        }
        let mut declarations: BTreeMap<usize, Vec<i64>> = outer_record.l.iter().enumerate().map(|(local, entry)| (local, entry.clone())).collect();
        for (local, entry) in inner_record.l.iter().enumerate() {
            if local > params {
                let mut entry = entry.clone();
                // The file of each place of the declaration (`[kind, file, start, end, …]`).
                for part in entry.iter_mut().skip(1).step_by(3) {
                    if let Some(file) = usize::try_from(*part).ok().and_then(|file| file_map.get(file)) {
                        *part = crate::num::count_i64(*file);
                    }
                }
                declarations.insert(base + local, entry);
            }
        }
        Self {
            files,
            table,
            symbol_base,
            declarations,
        }
    }
}

/// The blocks of the new text: the blocks of the caller with a jump at the call, and the
/// blocks of the callee with new numbers from `block_base`.
struct Splice<'a> {
    call: &'a Call,
    call_element: &'a Elem,
    inner: &'a Text,
    dest: usize,
    base: usize,
    block_base: usize,
    places: &'a BTreeMap<usize, String>,
    symbol_base: usize,
}

impl Splice<'_> {
    /// The local of the caller for the local `local` of the callee.
    fn local_of(&self, local: usize) -> String {
        match local {
            0 => format!("_{}", self.dest),
            _ if local <= self.inner.args() => self.places[&local].clone(),
            _ => format!("_{}", self.base + local),
        }
    }

    /// A new element at the place of the call.
    fn glue(&self, text: String) -> Elem {
        Elem {
            text,
            tokens: self.call_element.tokens.clone(),
            call: self.call_element.call.clone(),
            symbols: Vec::new(),
            callee: false,
        }
    }

    /// Pushes the blocks of the caller. The block `call_block` ends with the copies of the
    /// arguments in `fresh` and a jump to the first block of the callee in place of the call.
    fn outer_blocks(&self, outer: &Text, call_block: usize, fresh: &[(usize, String)], blocks: &mut Vec<(usize, Vec<Elem>)>) {
        for (index, (number, list)) in outer.blocks.iter().enumerate() {
            let mut list = list.clone();
            if index == call_block {
                list.pop();
                for (local, arg) in fresh {
                    list.push(self.glue(format!("_{local} = {arg}")));
                }
                list.push(self.glue(format!("goto -> bb{}", self.block_base)));
            }
            blocks.push((*number, list));
        }
    }

    /// Pushes the blocks of the callee with the locals and the blocks of the caller. A return
    /// goes to the target of the call, and a resume goes to its unwind block.
    fn inner_blocks(&self, blocks: &mut Vec<(usize, Vec<Elem>)>) {
        let unwind_text = match self.call.unwind {
            None => "unwind continue".to_string(),
            Some(block) => format!("unwind: bb{block}"),
        };
        for (number, list) in &self.inner.blocks {
            let mut translated = Vec::new();
            for element in list {
                let text = match element.text.as_str() {
                    "return" => format!("goto -> bb{}", self.call.target),
                    "resume" => match self.call.unwind {
                        None => "resume".to_string(),
                        Some(block) => format!("goto -> bb{block}"),
                    },
                    other => {
                        renumber(other, &|local| self.local_of(local), &|block| self.block_base + block).replace("unwind continue", &unwind_text)
                    }
                };
                let symbols = element.symbols.iter().map(|symbol| self.symbol_base + symbol).collect();
                translated.push(Elem {
                    text,
                    tokens: element.tokens.clone(),
                    call: element.call.clone(),
                    symbols,
                    callee: true,
                });
            }
            blocks.push((self.block_base + number, translated));
        }
    }
}
