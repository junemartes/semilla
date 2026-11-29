//! The elements of a text for the order check, with the chains of straight blocks.

use std::collections::{BTreeMap, BTreeSet};

use super::{CallFacts, Elem, Item, Num, Text, effect_facts, numbers, references, sorted_switch, source_key, symmetric_pairs};
use crate::elements::{self, OrderKey};

/// The elements of a text for the order check: the straight runs of blocks (a chain: a block
/// and the block of its normal successor when that block has no other predecessor), the keys
/// with the edges in a chain as `bb>` and the other targets as their chains.
pub(super) fn items(text: &Text, facts: Option<&CallFacts>) -> Vec<Item> {
    let chains = Chains::of(text);
    let mut out = Vec::new();
    for (number, list) in &text.blocks {
        let (chain, first) = chains.chain_of.get(number).copied().unwrap_or((*number, 0));
        let places: Vec<Option<OrderKey>> = list
            .iter()
            .map(|element| elements::place_of(&(element.tokens.clone(), element.call.clone())).map(source_key))
            .collect();
        for (index, element) in list.iter().enumerate() {
            let text_of_element = sorted_switch(&element.text);
            let is_last = index + 1 == list.len();
            let (key, found) = chains.key(*number, &text_of_element, is_last);
            let order = element_order(&places, index);
            let swaps = symmetric_pairs(&text_of_element);
            let (effect, panics, memory, pure_call) = effect_facts(text, &element.text, facts, element.tokens.as_ref());
            out.push(Item {
                key,
                numbers: found,
                chain,
                position: first + index,
                place: element.tokens.clone(),
                call: element.call.clone(),
                order,
                text: element.text.clone(),
                swaps,
                effect,
                panics,
                memory,
                pure_call,
            });
        }
    }
    out
}

/// The source order of an element: its own place, else the place of the next element with a
/// place, else the place of the element before it with a place.
fn element_order(places: &[Option<OrderKey>], index: usize) -> OrderKey {
    places[index]
        .clone()
        .or_else(|| places[index + 1..].iter().flatten().next().cloned())
        .or_else(|| places[..index].iter().rev().flatten().next().cloned())
        .unwrap_or_else(|| (String::new(), vec![(usize::MAX, 0)]))
}

/// The chains of a text: the normal successor in a chain of each block, and the chain of each
/// block (its first block) with the position of the block in the chain.
struct Chains {
    next: BTreeMap<usize, usize>,
    chain_of: BTreeMap<usize, (usize, usize)>,
}

impl Chains {
    fn of(text: &Text) -> Self {
        let counts = references(text);
        let entry = text.blocks.first().map(|(number, _)| *number);
        let by_number: BTreeMap<usize, &Vec<Elem>> = text.blocks.iter().map(|(number, list)| (*number, list)).collect();
        let next: BTreeMap<usize, usize> = text
            .blocks
            .iter()
            .filter_map(|(number, list)| {
                successor(list, entry, &counts)
                    .filter(|target| target != number && by_number.contains_key(target))
                    .map(|target| (*number, target))
            })
            .collect();
        let chain_of = chain_of(text, &next, &by_number);
        Self { next, chain_of }
    }

    /// The key of the text of an element and the numbers that the key keeps: a mark for each
    /// local, `bb>` for the edge in a chain of the last element, and the chain of each other target.
    fn key(&self, number: usize, text: &str, is_last: bool) -> (String, Vec<Num>) {
        let mut key = String::with_capacity(text.len());
        let mut found = Vec::new();
        let mut at = 0;
        for (start, end, found_number) in numbers(text) {
            key.push_str(&text[at..start]);
            match found_number {
                Num::Local(local) => {
                    key.push('_');
                    found.push(Num::Local(local));
                }
                Num::Block(block) if is_last && self.next.get(&number) == Some(&block) => key.push_str("bb>"),
                Num::Block(block) => {
                    key.push_str("bb");
                    found.push(Num::Block(self.chain_of.get(&block).map_or(usize::MAX, |(chain, _)| *chain)));
                }
            }
            at = end;
        }
        key.push_str(&text[at..]);
        (key, found)
    }
}

/// The normal successor of a block when it is not the entry and it has only this predecessor.
fn successor(list: &[Elem], entry: Option<usize>, counts: &BTreeMap<usize, usize>) -> Option<usize> {
    let terminator = list.last()?;
    let text = &terminator.text;
    let target = if let Some(rest) = text.strip_prefix("goto -> bb") {
        rest.parse().ok()
    } else {
        ["-> [success: bb", "-> [return: bb"]
            .iter()
            .find_map(|marker| {
                text.split_once(marker)
                    .map(|(_, rest)| rest.chars().take_while(char::is_ascii_digit).collect::<String>())
            })
            .and_then(|digits| digits.parse().ok())
    };
    target.filter(|target| Some(*target) != entry && counts.get(target) == Some(&1))
}

/// The chain of each block and its position in the chain. The chains start at the blocks that
/// are not a successor in a chain, then at the other blocks that no chain holds yet.
fn chain_of(text: &Text, next: &BTreeMap<usize, usize>, by_number: &BTreeMap<usize, &Vec<Elem>>) -> BTreeMap<usize, (usize, usize)> {
    let inner: BTreeSet<usize> = next.values().copied().collect();
    let mut chain_of: BTreeMap<usize, (usize, usize)> = BTreeMap::new();
    let mut starts: Vec<usize> = text
        .blocks
        .iter()
        .map(|(number, _)| *number)
        .filter(|number| !inner.contains(number))
        .collect();
    starts.extend(text.blocks.iter().map(|(number, _)| *number).filter(|number| inner.contains(number)));
    for start in starts {
        if chain_of.contains_key(&start) {
            continue;
        }
        let mut block = start;
        let mut position = 0;
        loop {
            chain_of.insert(block, (start, position));
            position += by_number.get(&block).map_or(0, |list| list.len());
            match next.get(&block) {
                Some(target) if !chain_of.contains_key(target) => block = *target,
                _ => break,
            }
        }
    }
    chain_of
}
