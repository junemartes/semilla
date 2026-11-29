//! The order of the operands of the symmetric operations of a text after an inline.

use std::collections::{BTreeMap, BTreeSet};

use super::{Num, PRIMITIVES, Text, matching, numbers, place_local, plain_local, split_list};
use crate::elements;

/// [R95.6-1] The order of the two operands of each symmetric operation of a text after an inline,
/// by the rule of the printer of the driver (design 47, G1; `semilla-mir`, `print.rs`): for two
/// operands of an integer, `bool`, or `char` type, the operand with the smaller key goes first;
/// the key is the text with a mark in place of each local, then the numbers of the locals in the
/// order of their first use (the blocks in a depth-first walk from the entry, the first successor
/// first; the arguments and the return local keep their numbers). The inline gives the locals of
/// the callee new numbers, so the order of the callee text can differ from the order that the
/// driver gives the same code. A symmetric operation has the same value in each order.
pub(super) fn canonical_symmetric(text: &mut Text) {
    let Some(entry) = text.blocks.first().map(|(number, _)| *number) else {
        return;
    };
    let by_number: BTreeMap<usize, usize> = text.blocks.iter().enumerate().map(|(at, (number, _))| (*number, at)).collect();
    let order = block_order(text, &by_number, entry);
    let operands = Operands {
        rank: local_ranks(text, &by_number, &order),
        types: text
            .locals
            .clone()
            .into_iter()
            .chain(text.arg_types.iter().enumerate().map(|(index, ty)| (index + 1, ty.clone())))
            .collect(),
    };
    for (_, list) in &mut text.blocks {
        for element in list.iter_mut() {
            element.text = operands.reorder(&element.text);
        }
    }
}

/// The blocks in a depth-first walk from the entry, the first successor first.
fn block_order(text: &Text, by_number: &BTreeMap<usize, usize>, entry: usize) -> Vec<usize> {
    let mut order = Vec::new();
    let mut seen = BTreeSet::new();
    let mut stack = vec![entry];
    while let Some(block) = stack.pop() {
        if !seen.insert(block) {
            continue;
        }
        order.push(block);
        let Some(at) = by_number.get(&block) else { continue };
        let successors: Vec<usize> = text.blocks[*at].1.last().map_or_default(|last| {
            numbers(&last.text)
                .into_iter()
                .filter_map(|(_, _, number)| match number {
                    Num::Block(next) => Some(next),
                    Num::Local(_) => None,
                })
                .collect()
        });
        stack.extend(successors.into_iter().rev().filter(|next| !seen.contains(next)));
    }
    order
}

/// The rank of each local: the arguments and the return local keep their numbers, the other
/// locals follow in the order of their first use in the blocks of `order`.
fn local_ranks(text: &Text, by_number: &BTreeMap<usize, usize>, order: &[usize]) -> BTreeMap<usize, usize> {
    let mut rank: BTreeMap<usize, usize> = (0..=text.args()).map(|local| (local, local)).collect();
    for block in order {
        let Some(at) = by_number.get(block) else { continue };
        for element in &text.blocks[*at].1 {
            // A call visits its operands before its destination.
            let (head, tail) = match element.text.split_once(" = const ") {
                Some((head, tail)) if element.text.contains("-> [return: ") => (tail, head),
                _ => (element.text.as_str(), ""),
            };
            for (_, _, number) in [head, tail].into_iter().flat_map(numbers) {
                if let Num::Local(local) = number {
                    let next = rank.len();
                    rank.entry(local).or_insert(next);
                }
            }
        }
    }
    rank
}

/// The types and the ranks of the locals of a text.
struct Operands {
    types: BTreeMap<usize, String>,
    rank: BTreeMap<usize, usize>,
}

impl Operands {
    /// The integers, `bool`, and `char`: a primitive type that is not `str` and not a float.
    fn exact(ty: &str) -> bool {
        PRIMITIVES.contains(&ty) && ty != "str" && !ty.starts_with('f')
    }

    /// The type of an operand: a local, a constant, or a place with its type.
    fn operand_type(&self, operand: &str) -> Option<String> {
        if let Some(local) = plain_local(operand) {
            return self.types.get(&local).cloned();
        }
        if let Some(rest) = operand.strip_prefix("const ") {
            return rest.split_once(" = ").map(|(ty, _)| ty.to_string());
        }
        place_local(operand)?;
        operand.strip_suffix(')')?.rsplit_once(": ").map(|(_, ty)| ty.to_string())
    }

    /// The key of an operand: the text with a mark in place of each local, and the ranks of the
    /// locals.
    fn key(&self, operand: &str) -> (String, Vec<usize>) {
        let mut shape = String::new();
        let mut list = Vec::new();
        let mut at = 0;
        for (start, end, number) in numbers(operand) {
            shape.push_str(&operand[at..start]);
            match number {
                Num::Local(local) => {
                    shape.push_str("_#");
                    list.push(self.rank.get(&local).copied().unwrap_or(usize::MAX));
                }
                Num::Block(_) => shape.push_str(&operand[start..end]),
            }
            at = end;
        }
        shape.push_str(&operand[at..]);
        (shape, list)
    }

    /// The element text with the smaller operand first in each symmetric operation of exact
    /// operands.
    fn reorder(&self, text: &str) -> String {
        let mut out = text.to_string();
        for op in elements::SYMMETRIC {
            let mut from = 0;
            while let Some(found) = out[from..].find(op) {
                let at = from + found;
                from = at + op.len();
                if at > 0 && out[..at].ends_with(|c: char| c.is_ascii_alphanumeric() || c == '_') {
                    continue;
                }
                let open = at + op.len() - 1;
                let Some(close) = matching(&out, open) else { continue };
                let parts = split_list(&out[open + 1..close]);
                let [a, b] = parts.as_slice() else { continue };
                let both = self
                    .operand_type(a)
                    .zip(self.operand_type(b))
                    .is_some_and(|(x, y)| Self::exact(&x) && Self::exact(&y));
                if both && self.key(a) > self.key(b) {
                    out = format!("{}{b}, {a}{}", &out[..=open], &out[close..]);
                }
            }
        }
        out
    }
}
