//! [R95.3-1] [R95.4-1] The check of a callee whose call text is not its name.

use std::collections::{BTreeMap, BTreeSet};

use super::{
    CallFact, CallFacts, Elem, Kind, MOST_CANDIDATES, MOST_ELEMENTS, Num, OTHER_CLOSURE, Side, Target, Text, Transform, called_paths,
    canonical_symmetric, closure_cleanup, inline, inline::Inlined, numbers, order_keys, parse_text, places, prepare_closure, substitute, via,
};
use crate::elements::{self, ElementDiff, Place};

/// The places of the elements of a version: the tokens and the call.
type Places = BTreeSet<(Option<Place>, Option<Place>)>;

/// [R95.3-1] [R95.4-1] [`check`](super::check) for a callee whose call text is not its name: a
/// generic callee with the generic arguments of the call, or an impl method that rustc resolves
/// for a trait method on a concrete type.
#[must_use]
pub fn check_target(
    sides: [&Side; 2],
    callee: &Side,
    target: &Target,
    kind: Kind,
    before: &ElementDiff,
    facts: Option<&CallFacts>,
) -> Vec<Transform> {
    let check = match TargetCheck::parse(sides, callee, target, kind, before) {
        Ok(check) => check,
        Err(cause) => return vec![refusal(kind, callee, cause, None)],
    };
    if !check.quick_test() {
        return Vec::new();
    }
    check
        .calls()
        .into_iter()
        .take(MOST_CANDIDATES)
        .filter_map(|(block, index)| check.candidate(block, index, facts))
        .collect()
}

/// The refusal of the check of `callee` at the call `call`.
fn refusal(kind: Kind, callee: &Side, cause: String, call: Option<Place>) -> Transform {
    Transform {
        kind,
        callee: callee.name.to_string(),
        call,
        refused: Some(cause),
        ..Default::default()
    }
}

/// The key of an element for the quick test: its text with `#` for each number.
fn key_of(text: &str) -> String {
    let mut out = String::new();
    let mut at = 0;
    for (start, end, _) in numbers(text) {
        out.push_str(&text[at..start]);
        out.push('#');
        at = end;
    }
    out.push_str(&text[at..]);
    out.replace("unwind continue", "unwind: bb#")
}

/// The form of an element: its key with no digit.
fn form(text: &str) -> String {
    key_of(text).chars().filter(|c| !c.is_ascii_digit()).collect()
}

/// The parsed texts of one check, and the version `at` where the check puts the callee in.
struct TargetCheck<'a> {
    sides: [&'a Side<'a>; 2],
    callee: &'a Side<'a>,
    target: &'a Target,
    kind: Kind,
    /// The version with the call (the new version for an extract).
    at: usize,
    /// The version with the code of the callee.
    other: usize,
    outer: Text,
    generic: Text,
    peer: Text,
    /// [R95.3-1] The text of the instance of the call.
    inner: Text,
    /// The places of the elements that differ before the inline.
    before_places: [Places; 2],
}

impl<'a> TargetCheck<'a> {
    /// Parses the three texts. `Err`: the cause of the refusal of a text that the check does not
    /// read, of a substitution that does not fit, or of a body that is too large.
    fn parse(sides: [&'a Side<'a>; 2], callee: &'a Side<'a>, target: &'a Target, kind: Kind, before: &ElementDiff) -> Result<Self, String> {
        let at = usize::from(kind == Kind::Extract);
        let other = 1 - at;
        let (Some(outer), Some(generic), Some(peer)) = (
            parse_text(sides[at].text, sides[at].record),
            parse_text(callee.text, callee.record),
            parse_text(sides[other].text, sides[other].record),
        ) else {
            return Err("a text that the check does not read".into());
        };
        // [R95.3-1] The quick test reads the text of the instance of the call.
        let inner = if generic.generics.is_empty() || target.args.is_empty() {
            generic.clone()
        } else {
            substitute(&generic, &target.args)?
        };
        if outer.elements().count() > MOST_ELEMENTS || peer.elements().count() > MOST_ELEMENTS || inner.elements().count() > MOST_ELEMENTS {
            return Err(format!("a body with more than {MOST_ELEMENTS} elements"));
        }
        Ok(Self {
            sides,
            callee,
            target,
            kind,
            at,
            other,
            outer,
            generic,
            peer,
            inner,
            before_places: [places(&before.old), places(&before.new)],
        })
    }

    /// The refusal of the check at the call `call`.
    fn refused(&self, cause: String, call: Option<Place>) -> Transform {
        refusal(self.kind, self.callee, cause, call)
    }

    /// A quick test before each candidate (a necessary condition of "holds"): at least half of
    /// the element places of the callee have each key of their elements in the other version.
    fn quick_test(&self) -> bool {
        let other_keys: BTreeSet<String> = self.peer.elements().map(|element| key_of(&element.text)).collect();
        // An element that names a parameter or the return place can change its key in the inline
        // (a parameter becomes a place of the caller): it counts as equal here.
        let open_key = |text: &str| {
            matches!(text, "return" | "resume")
                || numbers(text)
                    .iter()
                    .any(|(_, _, number)| matches!(number, Num::Local(local) if *local <= self.inner.args()))
        };
        let mut by_place: BTreeMap<(Option<Place>, Option<Place>), bool> = BTreeMap::new();
        for element in self.inner.elements().filter(|element| element.tokens.is_some() || element.call.is_some()) {
            let entry = by_place.entry((element.tokens.clone(), element.call.clone())).or_insert(true);
            *entry &= open_key(&element.text) || other_keys.contains(&key_of(&element.text));
        }
        !(by_place.is_empty() || 2 * by_place.values().filter(|equal| **equal).count() < by_place.len())
    }

    /// The call elements of the callee in the version `at` (block index, element index).
    fn calls(&self) -> Vec<(usize, usize)> {
        let marker = format!(" {{{}}}(", self.target.path);
        // [R95.6-1] The calls of a closure: a call of `Fn::call`, `FnMut::call_mut`, or
        // `FnOnce::call_once` on a closure type (the closure value names the body).
        let is_call = |text: &str| {
            if self.target.closure {
                called_paths(text)
                    .iter()
                    .any(|path| path.starts_with("<{closure#") && path.contains(" as core::ops::function::Fn"))
            } else {
                text.contains(&marker)
            }
        };
        self.outer
            .blocks
            .iter()
            .enumerate()
            .flat_map(|(block, (_, list))| {
                list.iter()
                    .enumerate()
                    .filter(|(_, element)| is_call(&element.text))
                    .map(move |(index, _)| (block, index))
            })
            .collect()
    }

    /// The transformation at one candidate call, or `None` for a call that is no candidate.
    fn candidate(&self, block: usize, index: usize, facts: Option<&CallFacts>) -> Option<Transform> {
        let element = &self.outer.blocks[block].1[index];
        let call_place = element.tokens.clone();
        // Only a call that is new code (an element that differs) is a candidate.
        if !self.before_places[self.at].contains(&(element.tokens.clone(), element.call.clone())) {
            return None;
        }
        if let Some(cause) = self.unresolved_trait_call(element, facts) {
            return Some(self.refused(cause, call_place));
        }
        let prepared = match self.prepare(element, block, index) {
            Ok(prepared) => prepared,
            Err(cause) => return cause.map(|cause| self.refused(cause, call_place)),
        };
        match self.inline_at(prepared.as_ref(), block, index) {
            Ok(inlined) => Some(self.measure(&inlined, prepared.as_ref().map(|(_, body)| body), call_place)),
            Err(cause) => Some(self.refused(cause, call_place)),
        }
    }

    /// [R95.4-1] A call of a trait method (`<A as B>::m`) goes to the body of the impl method
    /// only if the driver resolves the instance of this call to that body (a concrete self
    /// type: no trait object, no type parameter of the caller). `Some`: the cause of the
    /// refusal.
    fn unresolved_trait_call(&self, element: &Elem, facts: Option<&CallFacts>) -> Option<String> {
        if !self.target.path.starts_with('<') {
            return None;
        }
        let resolved: Vec<&CallFact> = element
            .tokens
            .as_ref()
            .and_then(|place| facts?.get(place))
            .map_or_default(|list| list.iter().collect());
        (resolved.is_empty() || resolved.iter().any(|fact| fact.resolved.as_deref() != Some(self.target.name.as_str()))).then(|| {
            format!(
                "the records do not resolve the call of the trait method `{}` to the impl method `{}`",
                self.target.path, self.target.name
            )
        })
    }

    /// [R95.6-1] A closure call is a call of the closure body with the captures and the
    /// elements of the argument tuple; the parts that the closure call leaves go after it.
    /// `Ok`: the caller text and the body for a closure, `None` for a function. `Err(None)`: a
    /// call of an other closure (no candidate); `Err(Some)`: the cause of the refusal.
    fn prepare(&self, element: &Elem, block: usize, index: usize) -> Result<Option<(Text, Text)>, Option<String>> {
        if !self.target.closure {
            return Ok(None);
        }
        let path = called_paths(&element.text)
            .into_iter()
            .find(|path| path.starts_with("<{closure#"))
            .unwrap_or_default()
            .to_string();
        match prepare_closure(&self.outer, (block, index), &self.generic, &self.target.name, &path) {
            Ok(pair) => Ok(Some(pair)),
            Err(cause) if cause == OTHER_CLOSURE => Err(None),
            Err(cause) => Err(Some(cause)),
        }
    }

    /// Puts the callee (or the prepared closure body) in at the call.
    fn inline_at(&self, prepared: Option<&(Text, Text)>, block: usize, index: usize) -> Result<Inlined, String> {
        let side = self.sides[self.at];
        let closure_target = Target {
            path: self.target.name.clone(),
            name: self.target.name.clone(),
            args: Vec::new(),
            closure: false,
        };
        match prepared {
            Some((caller_side, body)) => inline(
                (caller_side, side.record),
                (block, index),
                (body, self.callee.record),
                &closure_target,
                side.name,
            )
            .map(|mut inlined| {
                closure_cleanup(&mut inlined.text);
                canonical_symmetric(&mut inlined.text);
                inlined
            }),
            None => inline(
                (&self.outer, side.record),
                (block, index),
                (&self.generic, self.callee.record),
                self.target,
                side.name,
            ),
        }
    }

    /// Aligns the text with the callee to the other version and measures how much of the
    /// difference the callee explains.
    fn measure(&self, inlined: &Inlined, closure: Option<&Text>, call_place: Option<Place>) -> Transform {
        let (at, other, sides) = (self.at, self.other, self.sides);
        let printed = inlined.text.print();
        let record = inlined.text.record(
            &inlined.files,
            &inlined.table,
            sides[at].record.o,
            sides[at].record.v.min(self.callee.record.v),
            sides[at].record.c,
            &inlined.declarations,
        );
        let keys = order_keys(&inlined.text);
        let peer_keys = order_keys(&self.peer);
        let found = if at == 1 {
            elements::diff_keyed((sides[0].text, sides[0].record), (&printed, &record), [Some(&peer_keys), Some(&keys)])
        } else {
            elements::diff_keyed((&printed, &record), (sides[1].text, sides[1].record), [Some(&keys), Some(&peer_keys)])
        };
        let Some(after) = found else {
            return self.refused("the alignment has no data for the text with the callee".into(), call_place);
        };
        let after_places = [places(&after.old), places(&after.new)];
        let explained: Vec<Place> = self.before_places[other]
            .difference(&after_places[other])
            .filter_map(|(tokens, _)| tokens.clone())
            .collect();
        let callee_places: Places = inlined
            .text
            .elements()
            .filter(|element| element.callee && (element.tokens.is_some() || element.call.is_some()))
            .map(|element| (element.tokens.clone(), element.call.clone()))
            .collect();
        let callee_equal = callee_places.iter().filter(|place| !after_places[at].contains(place)).count();
        // Each element of the callee that differs has an element of the same form that differs on
        // the other side (the form: the text with no number of a local, a block, or a value): a
        // changed operand, not new code. A callee with new code is no extract.
        let other_forms: BTreeSet<String> = self
            .peer
            .elements()
            .filter(|element| after_places[other].contains(&(element.tokens.clone(), element.call.clone())))
            .map(|element| form(&element.text))
            .collect();
        let alone = inlined
            .text
            .elements()
            .filter(|element| element.callee && after_places[at].contains(&(element.tokens.clone(), element.call.clone())))
            .any(|element| !other_forms.contains(&form(&element.text)));
        let holds = !explained.is_empty() && !callee_places.is_empty() && 2 * callee_equal >= callee_places.len() && !alone;
        Transform {
            kind: self.kind,
            callee: self.callee.name.to_string(),
            call: call_place,
            refused: None,
            holds,
            tie: false,
            explained: explained.len(),
            callee_places: callee_places.len(),
            callee_equal,
            region: explained,
            callee_at: callee_places.iter().filter_map(|(tokens, _)| tokens.clone()).collect(),
            left: [after.old.clone(), after.new.clone()],
            equal: after.old.is_empty() && after.new.is_empty() && !after.other,
            via: via(self.target, &self.generic, closure, &inlined.written, inlined.folded, inlined.units),
        }
    }
}
