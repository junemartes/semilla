//! [R123-6] An entry with no MIR element of its own whose body changes by another cause.
//!
//! An edit with no compiled form (an attribute, a doc text) has no MIR element. When the body
//! that holds it has a MIR change, the entry has no compare of its own (R123-2), unless each
//! compiled difference of the body has a cause that is not this entry. The data: the MIR
//! elements of each body of the item that differ, and the macro calls of the step with the
//! differences of their expanded code. A difference has such a cause when its element is in
//! the expansion of a macro call that moves, and each difference of that call is a number with
//! no changed definition, no changed input, and no file that the expansion reads (R119-13: code
//! that the compiler makes at a call can hold the place of the call). An element that the owner
//! rule gives to an edit is no such cause: the rule takes an element by its place, and an
//! attribute can change the code at each place of the body.

use crate::macros::CallResult;
use crate::{BodyComparison, BodyStatus, MirElement, MirPlace};

/// [R123-6] The rule of an entry whose body changes only by causes that are not the entry.
pub(crate) const RULE_OTHER_CAUSE: &str = "R123-6";

/// The bodies and the macro calls of one step, for the causes of the compiled differences.
pub(super) struct OtherCauses<'a> {
    pub(super) bodies: &'a [BodyComparison],
    pub(super) calls: &'a [CallResult],
}

impl OtherCauses<'_> {
    /// The note of an entry of the item `item` when each compiled difference of each changed
    /// body of the item is in a macro call that moves, or `None`.
    pub(super) fn note(&self, item: &str) -> Option<String> {
        let nested = format!("{item}::{{");
        let bodies: Vec<&BodyComparison> = self
            .bodies
            .iter()
            .filter(|body| body.name == item || body.name.starts_with(&nested))
            .filter(|body| !matches!(body.status, BodyStatus::Equal { .. }))
            .collect();
        let mut moved: Vec<&CallResult> = Vec::new();
        for body in &bodies {
            let diff = body
                .elements
                .as_ref()
                .filter(|diff| matches!(body.status, BodyStatus::Different { .. }) && !diff.other)?;
            let elements = [&diff.old, &diff.new];
            if elements.iter().all(|side| side.is_empty()) {
                return None;
            }
            for (side, element) in elements
                .iter()
                .enumerate()
                .flat_map(|(side, list)| list.iter().map(move |element| (side, element)))
            {
                let call = self.moved_call(side, element)?;
                if !moved.iter().any(|known| std::ptr::eq(*known, call)) {
                    moved.push(call);
                }
            }
        }
        if moved.is_empty() {
            return None;
        }
        let words: Vec<String> = moved
            .iter()
            .map(|call| {
                let place = |side: usize| call.places[side].clone().unwrap_or_default();
                format!("the call `{}!` moves from {} to {}", call.name, place(0), place(1))
            })
            .collect();
        Some(format!(
            "no code: the entry has no MIR element of its own, and each compiled difference of `{item}` has a cause that is not this entry: {}, and code that the compiler makes at a call can hold the place of the call ({RULE_OTHER_CAUSE})",
            words.join("; ")
        ))
    }

    /// The macro call that moves and that holds the element of one side, or `None`.
    fn moved_call(&self, side: usize, element: &MirElement) -> Option<&CallResult> {
        let place: &MirPlace = element.call.as_ref().or(element.tokens.as_ref())?;
        self.calls.iter().find(|call| {
            call.ranges[side]
                .as_ref()
                .is_some_and(|(file, start, end)| *file == place.0 && *start <= place.1 && place.2 <= *end)
                && Self::moves(call)
        })
    }

    /// [R119-13] True for a call whose place changes and whose differences are numbers with no
    /// changed definition, no changed input, and no file that the expansion reads.
    fn moves(call: &CallResult) -> bool {
        matches!(&call.places, [Some(old), Some(new)] if old != new)
            && !call.differences.is_empty()
            && call.differences.iter().all(|difference| {
                difference.definitions.is_empty()
                    && difference.inputs.is_empty()
                    && difference.made_at.is_empty()
                    && difference.reads.is_empty()
                    && !difference.copies
                    && difference.numbers_only()
            })
    }
}
